# 2.8 第一、二批 · Windows 选装与命令验收

[路线图](../ROADMAP-v2.8.md) · [安装、导出与降级](../SETUP.md) · [工具仓交付清单](https://github.com/matrixheaven/fsh/blob/b49e49e25e0e247cce8b64b2c9c38e7a3037ce20/components.json)

本轮为 Windows x64 MSVC 本机开发验证，PE 版本沿用 2.7.0。使用注册表隔离的无签名 NSIS 安装器，未更新本机在用版本。Linux 仅通过 x86_64-unknown-linux-gnu 的 cargo check。安装器构建时仍有 NSIS 9000 文件名兼容性警告。

## S225–S228 · 选择和占用

新安装默认 71 项，另有两组共享工具及一个独立程序。工具仓 `tools.txt` 保存默认基线，`components.json` 指定各组的入口、载荷、依赖、源文件和默认开关。外部程序只参与 PATH 查找。补全、`type -a` 与 `--doctor --find` 跟随实际命中位置。安装器不会登记或卸载其他目录的程序。

离线测试安装包为 2,378,157 字节，联网下载量为 0。以下是便携安装后的文件长度合计，按文件 ID 去重。合计含 Shell、卸载器、许可、来源和选择记录，不含临时文件或文件系统分配开销。签名、注册表测试标识和构建版本会改变结果。

| 安装选择 | 工具程序字节 | 安装目录总字节 |
|---|---:|---:|
| 仅 Shell | 0 | 3,012,305 |
| truncate | 238,592 | 3,251,033 |
| base32 | 388,096 | 3,400,649 |
| base32、sha512sum | 388,096 | 3,400,775 |
| csplit | 1,063,424 | 4,075,975 |
| 仅别名 gawk | 3,618,304 | 6,630,852 |
| 全部 79 项 | 5,308,416 | 8,330,382 |

实际读取中文组件页，首次显示 3,618,304 字节，重开只装 base32 和 csplit 的目录显示自定义及 1,451,520 字节。多选同组命令仅多出清单和文件系统记录。原有 71 个入口中只留一个仍需要整个旧镜像。

[安装测试](../../tests/windows/setup.ps1)覆盖 950 与 951 字符边界、重复和未知名称、仅别名、增减组、共享文件最后一次移除、锁定、模拟空间不足和移动文件时抛出中断异常、编辑过的文件、外部同名文件、原 PATH 和卸载。用本机留存的 2.7.0 安装器（SHA-256 前缀 `f0228e26cdbc4d82`）在隔离目录升级 gawk、sed，确认自动恢复选择。改为全选并卸载后再用旧版复装。未做断电或强杀进程恢复测试。旧安装器无法解析新增记录，必须先用新版卸载。

[来源检查](../../packaging/components.py)核对构建摘要、PE 配套版本（由构建脚本检查）、源码与许可文本。安装时再次核对选中的程序摘要。`SOURCES.txt` 提供每个入口与工具仓提交、源码、程序和依赖的映射，`commands.txt` 只列已选入口。移植文件、数据、原生依赖和上游二进制使用独立记录。当前没有另带的第三方程序或数据，未配置部署规则的外部资产会阻止打包。四种资产各验证缺声明、摘要错误、缺源码提供方式、缺版本，共 16 个负例。摘要用于一致性检查，发行时仍需独立校验安装包签名。

<a id="limits"></a>
## S229–S232 · 已验证范围

[工具回归](https://github.com/matrixheaven/fsh/blob/b49e49e25e0e247cce8b64b2c9c38e7a3037ce20/tests/optional28.py)与 Git for Windows 的 GNU coreutils 9.0 对照 100 组。比较状态、标准输出、是否有诊断或操作后的文件内容，诊断文字未逐字比较。另有本地保护性用例。各命令仅开放帮助列出的范围。

| 命令 | GNU 组数 | 重点与边界 |
|---|---:|---|
| base32 | 28 | 空输入至 1 MiB + 3 字节，折行、解码、非法填充。错误前可能已输出部分数据 |
| cksum | 14 | POSIX CRC、长度、文件名、混合缺失。仅支持 crc |
| sha1sum、sha512sum | 各 12 | RustCrypto 与现有清单前端。Windows 默认二进制标记，文本标记也按原字节计算。另验含反斜杠的中文路径与 CRLF 清单。SHA-1 仅兼容旧清单 |
| numfmt | 14 | SI、IEC、IEC-i、字段、五种舍入与四种错误策略。另验德语小数逗号。受 u128 范围限制，未实现任意输出格式 |
| unexpand | 6 | 行首、整行、混合制表、指定列与 CRLF。另与 expand 做中文往返，字符宽度沿用现有表 |
| csplit | 5 | 行号、基本正则、重复、跳过、编号、无匹配、保留策略。拒绝覆盖已有文件。未支持正则偏移、反向引用 |
| truncate | 9 | 绝对、相对、倍数、上下限、跳过缺失。另验错误前后摘要与增长读零。未保证底层卷稀疏分配，未实现 -r |

[交付测试](../../tests/windows/components28.py)验证共享和独立文件身份、PATH 优先级、空 PATH、断管、独立 ConPTY 中 Ctrl+C 取消 csplit 后返回 130 且分片消失。文件、`-c` 和单帧 standby 各跑默认和 `FLASH_SH_NO_INPROC=1`，比较结果与目录快照。编码测试使用 CP936 和 CP65001，各有中文 102 项和英文 79 项，共 362 项。原有 71 项产品回归、79 项补全表与 35 个工具库单元测试通过。

[候选选择](https://github.com/matrixheaven/fsh/tree/b49e49e25e0e247cce8b64b2c9c38e7a3037ce20/integrations/uutils)和[启动原始样本](https://github.com/matrixheaven/fsh/blob/b49e49e25e0e247cce8b64b2c9c38e7a3037ce20/tests/results/optional28-windows.json)单独记录。每项预热一次、九次独立进程，计进程创建到回收及峰值工作集。默认输入 `abc`，numfmt 用 `--to=si 1500`，csplit 用两行输入按第二行切分，truncate 调整为 1024 字节。本仓中位数 3.66–4.61 ms。uutils 0.13.0 独立程序用默认 release 配置，numfmt 大小写存在差异。这批短输入不足以判定大文件吞吐，完整性能矩阵留在 S262。

## 复跑

按[开发说明](../SETUP.md)构建两个仓库。以下命令在主仓 PowerShell 中运行。传入的旧安装器应为自行核对过的可信文件，没有旧安装器时省略 `-PreviousSetup`。

~~~powershell
python ../fsh-tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python packaging/licenses.py --check
python -B tests/windows/components28.py
python -B tests/windows/tool_encoding.py ../fsh-tools/target/test-all/fsh.exe --bin ../fsh-tools/target/test-all/bin --all-tools
python ../fsh-tools/tests/optional28.py "C:/Program Files/Git/usr/bin"
python tests/completions/catalog.py target/release/flash-sh.exe
./tests/windows/setup.ps1 -MakeNSIS $makeNSIS -PreviousSetup $previousSetup
~~~
