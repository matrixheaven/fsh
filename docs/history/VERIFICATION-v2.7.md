# Roadmap 2.7 · 第五至十批候选验收

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

2027-01-01 · [进度与门槛](ROADMAP-v2.7.md#release) · [迁移与回退](PRODUCT-v2.7.md) · [安装器](../SETUP.md)

**本轮交付源码和本地测试包，暂缓正式发布。** Windows 核心与可选工具已分开验证。系统 ConPTY 的普通按键超过 5 ms 预算。原候选跳过的符号链接成功分支已在 2.7.0 单独补验。安装选择在同机新目录复现，未在第二台机器验证。Linux 只做编译检查。没有签发新版、改动现有安装或运行 CI。

## 冻结产物

Windows 11 x64 10.0.26300.10251，NTFS，Ryzen 7 9850X3D，PowerShell 7.7.1，Python 3.12.10。Rust 1.100.1（20ddd0171），LLVM 23.1.5，目标 `x86_64-pc-windows-msvc`。对照为第四批核心 `6ab5c2d` 与工具 `8f2ed1d`。本轮主仓代码 [b1789dd](https://github.com/matrixheaven/fsh/commit/b1789ddc1552dfc99d3df31ecab574bf48c2f75e)，工具代码 [3ad62c1](https://github.com/matrixheaven/fsh-tools/commit/3ad62c141085bde591751aedc7caa932ba1b4b09)，[b11aae9](https://github.com/matrixheaven/fsh-tools/commit/b11aae9b417faabe6581cacc4042e29d03048edc) 仅更新报告。Cargo 版本均为 `2.3.0`。

| 文件 | 字节 | SHA-256 |
|---|---:|---|
| target/release/flash-sh.exe 与 fsh.exe | 2,886,144 | `6b0e4960f91b842e66a8d7a538607a50d49e3c0869c9b843f800c462cabd7725` |
| fsh-tools/target/fsh-tools.exe | 3,597,824 | `1fa09e5999d9e4209af8b856e4080ced5bc8c959b110b48c350a3041e3c85100` |
| target/release/setup.exe | 2,163,414 | `17fc40036370cd41a4d075a3cf1de350a49adfbff0dcb5ce54f1e0888fc2a505` |

[主仓锁文件](../../Cargo.lock) SHA-256 为 `e7cca02ce4d3297b9f0dc046fa71f294ea3b753d899185896906f6fbe10a6850`。[工具仓锁文件](https://github.com/matrixheaven/fsh-tools/blob/b11aae9b417faabe6581cacc4042e29d03048edc/Cargo.lock) 为 `d3908a498955d88cd5afe59dd8392335df4336c27f3e7b509ab7fb25104954da`。Linux `x86_64-unknown-linux-gnu` 两仓同一套锁与源码，仅 `cargo check --tests`，无已运行的 ELF、字节或摘要。未把 Windows 结果外推到 Linux。

## S192–S208 · 终端、选型和工具

- [五宿主与原始采样](TERMINAL-v2.7.md)区分输出管道、控制台缓冲与真实 GUI 帧。保留逐键尺寸检查、光标飘移保护及查询失败后的整区重绘。旧式输入和默认模式合计 960 次缩放。直接创建的经典控制台连续通过 30 轮，早期双层宿主的额外输入原因未确认。
- [Rust 选型与实验](../compat/reuse-v2.7.md)按命令比较。保留自研 wc、cp 和 diff。diffy 仅作为测试侧补丁应用器。独立 uu_wc 补测 GNU 9.0 缺少的 `--total=only`。sysinfo 暂缓。1,000 个单帧 worker 和 1,000 次同进程库调用分开统计。
- [工具仓 S201–S208 报告](https://github.com/matrixheaven/fsh-tools/blob/b11aae9b417faabe6581cacc4042e29d03048edc/docs/WORKFLOWS-v2.7.md)共 22 项，21 通过、1 跳过。通过项包括 SMB 回环目录、目录 ACL 拒绝、硬链接、断开目录联接的 `touch -h`、轮转、Ctrl+C 和进程树。Windows 拒绝创建符号链接，WinError 1314 后源和旧目标保留。
- 2027-01-02（UTC+8）用 2.7.0 安装版（核心 `b22ddcfd`、工具 `bf23b11e`）完成 [S206 复测](https://github.com/matrixheaven/fsh-tools/blob/b7ae6020b797fd06e3606a4adef3242643c50eb5/docs/WORKFLOWS-v2.7.md#s206-复测)。普通权限下三项通过并核对拒绝时保留原文件，临时提权只运行 `test_s206_symlink`，验证创建、断链、`touch -h` 和链接环。此次补验不改变原候选的统计。
- `sort -S` 控制分块目标，不能限制总工作集。盘满为限额写入器模拟。最终 `-o` 写入中失败可能留下部分输出。重要数据请先写新文件并校验，再替换。`timeout --foreground` 返回 125，不启动子进程。原生作业的 fg 只能等待。外部 sleep 的 Ctrl+Z 不能等同于协作作业暂停。

## S209–S217 · 来源、帮助、切换和迁移

| 范围 | 可复跑证据和结果 |
|---|---|
| PE 与版本 | [资源生成](../../version.rs)同时写入四段数值 2.3.0.0 和文本 2.3.0。检查两镜像、安装器、`--version`、[已安装应用与 Get-Command](../../tests/windows/setup.ps1)。另以同一生成器编译 2.3.0-rc.1+local，数值不变，保留预发布文本且 IsPreRelease 为真。两个 Rust 镜像均有原始文件名。NSIS 安装器与卸载器共用版本资源，OriginalFilename 为空 |
| 来源拼写与帮助 | [产品测试](../../tests/windows/product_v27.py)在 NTFS 大小写敏感目录保留 MiXeD.CMD 与 mixed.cmd，另验证 PATHEXT 顺序和仅文档文件不被误判。fr_FR 默认英文，zh_CN 中文。核心、6 个模式、24 个补全子命令、71 个工具均实际调用，保留 9 个业务 -h |
| 参数提示 | [2.6 索引](../compat/applet-v2.6-options.csv) 933 条加 [2.7 变更](../compat/options-v2.7.csv) 16 行，其中 8 个新增，合并 941 条。逐项检查 888 个提示均有行为记录，保留受限状态。这个检查不代表 941 个参数均与 GNU 相同 |
| Tab 与推荐 | 实际 ConPTY 输入 gzip -S、stat -c 和 grep -h，核对中文空格文件、压缩字节和输出。切换 PATH 后用真实 argv 打印器检查文件回退，再切回配套 gzip 解压。另有[有签名离线目录、窄屏选择和取消](../../tests/completions/recommend.py) |
| 按需发现 | 链接和网络目录保守跳过。确实不存在的本地目录不遮挡后续工具。验证 `--find` 不执行同名标记程序，能提示缺失的相邻 MSYS 运行库，说明 Shell 自调用。保留显式用户规则。PE 元数据不提供信任背书 |
| 三种来源 | [本机来源工作流](../../tests/windows/sources_v27.py)使用隔离 PATH、PortableGit gzip 1.15 与 GNU Awk 5.4.2、独立 jq 1.7.1。文件、-c、单帧 standby 各两种模式，双向 gzip、CRLF CSV、同名程序升级和移位、参数及快照通过。外部 jq 在中文路径 `-L .` 的模块失败与直接调用相同，ASCII 模块目录可用。配套 jq 拒绝模块 |
| 安装选择 | [导出脚本](../../packaging/Get-Selection.ps1)只保留命令名。旧版安装到新目录的清单重放覆盖 none、awk 和 sed、全选。[离线复验包](../compat/upgrade-v2.7.md#第二台-windows-的离线复验)在本机已解包验证，未验证第二台物理主机 |

## S218–S220 · 独立分发

[配对测试](../../tests/windows/runtime_v27.py)对新核心与新工具、新核心与旧工具、旧核心与新工具均通过。覆盖时区、区域、命令转发、超时、文件身份和同名轮转。仅核心由[空 PATH 工作流](../../tests/workflow_v15.rs)和[安装器演练](../compat/upgrade-v2.7.md)核对，内建可用，缺失外部命令返回 127。

完整流式进程替换与按来源提供的参数提示需要配套版本。Windows 仅向匹配镜像的 cat、head、tee 交付专用管道端点。换成旧核心、旧镜像或第三方程序时不保证边生产边读取。需要读取后才能决定如何解析的参数沿用普通展开，避免把专用编号交给换入的程序。普通文件回读与流式输入分别回归。Unix 已保留原有 fd 并跳过被占用的编号，只做交叉编译。

| 分发环节 | 来源、条件和负责人 |
|---|---|
| Windows 核心和工具 | 两仓 MIT，分别使用各自锁文件和 runtime。`dumpbin /dependents` 检出 kernel32、ntdll、api-ms-win-core-synch-l1-2-0、bcrypt、bcryptprimitives，工具另有 advapi32。核心只在检查匹配工具时从 System32 加载 version.dll。运行无需另装 Git 或 Rust |
| 依赖和源码 | [离线生成器](../../packaging/licenses.py)核对 45 个锁定 registry 包，其中工具仓 24 个，含构建和平台依赖。[清单](../../THIRD_PARTY_LICENSES.md)列版本、上游和许可，选用 MIT，unicode-ident 另含 Unicode-3.0。[正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)和 NOTICE 随安装交付。实验依赖不进入产物 |
| 安装与卸载 | 使用 Windows SDK rc.exe、.NET Framework 4.x 编译器和 NSIS 3.13。安装器调用系统 .NET Framework，依赖系统 ADVAPI32、SHELL32、ole32、COMCTL32、USER32、GDI32、KERNEL32。NSIS SDK 的 COPYING 列 zlib/libpng 和 LZMA 的 CPL 1.0 链接例外。未修改压缩模块。签发前须复查所用 SDK、Modern UI 和插件声明与完整来源，保留对应通知。NSIS 9000 的 setup.exe 兼容性加载警告和未签名状态仍在 |
| 维护和撤回 | fsh 维护者复核核心、锁定工具提交、安装器和摘要。fsh-tools 维护者复核工具行为及锁文件。补全目录由独立仓维护和签发。这些为仓库职责，尚无本次二进制签发记录。发生问题时暂停相应下载，公布受影响摘要并提供上一份可信安装器或单包回滚。缺少来源、许可核验、维护或签发信息时不分发 |
| Linux 和外部工具 | Linux 暂不分发。Git、GNU、jq、uutils、diffy、sysinfo 和独立 ConPTY 仅供本地测试或选择。保留外部程序和依赖的原安装渠道。补全包不安装可执行程序 |

**分发决定**　保留一个可选共享镜像。全选比只装两项多 7,639 字节，来自记录文件。变更一个工具仍需更换共享镜像并重连入口。[增量成本和升级时间](../compat/upgrade-v2.7.md)列出去重前后与降级实测。暂不拆成 71 份发布物，不向 Shell 启动路径增加包管理。

## S221–S224 · 回归和发布判定

| 验收组 | 最终结果 |
|---|---|
| Rust | 主仓 86 + 6 + 137 + 6 + 4 = 239，通过。工具仓 33 通过。Linux x86_64 两仓 tests 交叉检查通过，主仓保留六条未使用代码等警告 |
| Git Bash 5.3.20 | [严格固定集](../../tests/conformance/run.py) 490 条中 482 原样、4 归一后匹配，3 条 umask 既有差异，1 条 Windows read 换行差异。语义 29 组单列。运行器自检通过 |
| 工具固定集 | [详细记录](../compat/history-v2.7.md)中 A/B/C 一致 92/14/11，差 12/55/1，跳过 2/2/0。707 项中 560 同、124 差、23 仅本机。124 中 84 仅 stderr。历史 543 个一致项无退化，另 164 项已复核，8 组补测通过 |
| awk 和 jq | awk 固定 61、CSV 5 均通过。jq 快照 181/181，聚焦 24 和种子 761 扩展 2,537 均 0 差异。后两组比较退出码、stdout 和 stderr 有无。模块、诊断反例独立记录 |
| 工作流 | [S29](../../tests/workflow_v15.rs) 的备选工具、中文 NUL 清单、CRLF 原地修改和[新三入口工作流](../../tests/applets_v26.rs)通过。[原生调用](../../tests/windows/interop_v23.py)含 30 次嵌套探针及 6 组 PowerShell 单次写入检查。坏 EXE 实测，WindowsApps 1920 走模拟创建错误。另跑真实 UNC 回环读写、22 项 Windows 测试、36 项作业、[流式替换](../../tests/compat-edge/procsub_streaming.py)、清理及 I/O 合约 |
| 交互寿命 | [10,000 次](../../tests/windows/soak_v20.py)后保存 2,000 条历史。按脚本口径私有内存增长 348,160 字节，句柄、线程净增长均 0，末次无子进程或临时文件 |
| 性能 | [交互分组](TERMINAL-v2.7.md)与[非交互三轮及复测](../compat/noninteractive-v2.7.md)独立记录。核心约 2.75 MiB，低于 6 MiB 上限。19 组非交互测试复测后无持续超过 5% 的回退。静态导入版本库的试验版引起启动回退，正式候选已按需加载。`command -v` 保留原路径，避免脚本每次查询额外访问文件系统 |
| 恢复 | [旧安装脚本](../../tests/windows/install_v20.py)使用真实 2.0.0（ea68edcb）验证中断、占用、冲突、回滚和保留用户文件。[注册表沙箱](../../tests/windows/setup.ps1)通过。[新旧安装包](../compat/upgrade-v2.7.md)同为 2.3.0 的不同构建，三种选择共 18 步，另测取消、权限和占用。仅本地文件和无效代理，未物理断网、断电或抓包 |

**交互预算**　系统 ConPTY 单会话普通按键 P95 为 16.056 ms，最小回显 16.051 ms，均高于 5 ms。独立版对应为 0.221 和 0.166 ms。系统首屏串行复测 23.94–24.32 ms，并发下 34.96–36.95 ms。交错矩阵空闲工作集中位最高 5.61 MiB。两种宿主均有静态与热补全超过 5 ms 的档位。Windows Terminal 和 VS Code 的热菜单筛选可见时间 P95 分别为 13.595 和 42.102 ms，后者超过 30 ms。默认不附带独立宿主。

**回退顺序**　主程序用已校验的上一份安装器和旧选择重装，再核对摘要与 PATH。工具可先用绝对路径或调 PATH 并执行 `hash -r`。补全单包用 disable 或 rollback，必要时在启动前设 `FSH_COMPLETIONS=off` 或 `FSH_MODERN=off`。换行、解释器和原生环境回退见[迁移表](PRODUCT-v2.7.md)。本次未更换 catalog-2 或默认宿主。

## 如何复跑

先按[安装说明](../SETUP.md)构建两仓和测试 bin。基线文件须独立保存，旧镜像、旧 setup 和旧核心的哈希见[升级报告](../compat/upgrade-v2.7.md)。以下 Windows 命令要求指定已受信的本地工具和目录。其余原始样本和复跑命令见各专项报告。

~~~powershell
$exe = 'target/release/flash-sh.exe'
$env:FSH_TEST_BIN = (Resolve-Path ../fsh-tools/target/test-install/bin).Path
$env:PATH = "$env:FSH_TEST_BIN;$env:PATH"
$gitBin = "$env:LOCALAPPDATA/Programs/PortableGit/usr/bin"
$jq = 'target/s56-jq-ref/jq.exe'
cargo test --locked -j 2 -- --test-threads=1
python -B -X utf8 tests/windows/product_v27.py $exe
python -B -X utf8 tests/windows/sources_v27.py $exe --git-bin $gitBin --jq $jq
python -B -X utf8 tests/windows/runtime_v27.py $exe ../fsh-tools/target/fsh-tools.exe --baseline target/verify27/baseline
python -B -X utf8 tests/compat-edge/procsub_streaming.py $exe
python -B -X utf8 tests/windows/soak_v20.py $exe --json target/soak.json
python -B -X utf8 tests/conformance/run.py $exe --ref "$gitBin/../../bin/bash.exe" --strict
python -B -X utf8 tests/jq/run.py $exe --expected-only
python -B -X utf8 tests/jq/edge_run.py --flash $exe --jq $jq --json target/jq24.json --focused tests/jq/edge_cases.json
python -B -X utf8 tests/jq/edge_run.py --flash $exe --jq $jq --json target/jq2537.json --seed 761
python -B -X utf8 packaging/licenses.py --check
~~~

[候选校验器](../../tests/release/candidate.py)在 Windows 使用 PowerShell 7 和 MSVC dumpbin，核对 PE、命令行、导入库和清单中的每个文件。用户指南、路线图、帮助索引和安装脚本可离线查看。未随包附带的源码与原始样本链接固定到清单记录的提交，打开这些链接需要联网。主仓 `b1789dd` 干净工作树生成的 Windows 核心包清单列 42 个文件，二次验哈希、PE 元数据与本地链接均通过。单独修改副本中的 README.md 后，校验器按预期拒绝。清单本身需由可信渠道验证，不能代替签名。
