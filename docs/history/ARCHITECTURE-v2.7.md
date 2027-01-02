# 2.7 第四批 · 两仓边界与 Windows 成本

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

2027-01-01 · [进度](ROADMAP-v2.7.md#architecture) · [逐次样本与摘要](../architecture-v2.7.json) · [安装与卸载](../SETUP.md)

**影响体积最大的选择是是否安装工具。** 在这台 Windows x64 机器上，只装核心占 2.83 MiB。精选 10 项和全选 71 项只差 8 KiB。保留默认全选，用户可以减少 PATH 中的同名命令，或把自己的工具目录放在 bin 前面。若目标是尽量节约空间，选择只装核心。

## S186–S187 · 独立构建和独立升级

两仓以本地路径锁定 `fsh-runtime = "=0.1.0"`。各自提交 [runtime/](../../runtime/) 与 Cargo.lock。共享范围为文件身份、日历与时区、区域排序、数字格式以及环境字符串拆分。更新时同步源码、核对版本与锁文件。[构建测量](../../bench/architecture_build.py)对比两个归档的共享源码，发现漂移时中止测量。发布一个仓库无需在另一仓库上切分支。

工具构建已移除对旧主库提交、交互编辑器、补全包和 Shell 求值器的依赖。普通工具直接按可执行文件名运行。需要解释脚本的操作仍会启动配套的 fsh。核心通过 PATH 选中命令后才核对配套镜像的文件身份，不提供隐藏的工具查找路径。

[跨版本回归](../../tests/windows/runtime_v27.py)通过新核心配新工具、新核心配第三批工具、第三批核心配新工具三组验证。比较了纽约夏令时切换前后 Shell printf 与 date 的输出、逗号小数与 C 区域、稳定数值排序、env、timeout、xargs 和管道。日志轮换测试先建立硬链接，再将打开的日志改名并放入等长、同修改时间的新文件。tail -F 需要读到旧行、新行和追加行，Shell 的 -ef 也要从同一文件变为不同文件。命令哈希失效、切换区域后的匹配缓存和项目缓存另由主仓回归覆盖。

## S188 · 补全只读取数据

[JSON 模块](../../src/runtime/json.rs)用 J 表示数据，输入先验证 UTF-8。规则和包元数据使用 parse_rule，拒绝重复键（含转义后重名）、NaN、Infinity、溢出指数、孤立代理项和尾随数据。规则深度预算 32，项目夹具 16，数组占一层，对象与待填的键合占两层。项目与内嵌目录使用 parse_fixture，保留原有数字范围处理。普通 jq 命令的解析与求值留在工具仓。

本地规则读取上限 64 KiB，安装包内容上限 512 KiB，分别由入口检查。测试包含恰好达到上限、超出一字节和损坏的 UTF-8。核心未链接 jq 求值器，空 PATH 下 author、catalog、project、packages、query、depth、packed 通过。第三批曾给显式路径 ./jq 套用打包规则，现根据压缩目录的工具分组边界恢复保护，无需复制命令表。

## S189 · 从哪里改代码

| 入口 | 拆后入口行数 | 子模块与维护边界 |
|---|---:|---|
| [text](https://github.com/matrixheaven/fsh/tree/8f2ed1d041471cc1c0084a6393d297fe42cd95eb/src/applets/text) | 167 | records、follow、count、sort、fields 等负责原始记录、轮换、计数、排序和字段 |
| [jq](https://github.com/matrixheaven/fsh/tree/8f2ed1d041471cc1c0084a6393d297fe42cd95eb/src/applets/jq) | 97 | data、parser、filter、eval、builtins、update、output、cli。原始数据快速解析仍有 6,436 行 |
| [awk](https://github.com/matrixheaven/fsh/tree/8f2ed1d041471cc1c0084a6393d297fe42cd95eb/src/applets/awk) | 1,949 | syntax、values、arrays、records、fields、format、eval、execute、cli 等，CSV 随记录读取 |
| [sed](https://github.com/matrixheaven/fsh/tree/8f2ed1d041471cc1c0084a6393d297fe42cd95eb/src/applets/sed) | 30 | compile、regex_engine、execute、stream、substitute、fast、in_place、cli |
| [shell](../../src/shell/) | 4,571 | state、source、cache、redirect、process、pipeline、commands、loops |
| [builtins](../../src/builtins/) | 637 | options、help、directories、environment、printing、conditions、input、commands、jobs |

保留原调用入口。工具命令接收 argv、工作目录、继承环境和标准流，沿用各自解析器，返回退出码。快速路径只选择能处理的输入，Shell 不再解析工具参数。断管、信号与子进程收尾仍通过工具进程和系统句柄完成。拆分不承诺逐个函数最小化或所有文件都低于某个行数。

工具仓顺序为 [独立运行时](https://github.com/matrixheaven/fsh/commit/56318ebbf8a90df018dac1aecea2b0f2a9c7a683)、[text 与 jq 样板](https://github.com/matrixheaven/fsh/commit/1465f4ccc47b7e9f9eef0e66975c0b742d1cf707)、[awk 与 sed](https://github.com/matrixheaven/fsh/commit/746d5da0984f995837c45cb1365988afd38769b0)。样板前后干净构建用时 41.12 和 42.83 秒，样板的 32 项单测及 181 项 jq 固定集通过后再拆余下文件。时间为单次观察。

## S190 · 安装基准

同一份离线 setup.exe 为 **2,149,212 字节**。使用 /S /PORTABLE，在三个独立空目录安装并调用 uninstall.exe。精选 awk、sed、grep、jq、cat、wc、cut、sort、find、xargs。按卷与文件 ID 去重，实际分配取 FileStandardInfo.AllocationSize，含卸载程序、许可和清单，未计目录索引、文件系统元数据及安装包自身。

| 选择 | 文件名 / 唯一文件 | 逻辑字节 | 分配字节 | 启动 ms | 再启动一个 Shell ms | 两工具管道 ms |
|---|---:|---:|---:|---:|---:|---:|
| 核心 | 6 / 6 | 2,955,475 | 2,966,720 | 4.958 | 11.254 | wc 返回 127 |
| 精选 | 17 / 7 | 6,576,023 | 6,591,096 | 5.134 | 11.482 | 13.807 |
| 全选 | 78 / 7 | 6,582,787 | 6,599,288 | 5.045 | 11.176 | 14.519 |

启动为 `fsh -c ':'` 从创建到退出，嵌套列为执行 `bash -c ':'` 的总时长，增量约 6.1–6.4 ms。管道为 `printf abc | cat | wc -c`。仅暴露本次安装目录的 bin。每项预热一次，再取 11 次中位数。这些是非交互数据，首屏与按键延迟留给 S192–S195。

## S191 · 构建与模块成本

Windows x64 MSVC，rustc 1.100.1 (20ddd0171)，x86_64-pc-windows-msvc，静态 CRT。两仓发布参数均为 opt-level=z、fat LTO、单代码生成单元、strip、panic=abort、禁用增量，保留 sha2 和工具仓 md-5 的优化等级 3。每次从 git archive 创建无 .git 的空目录，使用已缓存依赖、--locked --offline -j 2 和独立 target。提交与锁文件 SHA-256 见原始样本。

第三批对照为主库 dddf2f4、工具库 62348c9，工具当时需要先提取旧运行时。第四批锁定 [核心 21b3fcf](https://github.com/matrixheaven/fsh/commit/21b3fcf) 和 [工具 8f2ed1d](https://github.com/matrixheaven/fsh/commit/8f2ed1d041471cc1c0084a6393d297fe42cd95eb)。第三批用留存发布程序测运行数据，另测干净编译，不计历史提取。跨批次包含多项代码变化。单变量实验分别从第四批完整构建移除补全管理 CLI 分派或 jq 两条分派路径，其余参数和依赖保持一致。实验程序仅用于测量。

| 构建 | 文件字节 | .text | .rdata | 干净构建 s | 启动 ms | 等待工作集 MiB | 吞吐 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 第三批核心 | 2,858,496 | 2,212,592 | 560,986 | 38.17 | 5.095 | 4.27 | 5.05 |
| 第四批核心 | 2,860,544 | 2,214,208 | 561,202 | 39.61 | 5.017 | 4.27 | 5.07 |
| 去补全 CLI | 2,697,216 | 2,073,392 | 542,226 | 37.54 | 5.165 | 4.27 | 5.03 |
| 第三批工具 | 3,709,952 | 2,938,672 | 672,650 | 48.97 | 5.323 | 4.71 | 1,316 |
| 第四批工具 | 3,619,328 | 2,858,416 | 665,462 | 43.96 | 5.411 | 4.73 | 1,316 |
| 去 jq | 3,091,456 | 2,389,392 | 616,814 | 36.03 | 5.221 | 4.71 | 1,328 |

.text 和 .rdata 取 PE 节虚拟长度。等待工作集取 5 个进程各等待 120 ms 的中位数，核心读到 standby 的 FSHR，工具为 wc -c 等待输入。工具启动使用空 stdin 的 wc -c。吞吐含进程启动，核心按五万次算术循环换算为百万次/秒，工具按 8 MiB 管道输入换算为 MiB/秒。两种吞吐单位不能横向比较。构建用时受机器负载影响，毫秒级差异不作为提速承诺。

单独移除补全 CLI 减少 163,328 字节，保留交互补全。单独移除 jq 减少 527,872 字节。共用相同 NSIS 暂存文件再压缩，完整、去 CLI、去 jq 分别为 2,148,927、2,082,713、1,962,466 字节。重打包会有时间戳与压缩波动。**不能相加推算同时移除的收益**，链接时优化、共用代码和整包压缩都会改变结果。

另开目录使用 -Cstrip=none、-Cdebuginfo=1 和 MSVC /MAP。按相邻代码符号地址差估算，核心的 builtins::run、editor::read、format_printf_bytes 约 31,831、25,206、24,021 字节，工具的 jq::run_core、awk 内建求值、jq::eval_inner 约 82,205、59,299、53,699 字节。地址差含对齐与内联，只用于找审阅重点。恢复发布参数再次干净编译，Cargo 报告 38.02 和 42.05 秒，两个文件长度均与表中完整版本一致。

## 回归和限制

- Windows 主仓 85 个单元测试、137 个兼容回归、5 个工具测试、3 个工作流均通过。工具仓 32 项通过，Windows 作业控制 36 项通过。env 句柄测试已按文件身份直接调用安装目录的 env.exe，保留正对照及泄漏断言。
- jq 固定集 181/181，另用 jq 1.7.1、seed 761 比较 2,537 项，0 差异、0 超时。安装器隔离注册表测试覆盖 71 个入口、改选、嵌套执行和卸载。原生路径、PowerShell、gzip 中止和 2.6 行为组通过可执行分支。
- 使用 Git Bash 5.3.20 和 Git 分发的工具，文件、-c、单帧 standby 各跑一次。每入口 awk/sed 16 项无差异，流式 10 项有 3 项仅诊断文本不同，日期 20 项有 5 项结果不同、1 项仅诊断不同。结果差异涉及负时间戳参考文件和 4 个纽约夏令时用例，本机 Git 参照的纽约时间显示 +0000。保留原有时区处理。对第三批与第四批的 138 组候选结果逐项比较，仅归一进程替换产生的随机临时文件名后，退出码、输出、诊断和文件一致。
- Linux x86_64 仅做两仓 cargo check --tests --locked --offline 交叉检查。未跑 CI，未测 Linux 实机、真实 UNC、需符号链接权限的分支和实际用户安装。setup.exe 未签名，NSIS 3.13 报告文件名兼容性加载警告 9000。

## 复跑

需已缓存依赖，使用空的输出目录。将第三批两份发布程序放在 target/old 下，分别命名为 flash-sh.exe 和 fsh-tools.exe。旧版仅用于历史对照，构建当前版本无需取旧源码。先按 [安装说明](../SETUP.md)准备 NSIS。

~~~powershell
python bench/architecture_build.py target/cost --core-ref 21b3fcf --tools-ref 8f2ed1d
$base = "target/cost"
$core = "$base/core-full/target/release/flash-sh.exe"
$tools = "$base/tools-full"
Copy-Item "$tools/target/release/fsh-tools.exe" "$tools/target/fsh-tools.exe"
New-Item -ItemType Directory -Force target/release
Copy-Item $core target/release/flash-sh.exe
pwsh -File packaging/build-setup.ps1 -Tools $tools -SkipBuild
python tests/windows/runtime_v27.py $core "$tools/target/fsh-tools.exe" --baseline target/old
python bench/architecture_windows.py $base target/release/setup.exe target/old target/result.json --makensis (Get-Command makensis.exe).Source
~~~
