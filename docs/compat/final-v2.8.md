# Roadmap 2.8 · 补丁、独立工具与交付验收

2027-01-02 · Windows 11 x64 10.0.26300 · [路线图](../ROADMAP-v2.8.md#batch-8) · [安装与回退](../SETUP.md) · [逐入口清单](delivery-v2.8.csv) · [原始性能记录](measurements-v2.8.json)

## 2.8.0 增补 rsync · 2027-01-02

本次交付 111 个命令入口、22 份工具程序，默认 71 个。[构建树清单](delivery-v2.8.csv)记录签名前摘要。原 110 项的数据保留在下文作为历史对照。新增独立选项使用 [fsh-tools 构建脚本和补丁](https://github.com/matrixheaven/fsh-tools/tree/fceb1f735e363b3bd5ce49f3a6e9dab592208686/tools/rsync)，改用 miniz_oxide，此次 MSVC 构建未再出现 LNK4098 或 LNK4217。仍有上游 lint 和已弃用方法警告。

- 本地签名安装器 58,513,456 字节，SHA-256 `FA6AC5FBFD0ED17DAB9ED3431A7B1BF5DB6A86B61E99D07F71FD9D95F5EE4A2E`。Windows 未信任本地证书根。没有发布 GitHub Release。
- 签名前沙盒默认安装 6,754,947 字节，全选 83,998,173 字节。选装 rsync 时同时安装 43,891,564 字节的 `rsync-source.tar.xz`，包含已打补丁的源树、GPL、构建说明、280 个依赖的源代码和许可。取消选择移除两个文件，默认安装不写入它们。
- 便携升级、干净降级、移除选项及卸载通过。本机原 110 项安装升级后，核对 127 个安装文件和 111 个命令入口摘要。已安装的签名 rsync 再跑中断、新建竞争和重启恢复通过，`rsync --dr` 可补全 `--dry-run`。
- 实测 490 个编码用例无差异，rsync 按上游版本输出核对。PATH、空 PATH、补全、六种脚本入口组合和本地同步通过。关闭帮助输出管道时 rsync 返回 1。远端、守护及 ACL 尚未验证。

## 历史候选构建

**候选构建可安装 110 个命令，71 个默认，39 个按需勾选。** 版本保持 2.7.0。新增 patch、rg、fd、bat 共 16,965,120 字节。Edit 沿用系统安装，rsync 只评估外部程序。未更改用户安装，未签发或发布。S256 和 S263 缺独立环境，系统 ConPTY 延迟仍超预算。

## 2.8.0 本机升级复验

2027-01-02 · 以上候选数据和原始性能样本保留原版本。此次将两个仓库同步到 2.8.0，[工具仓提交](https://github.com/matrixheaven/fsh-tools/tree/564539dd39c3c3bda046734a468384a8c9b801a3)与安装目录的 SOURCES.txt 一致。

- 沙盒覆盖默认 71 项、全选 110 项、切换组件、便携升级、降级及卸载。另用签名安装器从本机 2.7.0 全选升级，返回 0。核对全部 125 条安装文件摘要、110 条命令映射、卸载登记和 PATH。机器已有系统 tar 优先。
- 本地签名安装器 8,868,376 字节，SHA-256 为 `1A1DC04F2033E27F536F8650834ADD82A37773B414D5489626AE1B05ABAF5FE6`。本地签发者与旧版一致，Windows 不信任其根证书。rg、fd、bat 保留上游摘要。未上传安装器。
- 构建树 486 项编码检查通过。安装树首轮在 CP936 的 `mv --help` 等待终端标记超时，完整重跑 486 项无差异。`printf "fsh test" | zstd | unzstd` 往返通过，两端暂不支持 `-q`。

## 补丁和恢复

```bash
diff -u -L a/config -L b/config config updated > change.diff
patch --dry-run -p1 -i change.diff
patch -p1 -b -r conflict.diff -i change.diff
patch --dry-run -R -p1 -i change.diff
```

`diff` 发现差异会返回 1。使用 `set -e` 的脚本应单独处理该状态。`patch` 成功返回 0，冲突或输入错误返回 1。最后一行仅预演反向操作。

- [本地实现](https://github.com/matrixheaven/fsh-tools/blob/1d5e49a2b2718630819f84f116a61b532b0197c5/src/applets/patch.rs)支持从 `---`、`+++` 开始的 UTF-8 统一文本差异、CRLF、末行无换行、中文空格名及 `/dev/null` 增删。使用首个非空设备路径，反向应用也不改选另一文件。只在已存在的父目录内工作。整份补丁和单个源文件各限 32 MiB，最多 1024 个目标，计划中新旧文件合计限 128 MiB。
- 精确匹配优先，偏移只查前后 1000 行且须唯一。拒绝父目录、盘符、绝对路径、设备名、流路径、重复目标、已存在的联接及只读文件。不支持模糊删减上下文、Git 二进制补丁、重命名元数据、目录创建。其他文本格式可使用 GNU patch，Git 格式可使用 `git apply --check`。不要并发改动目标目录。路径检查无法防止其他进程在检查和替换之间改动目录。
- 预演不创建备份或拒绝文件。整批先检查，内容冲突时 `-r FILE` 保存整份未应用差异，拒绝覆盖已有文件。写入时逐文件提交，每个成功路径输出 `applied`。后续文件被锁定时先前更改仍在。按输出清单恢复 `.orig` 或只对已提交部分使用 `-R`。新建文件没有原件，删除前确认仍是本次写入的内容。替换文件会改变文件身份，不保证保留原硬链接关系或全部元数据。
- [Windows 回归](../../tests/windows/patch28.py)使用本地 diff 输出，对照 GNU patch 2.8.1 与测试侧 diffy。五组换行组合双向验证，另查偏移、重复、拒绝文件、第二目标锁定后反向恢复、联接与外部哨兵。工具仓另有六次调用。GNU patch 和 diffy 均不随安装器分发。

## rsync 选型

**2027-01-02 · Windows 本地修复复验（首次试编）。** [补丁、GPL 许可与构建方法](https://github.com/matrixheaven/fsh-tools/tree/24a354a02e3cae62862c6a71054709bc874bfb29/tools/rsync)基于上游 `94226093b02650dde1e6f264dbfdf9f00716a078`。补丁在干净的上游索引中重放，所得源码与本地修订 `53753c1` 相同。以下原版测试数据保留作对照。

默认本地复制普通文件时先写入同目录临时文件，写入期间启用 Windows 关闭时删除，完成后才改名。新建时若另一进程已创建目标，保留对方内容并返回 23。原版源码自编译后可复现。修复版连续五轮通过，每轮分别在新建、覆盖时等待进程至少写入 64 KiB 再强制终止，检查目录无残留、旧内容与时间不变、重跑内容和时间一致。另测并发创建、递归、只读及显式模式正常完成。

保护范围限默认本地文件内容。解除删除标记到改名之间仍可能留下完整临时文件。元数据、整棵目录、显式 `--inplace` 等选项和断电不在保证范围内。构建时 zlib-ng 静态链接报告 LNK4098/LNK4217，分发前需核对运行库。远端仍待 S256。没有改动已安装的 2.8.0。


2027-01-02 再查上游并复测，oc-rsync 0.6.4 中断后仍留下 196,608 字节的未完成文件。另核对三个项目的 README，未将它们打包为 rsync。

| 候选 | 适用范围 |
| --- | --- |
| [rsync-win](https://github.com/rn7s2/rsync-win) | Rust 包装器，运行依赖随附的 Cygwin 程序 |
| [rusync](https://github.com/your-tools/rusync) | 精简本地同步，缺少所需的预演和排除选项 |
| [fast_rsync](https://github.com/dropbox/fast_rsync) | 增量计算库，未提供完整同步命令 |

[oc-rsync v0.6.4](https://github.com/oferchen/rsync/releases/tag/v0.6.4) · [对应源码](https://github.com/oferchen/rsync/tree/v0.6.4) · GPL-3.0-or-later · [本地回归](../../tests/windows/sync28.py)

Windows x86_64 ZIP 中 `rsync.exe` 和 `oc-rsync.exe` 均为 5,085,184 字节，SHA-256 均为 `cd39d64e845a414d3154a617463a310259691d2d13c62bdd96e1c3671ecbb6bb`。版本输出的命令名随入口变化，协议 32。没有复制、重命名或分发该程序。若以后纳入安装包，需一并安排 GPL 许可和对应源码交付。

| 场景 | 隔离目录结果 |
|---|---|
| `src/` 和 `src` | 前者同步内容，后者在已存在的目标内建立 src 目录 |
| `-rti --omit-dir-times --exclude=*.tmp --delete` | 加 `-n` 的计划与执行输出相同。删除 old、复制中文文件、保留目标 b.tmp、排除源 a.tmp。再次执行无变更。中文路径在清单中显示为转义字节 |
| 文件时间与只读目标 | 此 NTFS 样本时间差 0 ns。只读目标返回 23，旧内容保留 |
| 目录联接 | 本地预演跳过并给出提示，外部哨兵不变。未证明其他链接策略等价 |
| 强制终止与恢复 | 4 MiB 文件按 512 KiB/s 限速，约 350 ms 后终止。目标留下 196,608 字节，重新执行后字节一致。不能把目标存在当作同步成功 |

**S256 待验。** 未获明确指定的测试端点，未连接服务器。SSH 参数及空格路径、连接失败、断线重试、状态和凭据保护、守护模式、跨机 ACL 与链接恢复分别待验。后续仅在指定的隔离目录内复验，保留脱敏结果。fsh 不为本地失败自动选择远端。

## 独立程序

| 程序 | 选择与验证 |
|---|---|
| Microsoft Edit 1.2.1 | Windows System32 已提供。ConPTY 中经 fsh 启动，中文空格路径保存、取消、撤销、退出码 0、光标可见性、输入输出模式、代码页和继续输入通过。缺少时从 [Microsoft Edit](https://github.com/microsoft/edit/releases) 自行选装 |
| ripgrep 16.0.0 | `rg` 保持原名。递归、隐藏及忽略文件、NUL 列表、颜色、0/1/2 状态通过。显式指定二进制文件可报告命中，`-a` 输出匹配文本 |
| fd 10.5.2 | 隐藏项、忽略规则、默认跳过目录联接通过。`fd -0` 经 `xargs -0` 交给真实 Python 参数打印程序，中文空格路径保持一个参数 |
| bat 0.27.0 | 主题、语法着色、宽度参数、重定向通过。窄终端中使用 less 后翻页、缩放、按 q 一次退出。缺少指定分页器会提示并输出到末行。资源说明见 `bat --acknowledgements` |

[上游 ZIP、原始 EXE 双摘要与作者](https://github.com/matrixheaven/fsh-tools/blob/1d5e49a2b2718630819f84f116a61b532b0197c5/upstream.json)固定 Windows x64 版本。原始程序不重签。安装目录 SOURCES.txt 含三份 MIT 许可与 PCRE2 10.45 声明。四个新程序的 PE 导入表只有系统组件。原 grep、find、cat 不变。上游 CLI 保留原帮助和断管行为。用 `type -a rg` 核对路径，`fsh --doctor --find rg` 按摘要识别固定版本。版本变更后要更新摘要、声明和帮助回归。

## 同版本核验

[工具仓 1d5e49a](https://github.com/matrixheaven/fsh-tools/tree/1d5e49a2b2718630819f84f116a61b532b0197c5) 与主仓候选使用同一份清单。默认树、全选树及安装器暂存文件逐项核对，21 份工具程序映射到 110 个入口。清单中的共享程序大小按镜像计一次。`completion_rule` 是复用的规则名，不代表两个命令执行语义完全相同。

| 产物 | 字节 | SHA-256 |
|---|---:|---|
| fsh.exe | 2,904,064 | `082271ccf3c14351dae8f9b4853f5d97532c122adf2a1a8530ed45ac4699157e` |
| fsh-tools.exe | 3,624,448 | `cc44dfb5d1238be992f29de5b1e64b25df903b18a45e0f1e25ebb310931de60b` |
| 隔离 setup.exe | 8,822,271 | `27311764dd6cfb2dadbee8781af8c3159d824630d9695777ef16262d971dce7b` |

- 历史固定集独立计数。A/B/C 各 106/71/12 例，一致 92/14/11，跳过 2/2/0。707 项中 560 一致、124 差异、23 仅本机，84 项只差 stderr。543 个原一致项全部保留，164 条复核及 8 组补测通过。awk 61、CSV 5 通过。口径同 [2.7](history-v2.7.md)。
- 新增测试分别见[补丁](../../tests/windows/patch28.py)、[本地同步](../../tests/windows/sync28.py)、[独立程序](../../tests/windows/independent28.py)。[组件验证](../../tests/windows/components28.py)覆盖空 PATH、同名优先级、断管、错误缓存、文件、`-c`、单帧 standby 各两种执行模式。补全 110 入口共 96 条工具规则。CP936 和 CP65001 各中文 133、英文 110，共 486 次无差异。less、rg、fd、bat 用版本输出测代码页，原帮助另验。
- 主仓单测 86、兼容回归 137、applets 6、工作流 4，工具仓单测 38 通过。两仓 Linux x64 仅交叉编译检查。旧压缩回归创建文件符号链接返回 1314，未重验该成功分支。

<a id="performance"></a>
## 性能与空间

[三轮交错 A/B](../../bench/noninteractive_v27.py)每轮每侧九次，先预热和检查输出。第七批留存的核心与本轮核心共用本轮工具镜像。19 组端到端中位耗时均未回退超过 5%。`-c` 为 4.877 ms，`-lc` 4.732 ms，脚本 5.119 ms，standby 5.368 ms。12 段管道首测创建阶段 +6.13%，复测总耗时 +3.95%、运行阶段 +5.36%。再单独交错三轮各 21 次，端到端 36.275 → 36.168 ms，运行阶段 −0.53%。

[工具对照](../../bench/optional28.py)分别预热一次，随后九次交替，检查解压字节或搜索结果。耗时含启动、管道与退出，P95 取最近秩，九次时为最大值。gzip 输入为伪随机半块重复两次。搜索项目含 32 个目录、1024 份文件，每文件命中一行。

| 场景 | 中位 ms | P95 ms | 峰值工作集字节 | 输出字节 |
|---|---:|---:|---:|---:|
| 8 KiB 本地 gzip | 13.694 | 14.713 | 6,041,600 | 4,207 |
| 8 KiB GNU gzip 1.15 | 23.545 | 26.132 | 8,753,152 | 4,207 |
| 16 MiB 本地 gzip | 353.209 | 428.181 | 6,045,696 | 16,779,879 |
| 16 MiB GNU gzip | 313.014 | 367.568 | 9,035,776 | 16,779,794 |
| 本地 grep | 52.135 | 53.414 | 6,766,592 | 7,168 |
| rg | 47.956 | 51.650 | 7,573,504 | 7,168 |

系统 ConPTY 首屏 11 次中位 37.28 ms，对照 37.49 ms。150 次按键 P95 为 15.60 ms，对照 15.55 ms，最小 Win32 回显 15.63 ms。候选 60 秒空闲工作集中位 5,013,504 字节，CPU 增量 0 ms。首屏和按键仍超过 30/5 ms 预算。最小回显也有相近延迟，不能据此断言全部耗时来自宿主。此次未重跑完整补全延迟矩阵。保留旧版本供回退，暂缓发布。

| 隔离安装组合 | 硬链接去重后字节 |
|---|---:|
| 仅 Shell | 3,120,742 |
| 默认 71 项 | 6,753,652 |
| 仅 unzstd / 仅 zstdcat | 3,871,073 / 3,871,075 |
| 仅 tar | 4,528,478 |
| 仅 patch、rg、fd、bat | 20,086,335 |
| 全选 110 项 | 32,548,983 |

[安装测试](../../tests/windows/setup.ps1)使用同一未签名测试包，注册表重定向至独立子键。验证改选、文件锁定、磁盘不足模拟、中断回滚、原 PATH、外来文件、共享程序、便携升级、卸载后降级和清理。NSIS 仍有 setup.exe 文件名兼容性警告。**S263 待验**，同机隔离目录不能替代干净实机。第二台机器须另记 OS、安装包摘要、离线安装选择、版本、PATH、卸载前后快照，与 [S217](upgrade-v2.7.md#第二台-windows-的离线复验) 分开归档。

## 复跑入口

按[构建说明](../SETUP.md#开发与复跑)准备依赖。下面的路径变量分别指本机已有的独立参照、前一版程序和测试安装暂存目录。历史回归需使用全新的输出目录。非交互对照和工具计时应单独串行执行。

```powershell
$exe = "target/release/flash-sh.exe"
$tree = "../fsh-tools/target/test-all"
$img = "$tree/bin/fsh-tools.exe"
python -B ../fsh-tools/build.py --all-tools --stage-shell $exe
python -B ../fsh-tools/build.py --stage-shell $exe
python -B tests/windows/patch28.py "$gitBin/patch.exe" $patchBytes
python -B -X utf8 tests/windows/sync28.py "$tree/bin/rsync.exe"
python -B tests/windows/independent28.py
python -B tests/windows/components28.py
python -B tests/windows/tool_encoding.py "$tree/fsh.exe" --bin "$tree/bin" --all-tools
python -B tests/reuse/history.py $exe ../fsh-tools/target/test-install/bin --out target/new-history
python -B bench/noninteractive_v27.py $base $img $exe $img target/ab.json --samples 9
python -B bench/optional28.py "$gitBin/gzip.exe" target/optional.json
python -B bench/interactive_windows.py $exe --starts 11 --keys 150 --control-keys 100 --idle-seconds 60 --json target/tty.json
./tests/windows/setup.ps1 -MakeNSIS $nsis -PreviousSetup $previous
python -B tests/windows/matrix28.py target/delivery.csv $stage
```
