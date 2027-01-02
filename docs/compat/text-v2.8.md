# 文本、编码与识别 · S237–S240

[路线图](../ROADMAP-v2.8.md#batch-4) · [安装与改选](../SETUP.md) · [工具提交](https://github.com/matrixheaven/fsh/tree/306722313d948a34704bf7f1d3c9e1dd208d310d) · [逐字节样本](https://github.com/matrixheaven/fsh/blob/306722313d948a34704bf7f1d3c9e1dd208d310d/tests/text28.py)

默认 71 项不变。四个程序各自独立，安装时可单独选择，取消后不再占用对应 EXE 的空间。需要更多选项时可把自己的程序目录放到 PATH 前面，用 `type -a iconv` 查看顺序。四个入口都提供 `-h` 和 `--help`。

## 兼容范围

| 命令 | 本机参照 | 新增对照组 | 结果与取舍 |
|---|---|---:|---|
| column | util-linux 2.42.4 | 6 | 中文、组合字符、SGR、空列、输入输出分隔符和两档列宽的重定向字节一致 |
| xxd | 2026-06-16 | 18 | 0–255 字节及空输入正反向、分组、偏移、纯十六进制、大写一致 |
| iconv | GNU libiconv 1.19 | 19 | 四种编码两两转换、三种 UTF 输入的 BOM 一致 |
| file | file 5.48 | 9 | PNG、JPEG、GIF、ZIP、gzip、bzip2、XZ、中文文本、未知二进制的 MIME 类型一致 |

以上按退出码、stdout 字节和 stderr 有无计数。另有 100 组第二批历史用例。文件副作用、错误位置、真实终端、Windows API 和下列有意差异单独检查，不计入 52 组。没有按全量上游参数宣称兼容。

### column

`column -t -s , -o ' | ' data.txt` 保留空单元格。默认字段按空白拆分，显式分隔符按字符集合拆分，不支持 CSV 引号转义。使用 unicode-width 0.2.3，SGR 保留原字节且不占列宽，单元格内部 Tab 按 8 列展开为空格，和 util-linux 保留 Tab 字节有差异。空白行跳过，输入 UTF-8，输出 LF。表格缓存在内存中，长字段不截断。普通模式按终端宽度、COLUMNS 或 80 排列，`-c` 优先。系统 ConPTY 在 16 列窗口中核对第二字段起点在第 7 列，10 列窗口验证单列回退。

### xxd

`xxd -s 0x10 -l 8 -g 1 input` 以字节定位。`-c` 上限 4096，`-p -c 0` 不折行。hexyl 0.17.0 仅核对 `中文\n` 的七个字节 `e4 b8 ad e6 96 87 0a`，没有移植其界面或源码。

`xxd -r dump target` 先在内存校验记录，后按地址写入。`123456` 从偏移 2 写入 `4142` 后双方都是 `12AB56`。普通格式中双空格以后的显示区不参与解码。纯十六进制只允许十六进制和空白，上游 `-r -p` 遇 `abz` 仍写出 AB 并成功，本版失败且不改已有目标。同一输入输出文件及硬链接被拒绝。反向到 stdout 时拒绝倒退或单次超过 64 MiB 的空洞。写入阶段的磁盘故障不回滚。对已有目标请使用命令的第二个文件参数，Shell 的 `>` 会在命令启动前截断文件。

### iconv

`-f` 和 `-t` 缺省 UTF-8，`-l` 列别名，忽略大小写。UTF-8 / UTF8、UTF-16LE / UTF16LE、UTF-16BE / UTF16BE、GBK / CP936 / WINDOWS-936。显式端序把 BOM 作为字符保留，不自动添加或探测。拒绝 `-c`、`//IGNORE` 和 GB18030 四字节输入。无效序列、截断、代理项和无法表示的字符返回 1，报告每个源文件从 0 开始的错误字节偏移，已输出的有效前缀保留。已验证 65,536 字节分块处的多字节字符和代理对。

UTF 由 Rust 标准库处理，GBK 采用 encoding_rs 0.8.44 无替换接口。Windows 以 MultiByteToWideChar 严格模式和 WideCharToMultiByte 禁止最接近字符替代的模式，核对中文、欧元、截断和表情。CP936 只在这些样本上对照，未穷举全部映射。复用编解码器并启用 fast-gb-hanzi-encode 后，下面样本从 28.62 ms 降至 6.23 ms，程序从 435,712 增至 464,896 字节。保留 Mozilla Foundation MIT 和 WHATWG BSD-3-Clause 正文。

### file

`file -b --mime-type -` 从标准输入读取。自有规则在工具仓 `src/extra/file.rs`，采样前 64 KiB，另读最多 4 字节检查边界。按内容识别 ASCII、UTF-8、带 BOM 的 UTF-16、常用图片、PDF、PE 和归档头。仅验证签名，无法据此判断文件完整性。纯 GBK 无可靠标记时不猜编码。未知二进制返回 `data`。空输入简述为 `empty`，MIME 为 `inode/x-empty`，Git Bash 的空管道为 `application/x-empty`。

隔离对照 infer 0.19.0（关闭默认特性）能识别 PNG、ZIP、gzip 和真实 PE，但对空文件、UTF-8 和 UTF-16 BOM 样本未给出类型，对 `MZ` 加 70 个零也给出 PE。这里额外检查头偏移、PE 签名和可选头标记，伪样本返回 data。真实 PE 与外部 file 均识别为 PE32 系列。伪装成 .exe 的 PNG 仍识别为 PNG。Git for Windows 的 magic.mgc 为 10,793,952 字节，本版不分发该数据库或 infer。增加格式需手工维护签名、正反样本并重新构建 file，不会自动获得上游规则更新。

## Windows x64 本机采样

Windows 11 build 26300，Rust MSVC release。样本为 `中文,abc,42\n` 重复 16,384 次，共 224 KiB。输出到空设备，含进程启动，每组预热一次后取 11 次中位数。峰值工作集取每次进程读数的中位数。耗时不代表大文件吞吐。参照仅列 EXE，需另配 MSYS DLL、数据库等，不能直接等同于独立安装体积。

| 参数 | 本版 / 参照 EXE 字节 | 本版 / 参照 ms | 本版 / 参照峰值工作集字节 |
|---|---:|---:|---:|
| column -t -s , | 278016 / 67057 | 10.37 / 34.84 | 7602176 / 15732736 |
| xxd -p | 289280 / 23179 | 4.70 / 30.96 | 3923968 / 8003584 |
| iconv -f UTF-8 -t GBK | 464896 / 33037 | 6.23 / 12.61 | 3989504 / 8077312 |
| file -b --mime-type | 265728 / 24230 | 3.87 / 17.35 | 4210688 / 26898432 |

## 复跑

从主仓按[安装文档](../SETUP.md)准备相邻工具仓和构建环境。最后两条命令使用本机 Git for Windows 的参照目录，可按实际位置修改。去掉目录参数可离线验证固定期望和终端。

~~~powershell
cargo build --locked --release -j 2
python ../fsh-tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python -B -X utf8 packaging/licenses.py --check
python -B -X utf8 tests/windows/components28.py
python -B -X utf8 tests/windows/tool_encoding.py ../fsh-tools/target/test-all/fsh.exe --bin ../fsh-tools/target/test-all/bin --all-tools
$ref = "$env:LOCALAPPDATA/Programs/PortableGit/usr/bin"
python -B -X utf8 ../fsh-tools/tests/optional28.py $ref
python -B -X utf8 tests/windows/text28.py $ref
~~~

[组件回归](../../tests/windows/components28.py)覆盖 87 个入口、空 PATH、来源、断管和文件、`-c`、单帧 standby 各两种执行方式。[终端回归](../../tests/windows/text28.py)包括四项 Ctrl+C。[安装回归](../../tests/windows/setup.ps1)验证全选、四项组合、仅 iconv、升级、改选和卸载。中英文 CP936 / 65001 共 394 例零差异。两仓 Linux 仅通过 x86_64-unknown-linux-gnu 交叉检查。
