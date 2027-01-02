# 流式压缩和解压 · S241–S244

[路线图](../ROADMAP-v2.8.md#batch-5) · [安装说明](../SETUP.md) · [实现](https://github.com/matrixheaven/fsh/blob/b5e17d17bedaf67137c7e48cfcf136c37ecf5302/src/applets/packed.rs) · [逐格式回归](https://github.com/matrixheaven/fsh/blob/b5e17d17bedaf67137c7e48cfcf136c37ecf5302/tests/compress28.py)

## 安装选择

| 入口 | Windows x64 程序 | 首个入口增加 | 实际依赖 |
|---|---|---:|---|
| xz、unxz、xzcat、lzma、unlzma、lzcat | fsh-xz.exe | 420,352 B | lzma-rust2 0.27.0，Apache-2.0 |
| bzip2、bunzip2、bzcat | fsh-bz.exe | 373,248 B | bzip2 0.6.1，MIT。libbz2-rs-sys 0.2.8，bzip2-1.0.6 |
| zcat | zcat.exe | 298,496 B | flate2 1.1.11 和 miniz_oxide，MIT |

安装器首次默认仍为 71 项。组内入口是硬链接，共用程序只计一次。单选别名不要求同名压缩器在 PATH 上。`zcat` 单独编译，只读 gzip，单选无需部署 71 项的共享镜像。所有新入口有中英文帮助和静态补全，可用 `type -a xz` 和 `fsh --doctor --find xz` 复核来源。

使用未修改的 Cargo 源码。lzma-rust2 由 hasenbanck 和贡献者维护，源自 lzma-rust 和 Tukaani XZ for Java。关闭默认特性，启用 std、encoder、xz，后者引入 sha2。bzip2-rs 的默认后端为 Trifecta Tech Foundation 的 Rust 移植，实际只启用 libbz2-rs-sys 的 rust-allocator，没有启用 bzip2-sys 或引入系统 libbz2。见[精确版本、上游及提交](https://github.com/matrixheaven/fsh/blob/b5e17d17bedaf67137c7e48cfcf136c37ecf5302/sources.json)、[版权声明](../../NOTICE)和[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

## 使用与边界

~~~bash
xz -k data
xz -t data.xz
xzcat data.xz | bzip2 -1c > copy.bz2
bunzip2 -kc copy.bz2 > restored
lzma -k data
lzcat data.lzma > copy
zcat first.gz second.gz > joined
~~~

- 默认从 stdin 读到 stdout。指定文件时成功后删除输入，`-k` 保留，`-c` 输出到 stdout，`-d` 解压，`-z` 压缩，`-t` 只检查，`-f` 允许覆盖普通文件。cat 别名只读。只按各自的 .xz、.lzma、.bz2 后缀生成文件名，拒绝重复压缩后缀和错误解压后缀。未提供上游完整参数集、并行压缩或自动跨格式探测。
- XZ 默认 CRC64。已读回 CRC32、CRC64 和 SHA-256，接受拼接与四字节对齐的零填充。旧 LZMA 有独立的 13 字节头，默认字典 8 MiB。单流结束后同时检查解码器预读区和底层输入，拒绝拼接和垃圾尾部。旧格式无校验和，`-t` 无法发现所有内容变化。
- XZ 和 LZMA 接受 `-0` 至 `-9`，默认 6。`-M` 或 `--memlimit=128MiB` 控制编解码器估算预算，最小 1 KiB，最大 1 GiB，按 KiB 向下取整。高等级可能超过默认预算，明确报错。此值不限制总进程工作集、解压字节数或磁盘占用。
- bzip2 默认 9，逐级验证 BZh1 到 BZh9 和 100–900 kB 块，支持多成员。损坏、空压缩输入和截断均返回 2。其他格式坏流返回 1。zcat 严格检查各 gzip 成员及尾部，不处理传统 Unix compress 的 .Z。
- 管道在尾部出错前可能已有输出。检查退出码，必要时使用 `set -o pipefail`。读端提早关闭时新入口写 stderr 并返回 141。Shell 的 `>` 在程序启动前截断目标，文件保护仅适用于程序自身生成的目标路径。

## 文件与中断

新增压缩器和 gzip 共用同目录暂存、Windows 目标访问控制、自动删除及提交逻辑。新压缩器在压缩到文件时把暂存流重新解码，与源文件逐字节比较，额外消耗一次读取与解码。解压到文件时等完整解码成功再提交。普通文件保留修改时间。提交前复核源和已有目标的文件标识、长度和时间，拒绝硬链接、重解析点及同一文件，提交后复核源标识再删除。不能保证抵御所有并发路径替换。

系统 ConPTY 实测在创建临时文件与设置自动删除之间按 Ctrl+C 曾留下临时文件。现在仅在创建保护和提交期间延迟处理控制事件，流式读写期间保留正常中断行为。提交已经完成时中断可能同时留下完整目标和源文件。没有模拟断电。用 StorageFull 注入测试写入失败，未实际填满磁盘。

## Windows 本机结果

- Windows 11 x64 26300，Rust MSVC release。新增 165 次程序调用检查，其中 XZ 44、LZMA 37、bzip2 49、gzip 含 zcat 35。包含正常运行、预期失败及参照调用。另跑第二批 100 组和第四批 52 组。XZ / LZMA 通过 Python 3.12 的 liblzma 双向互读，本机 Git 未带 xz.exe。gzip / bzip2 另与 Git for Windows 和 Python 互读。
- [系统回归](../../tests/windows/compress28.py)对每种格式用 8 MiB 随机文件检查中断、旧目标、断开目录联接、早关管道和解压字节。硬链接已测。单独创建文件符号链接返回 WinError 1314，四种文件断链用例跳过。支持创建符号链接时重跑下方 optional28.py。Linux 只完成两仓交叉检查。
- [安装回归](../../tests/windows/setup.ps1)验证默认、全选、改选、卸载、便携升级和降级。单独安装每个解压别名后还原 0–255 全部字节并比较 SHA-256。[组件回归](../../tests/windows/components28.py)验证空 PATH、来源及脚本、`-c`、单帧 standby 各两种执行模式。中英文 CP936 与 65001 共 434 例零差异。

下表用 `中文,abc,42\n` 重复 16,384 次，224 KiB。压缩用 `-1c`，解压用 `-dc` 读取 Python 同等级产物。含启动和管道收发，预热一次后取三次中位数。峰值工作集也取中位数。短样本不能推算大文件吞吐。

| 格式 | 压缩结果 B | 压缩 / 解压 ms | 压缩 / 解压峰值 B |
|---|---:|---:|---:|
| XZ | 184 | 9.51 / 9.21 | 6422528 / 5300224 |
| LZMA | 138 | 9.01 / 8.93 | 6332416 / 5222400 |
| bzip2 | 253 | 19.23 / 9.03 | 5861376 / 5193728 |
| gzip | 1412 | 9.31 / 9.60 | 6070272 / 5980160 |

## S244 · gzip 后端单独判定

保留 miniz_oxide。zcat 多成员、文件串接、CRC、截断与断管均通过。zlib-rs 0.6.10 仅供隔离实验，未加入正式依赖。基线与实验使用工具仓 3067223，实验仅将 flate2 的 rust_backend 切到 zlib-rs。实验镜像 3,650,048 B，基线 3,620,864 B。第三个参照为 Git for Windows GNU gzip 1.15。

沿用 [2.7 三种 16 MiB 样本](tools-windows-v2.7.md)，以基线等级 6 的输出大小为目标，按 6、7、8、9、5、4、3、2、1 试等级，误差不超过 0.1% 即停，否则取最接近者。日志的 GNU 和 zlib-rs 仍相差 0.56% 和 1.24%，无法匹配到完全相同大小。每项 3 次中位数，含启动、stdin 和 stdout 管道。每份结果都用 Python 解压核对。表中两组数据分别为普通模式和同等级增加 `--rsyncable`。

| 输入 | 后端 | 等级 | 普通 B / ms / 峰值 B | rsyncable B / ms / 峰值 B |
|---|---|---:|---:|---:|
| 日志 | miniz | 6 | 3572533 / 395.23 / 6053888 | 3572533 / 394.21 / 6053888 |
| 日志 | GNU | 7 | 3552414 / 332.19 / 9113600 | 3552414 / 340.90 / 9113600 |
| 日志 | zlib-rs | 9 | 3528143 / 315.07 / 6127616 | 3528143 / 326.70 / 6127616 |
| 中文 | miniz | 6 | 40753 / 38.63 / 6053888 | 40753 / 45.71 / 6057984 |
| 中文 | GNU | 6 | 40727 / 34.80 / 8916992 | 40727 / 40.14 / 8916992 |
| 中文 | zlib-rs | 7 | 40754 / 48.01 / 6098944 | 40754 / 56.92 / 6107136 |
| 随机 | miniz | 6 | 16779879 / 351.03 / 6053888 | 16808499 / 391.26 / 6057984 |
| 随机 | GNU | 6 | 16779794 / 302.62 / 9076736 | 16797805 / 396.06 / 9076736 |
| 随机 | zlib-rs | 6 | 16782359 / 333.11 / 6107136 | 16808894 / 371.84 / 6107136 |

zlib-rs 的日志压缩较快，但中文样本为达到接近大小需要升到 7 级，时间增加约 24%，还增加镜像体积。三方均保存文件名 stamp、gzip 头时间和文件修改时间 1700000000，能解双成员并拒绝截断。rsyncable 在随机输入上改变了输出长度，未测实际网络增量传输，也不保证分块点与 GNU 相同。

## 复跑

从主仓运行。最后一条三方实验需要另备前述基线与实验副本，两者都以 gzip.exe 命名。正式构建无需实验副本。

~~~powershell
cargo build --locked --release -j 2
python ../fsh-tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
$ref = "$env:LOCALAPPDATA/Programs/PortableGit/usr/bin"
python -B -X utf8 ../fsh-tools/tests/optional28.py $ref
python -B -X utf8 tests/windows/components28.py
python -B -X utf8 tests/windows/compress28.py --bench
python -B -X utf8 packaging/licenses.py --check
python -B -X utf8 tests/windows/gzip28.py $baseline "$ref/gzip.exe" $experiment
~~~
