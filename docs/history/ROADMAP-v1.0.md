# fsh 路线图 v1.0 · Windows 原生交互式 Shell（归档）

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

> 这份文档归档自 `306918b`，记录从 `flash-sh 1.2.3` 到 `2.0.0-rc.1` 的建设过程。文中的版本、测试数据和勾选状态对应当时的构建。后续工作见 [fsh 路线图 v2.0](ROADMAP-v2.0.md)。
>
> 未关闭的 I09 中文输入与宽字符、R02 真实宿主、R05 发布审查已转入 [v2.0 的候选验收](ROADMAP-v2.0.md#release)。R03 已有八小时通过记录，见[原始验收说明](#v20)。

[当前基线](#baseline) · [架构与启动规则](#design) · [准备工作](#foundation) · [v1.3 交互](#v13) · [v1.4 兼容](#v14) · [v1.5 Windows](#v15) · [v1.6 体验](#v16) · [v2.0 发布](#v20) · [性能](#performance) · [验证命令](#verify) · [交接记录](#handoff)

## 目标与交付顺序

在 Windows Terminal、传统控制台和 VS Code 终端输入 `fsh`，能直接编辑和执行 Bash 命令，运行交互程序，中断后回到原会话。已有的脚本和命令行调用继续使用同一个 Rust 引擎，保持单文件分发，无需安装 Git Bash、WSL、MSYS2 或额外的解释器运行时。

用 Linux 上的 GNU Bash 5.3 检查语言和交互语义，用 Git Bash 交叉检查 Windows 上的实际工作流。对进程组、权限和文件系统行为，分别记录可完全复现、需要适配和平台无法提供的能力。每项结论都要有能复跑的用例。

| 阶段 | 用户能看到的结果 | 开始条件 | 交付判断 |
|---|---|---|---|
| 准备工作 | 可以复现现有差异，知道本次修改有没有拖慢脚本 | 当前主分支 | 两个参照环境、终端测试和性能基线可重复 |
| v1.3 | 能把 `fsh` 当日常终端，输错命令或按 Ctrl+C 后可以继续 | B01–B04 | 同一会话完成编辑、执行、中断、补全、退出 |
| v1.4 | 常用 Bash 脚本、后台作业和流式管道行为可预测 | 交互循环和前台中断已稳定 | 通过作业与 I/O 测试，逐项列出平台差异 |
| v1.5 | 在干净 Windows 上完成文件、文本和进程操作 | 命令查找与字节语义已确定 | 精简 PATH 下运行，安装目录外无必需工具 |
| v1.6 | 可以按需启用高亮、建议、主题和终端集成 | 编辑、历史与补全接口已稳定 | 增强功能可关闭，慢目录和大仓库不阻塞输入 |
| v2.0 | 可以安装、长期使用、升级和回退 | 前述核心场景有自动化覆盖 | 发布候选通过兼容、性能、稳定性和回退演练 |

**第一个可演示版本**只做 B01–B04、I01–I05。启动后输入 `x=42`，执行多行 `if`，故意输入语法错误，打断 `sleep 30`，再打印 `"$x"`。能看到 `42`、进程号不变、终端回显正常，才开始扩充编辑器。B05 的临时文件修复可独立推进，须在 v1.3 发布前完成。

<a id="baseline"></a>

## 1. 当前基线与已知差异

### 1.1 先认清三个入口

| 入口 | 用途 | 易混淆点 |
|---|---|---|
| `target/release/flash-sh.exe` | Cargo 构建产物，开发与 CI 的候选程序 | 测试时显式传绝对路径，避免测到旧安装 |
| `%LOCALAPPDATA%\Programs\fl-bash\fsh.exe` | 本机独立安装名，面向用户的首选命令 | 文件改名后 `--version` 仍显示 `flash-sh`。不要用名称或大小推断构建来源 |
| `bash.exe` | 本机留给 Git Bash，作为 Windows 参照 | `fsh` 内裸写 `bash` 或 `sh` 当前默认回到自身。对照测试必须指定真实 GNU Bash 的绝对路径 |

当前可用 `FLASH_SH_SELF_SH=0` 关闭自转发，`1` 则强制启用。只在需要的子进程环境中设置。关闭它也会改变 `sh` 的解析，精简 PATH 中可能没有外部 `sh`。详见 [self_shell 与命令解析](../../src/shell.rs) 和 [env 的查找逻辑](../../tools/src/applets/sys_ops.rs)。

### 1.2 已有证据

下面是一次 Windows x64 本地核查。功能测试使用仓库构建产物。性能抽样使用本机安装的 `fsh.exe`，两者文件哈希不同，后续比较要重新锁定同一构建配置。

| 项目 | 观察值 | 后续使用方式 |
|---|---:|---|
| Rust 单元与集成回归 | 65 + 99 项通过 | 新增测试后按失败及跳过原因判断，保留新增的覆盖 |
| Windows 进程树与作业 | 35/35 | [job_control.py](../../tests/windows/job_control.py) 是前台中断改造的回归集 |
| 预热协议与内置 jq | 5/5、181/181 | 验证命令隔离、输入输出和预期结果 |
| Git Bash 5.3.20 文件模式对照 | 479/490 | 仅比较该套件中的退出码与标准输出。不能外推为 Bash 全部功能的兼容率 |
| 安装版体积 | 3,854,336 B，约 3.68 MiB | 区分 MSVC stable 和 GNU 精简发行构建 |
| `-c 'echo hi'` 中位耗时 | fsh 5.20 ms，Git Bash 25.20 ms | 预热 3 次，随后各启动 21 个新进程 |
| 峰值内存与预热往返 | fsh 5.1 MiB，预热 1.24 ms | 内存按仓库脚本取 5 次样本，预热延迟从 `FSHR` 握手后起算 |

**490 项里的 11 项差异应分开处理。**

| 数量 | 现象 | 归属与处理 |
|---:|---|---|
| 4 | 算术诊断输出含不同的随机测试目录 | B02 只替换运行器生成的脚本路径，保留行号、错误内容和原始结果 |
| 2 | 校验和文本的二进制标记不同 | C06 单独测试默认模式、显式模式和交叉校验 |
| 1 | Git Bash 参照环境没有 `jq` | B02 标记参照缺失，继续运行固定预期测试 |
| 1 | Windows 上 `read -r` 去掉 CR | C04 决定并验证换行策略 |
| 3 | `stat`、`chmod` 缺失，嵌套 Shell 的 `umask` 也有差异 | C05、W03、W04 分开检查工具、状态继承与实际权限 |

另外两项影响日常使用的复现独立于这 490 项。`head -n 1 <(echo first; sleep 1; echo last)` 会等生产者结束，超时退出时两次观察到临时文件残留。`set -P` 返回成功后，`shopt -qo physical` 仍返回 1。对应 B05、C01 和 C03。

<a id="design"></a>

## 2. 设计边界与源码入口

### 2.1 共用引擎，按需创建会话

```text
入口分流
  ├─ --check / --inspect        只解析，不启动用户会话
  ├─ --standby / 内置工具入口    保持原协议和快速路径
  ├─ -c / 脚本 / 重定向输入       沿用原有批处理逻辑
  └─ 交互会话                    读取输入 → 判断是否完整 → 执行 → 恢复终端
                                      ↓
                共享 Parser、Shell、展开、内建命令、工具、管道与进程管理
```

| 现有实现 | 可以复用的能力 | 建议修改的位置 |
|---|---|---|
| [main.rs](../../src/main.rs) | 参数解析、`run_bash_env`、`execute_stdin`、`finish_execute` | 在执行前一次性决定交互和登录模式 |
| [parser.rs](../../src/parser.rs) 与 [shell.rs](../../src/shell.rs) | `parse_next_line`、`ParseError.incomplete`、`run_stdin_stream`、`run_top_line` | 提取可共享的完整性判断。交互层处理重试，脚本入口保留退出策略 |
| [expand.rs](../../src/expand.rs) | `prompt_expand` 的部分提示符转义、`process_subst` | 拆分提示符内容和显示宽度，分离流式传输与文件回退 |
| [builtins.rs](../../src/builtins.rs) 与 [jobs.rs](../../src/jobs.rs) | `read`、`mapfile`、`jobs`、`wait`、`disown`、作业表及取消标记 | 统一标准输入交接，区分前台、后台和进程替换任务 |
| [proc.rs](../../src/proc.rs) 与 [win_spawn.rs](../../src/proc/win_spawn.rs) | 控制台事件、Job Object、句柄继承、进程等待 | 将会话退出和前台取消拆开，保留非交互进程树回收 |
| [path.rs](../../src/path.rs)、[fast.rs](https://github.com/matrixheaven/fsh/blob/ee2f4ae900d5b0c95159acf011cd30072536a01c/src/fast.rs)、[applets](../../tools/src/applets/mod.rs) | 路径转换、进程内执行、工具注册 | 补全与实际执行共享查找规则，新增工具同时验证多种执行路径 |
| [check.rs](../../src/check.rs) 与 [安全边界](../../SECURITY.md) | 静态检查与 AST 摘要 | 新语法同步更新检查器，分析过程不运行配置、补全或提示符命令 |

[`src/interactive/`](../../src/interactive/) 将会话循环、终端适配、编辑、提示符、历史和补全按职责拆开。会话持有一个长期存在的 `Shell`。编辑缓冲区、终端句柄和历史缓存只归会话所有，避免在管道或子 Shell 克隆时复制。Windows 编辑器复用 `windows-sys`，并用 `unicode-segmentation` 和 `unicode-width` 计算字符簇与列宽。[依赖许可](../../THIRD_PARTY_LICENSES.md)

### 2.2 启动行为矩阵

以下是 v1.3 的启动规则。输入来源、交互模式、登录状态和行编辑能力分别判断。

| 入口 | 会话与配置 | 可观察的结果 |
|---|---|---|
| `fsh`，标准输入和标准错误均为终端 | 自动交互，非登录 | `$-` 含 `i`。提示符走标准错误，重定向标准输出时文件里只有命令结果 |
| `fsh -s` | 仍从标准输入读取，根据终端条件选择交互 | 参数保留给 `$@`。管道输入不出现提示符，`read` 能接着读数据 |
| `fsh -i` 或 `fsh -il` | 强制交互。后者加载登录配置 | 无可用控制台时退到逐行输入，避免向管道发送屏幕控制序列 |
| `fsh -ic '…'` | 交互语义，命令来自 `-c` | 加载相应配置，只执行一次，完成后退出，不等待下一行 |
| `fsh -c '…'`、脚本、管道输入 | 非交互，保留现有 `BASH_ENV` 规则 | 不初始化编辑器、历史、主题或 Git 查询 |
| `fsh -lc '…'` | 默认沿用非交互快速启动 | `shopt -q login_shell` 返回成功，保留 `BASH_ENV`，跳过登录配置 |
| `--standby`、工具多调用入口 | 保持各自的输入契约 | 预热握手前没有提示输出，单次命令读不到协议流 |
| `--check=read-only`、`--inspect`、`-n` | 禁止执行用户启动脚本和交互钩子 | 放入会写标记文件的配置，分析后标记仍不存在 |

**启动文件**　非登录交互会话默认读取 `~/.fshrc`。`--bashrc` 改用 `~/.bashrc`，`--rcfile FILE` 指定配置，`--norc` 跳过。交互登录模式按顺序选取首个可读的 `~/.bash_profile`、`~/.bash_login`、`~/.profile`，退出时读取 `~/.bash_logout`。`--noprofile` 跳过登录和退出配置。Unix 先读 `/etc/profile`，Windows 没有系统级 profile 映射。

### 2.3 终端所有权

1. 等待命令时，编辑器持有输入，按需使用 Win32 控制台事件或 VT 序列。启动时保存原始模式，逐项探测能力。
2. 执行 `read`、`cat` 或外部程序前，暂停编辑，交还未消费的输入并恢复程序需要的终端模式。前台程序结束前，编辑器不得抢读。
3. 前台任务结束、中断或启动失败时，先恢复控制台、光标和粘贴状态，再显示下一个提示符。退出会话时还原调用者的设置。
4. 普通命令直接继承可用终端。ConPTY 用于自动化交互测试，以及确有隔离需求且验证有效的场景。测试端并行处理输入和输出，关闭期间继续排空输出并设置超时。

<a id="foundation"></a>

## 3. 准备工作 · 先让每次修改都能验证

- [x] **B01 固定测试环境。** 记录构建、系统、产物和参照程序，并在两种 PATH 环境下验证候选。Linux CI 使用固定 SHA-256 校验值的 GNU Bash 5.3 源码构建参照。
- [x] **B02 整理差分报告。** 保留原始结果，单独报告规范化一致、参照或候选缺少工具、超时、平台差异、已知兼容缺口和其余行为差异。Windows 和 Linux CI 的严格模式均会因意外差异和超时失败。
- [x] **B03 建立交互测试驱动。** ConPTY 驱动支持按键、等待特定输出、调整窗口和发送 Ctrl+C。它使用临时工作目录和独立 HOME，失败时保留去掉终端控制序列和测试路径的记录。
- [x] **B04 锁定资源基线。** 三轮测量覆盖普通启动、内置管道、外部进程和预热协议。报告包含原始样本、输出校验、体积及进程树峰值内存。
- [x] **B05 修复超时和中断后的临时文件残留。** 在退出前清理本次进程替换创建的文件。测试覆盖正常退出、超时、Ctrl+C、嵌套和并发会话。

### 准备阶段验收记录

实现提交 `d013331`。本地参照为 Git Bash 5.3.20，目标为 `x86_64-pc-windows-msvc`，Rust 1.100.1，PowerShell 7.7.1。候选与已安装的 `fsh.exe` 分别核对了 `$BASH` 和 `$BASH_VERSION`。仅保留 Windows 系统目录的 PATH 下，内置管道和嵌套 Shell 在开启及关闭进程内优化时均通过。[环境和性能记录工具](../../bench/verify_baseline.py)

- **差分。** Git Bash 对照原始一致 479/490，规范化后 483/490。剩余 7 项包含 3 项 Windows 行为差异、3 项候选缺少工具和 1 项参照缺少 jq。故意改变退出码与两端同时超时，均由严格模式判为失败。[运行器验证](../../tests/conformance/verify_runner.py)
- **CI 差分基线。** Windows CI 的 PATH 包含本机测试缺少的工具，规范化后为 485/490。两项 `umask` 差异与上次 CI 的退出码和输出相同，分别由 C05 和 W04 跟踪。Linux 固定参照 GNU Bash 5.3.0 后为 489/490，剩余 `p4-defer-test-t-and-p` 检查了错误的标准输入描述符，由 C01 跟踪。三项只有在平台、退出码及两个输出流都符合记录时才归类为 `known-difference`，仍保留在报告中。
- **终端。** 准备阶段的回显、100 → 72 列缩放、Ctrl+C 和两种启动形式均通过。当时 `fsh` 和 `fsh -i` 的 `$-` 都没有 `i`。v1.3 的 CI 已切换为 `--expect-interactive`。[终端冒烟测试](../../tests/windows/terminal_smoke.py)
- **清理。** 用旧二进制复现超时及 Ctrl+C 均可留下 `.ps` 文件。新二进制在同样测试中只保留预先放入的哨兵文件。调用外部 Python 按路径打开临时文件仍能成功，超时时待执行的输出消费者不会被启动。[清理测试](../../tests/compat-edge/procsub_cleanup.py)
- **基础回归。** Windows Rust 164 项、内置 jq 181 项、Windows 进程树 35 项及预热 5 项通过。

B05 将临时文件登记和退出清理放在同一把锁内，避免超时与文件创建同时发生时漏删。Windows 在结束 Job Object 前清理，Unix 在首次创建进程替换文件时启动信号处理线程。保留旧程序通过普通路径打开临时文件的能力。若进程被直接强制结束，或 Windows 外部程序打开文件时禁止共享删除，仍可能残留临时文件。每个用例应使用独立临时目录，后续流式进程替换会进一步减少这类文件。

三轮同产物对照的延迟变动均在 3.3% 以内。以下为修改前基线各轮中位数和修改后的逐轮变化。候选体积为 3,854,848 字节，基线为 3,854,336 字节，基线启动峰值内存三轮均为 5.1 MiB。测量仅覆盖这台机器和下列负载。

| 负载 | 基线中位数（ms） | 候选相较基线 |
|---|---|---|
| 普通启动 | 4.96 / 5.05 / 5.15 | +1.59% / −0.72% / −0.28% |
| 内置管道 | 5.39 / 6.86 / 5.54 | +3.62% / −18.89% / +0.67% |
| 外部进程 | 20.96 / 21.36 / 22.11 | +0.73% / −1.94% / −5.12% |
| 预热往返 | 1.15 / 1.16 / 1.20 | −2.11% / −1.90% / −5.80% |

本地原始报告为 `target/prep-same-binary.json`、`target/prep-before-after.json` 和 `target/conformance-prep-after.json`。到其他机器复现时，用相同构建目标生成一份新的基线报告。

<a id="v13"></a>

## 4. v1.3 · 从能读命令到能长期交互

### 4.1 第一个可演示会话

先用系统行输入验证执行循环，保留一个不依赖高级编辑功能的回退路径。

- [x] **I01 分流启动模式。** 按第 2 节矩阵为参数组合和句柄类型写表驱动测试。实现 `-i`、`-l`、`--login` 及组合参数，更新 `$-`、`shopt -q login_shell` 和帮助。验证 `-c`、脚本、`-s`、静态分析、预热协议没有新增输出。
- [x] **I02 建立终端适配层。** 保存输入和输出模式、光标状态，支持读取、换行、刷新与恢复。用会修改控制台模式的测试子程序覆盖正常退出、非零退出和无法启动。父终端应恢复回显，重定向文件中不得出现 VT 控制字符。
- [x] **I03 复用解析器完成会话循环。** 每轮区分完整、待续和错误三种结果。待续使用 `PS2`，错误清空本次输入并设置状态 2，成功只执行一次。覆盖引号、反斜杠续行、`if`、函数、管道、Heredoc，验证同一会话的变量、别名、函数、工作目录和退出码能够保留。
- [x] **I04 分离错误与退出。** 为 `Flow` 各分支写出交互和脚本预期，覆盖错误展开、命令不存在、`return`、`set -e`、`exit 7` 与 EOF。按 GNU Bash 参照验证哪些错误应回到提示符。显式退出必须只运行一次 `EXIT` trap，并向父进程返回正确状态。
- [x] **I05 实现前台中断。** 编辑时 Ctrl+C 放弃整段输入，包括等待中的 Heredoc。执行时中断当前前台作业，包括内置循环、阻塞读取、原生子进程和混合管道。无自定义 trap 时下一条 `echo $?` 应得到 130，后台哨兵继续运行，非交互超时仍返回 124。

Windows 的 `CTRL_C_EVENT` 无法可靠地限制到指定的进程组。控制台回调只记录事件并唤醒等待者，由会话代码处理取消。分别验证共享控制台广播、可协作取消的内置命令和独立前台 Job Object，避免向整个共享控制台重复广播。用超时兜底时只回收当前前台任务。将 Ctrl+Break、窗口关闭和父进程消失作为独立用例。

**首次验收脚本**　在同一个交互窗口逐行输入。等到 `sleep` 开始后按 Ctrl+C，再执行最后两行。测试驱动应同时观察提示符变化、进程存活和输出。

```bash
x=42
echo "$$"
if [[ $x == 42 ]]; then
  echo ok
fi
if then
echo "$?"
sleep 30
printf 'status=%s x=%s pid=%s\n' "$?" "$x" "$$"
exit 7
```

预期依次看到进程号、`ok`、语法错误、`2` 和 `status=130 x=42 pid=原进程号`。退出后在 PowerShell 7 检查 `$LASTEXITCODE` 为 7。

### 4.2 配置、编辑与日常操作

- [x] **I06 实现启动文件。** 按第 2 节约定，在临时 HOME 中给每个配置写入不同标记，验证加载顺序、只加载一次、缺失或不可读时的诊断，以及 `--norc`、`--noprofile`、`--rcfile`。用含空格的中文 HOME 和两个并行会话复测。
- [x] **I07 实现提示符。** 支持 `PS1`、`PS2`、`PROMPT_COMMAND` 和常用转义。测试 `\u`、`\h`、`\w`、`\W`、`\$` 与 `\[...\]` 的不可见区域。后者不占显示列。验证上一条命令的状态可被提示符读取，重绘和窗口缩放不会重复执行钩子。
- [x] **I08 行编辑。** 支持左右移动、Home、End、退格、Delete、Ctrl+A/E/U/K/W、Ctrl+L。空行 Ctrl+D 退出，非空行按编辑语义处理。用纯按键序列测试行首、行尾、撤销和跨行删除，原始缓冲区与最终执行文本须一致。
- [ ] **I09 中文与宽字符。** 分开记录 UTF-8 字节位置、可编辑的字符簇和终端显示列。覆盖中文输入法提交、组合音标、Emoji、制表符和窄窗口换行。缩放后再插入或删除字符，确保光标位置正确、没有残影或半个字符。
- [x] **I10 历史记录。** 先做内存历史、上下键、草稿恢复、Ctrl+R 搜索和 `history`，再支持 `HISTFILE`、`HISTSIZE`、`HISTFILESIZE`、`HISTCONTROL` 和 `HISTIGNORE`。默认独立历史文件。验证关闭持久化、并发追加、多行命令和防止敏感输入落盘，`read -s` 的回答不得写入历史。
- [x] **I11 基础 Tab 补全。** 识别命令位置和参数位置，覆盖函数、内建命令、Applet、PATH、文件和目录。验证引号、空格、中文、盘符、反斜杠和重复候选。按 Tab 不执行当前行中的命令替换。候选插入后用打印参数的程序核对实际参数。
- [x] **I12 终端交接与发布回归。** Windows Terminal、Win32 控制台和 VS Code 集成终端均在真实宿主中运行同一验收脚本。它检查 `read -r`、读取标准输入的外部程序、嵌套 `fsh` 和全屏程序，以及每次交接后的编辑和退出状态。首次会话验收、Win32 控制台与 ConPTY 生命周期测试已纳入 CI。

**v1.3 完成条件**　B01–B05 与 I01–I12 有验收记录。同一会话连续中断 100 次仍能输入，关闭会话后没有遗留的测试子进程或临时文件。脚本模式不读取交互配置，不新增常驻线程。

<a id="v13-acceptance"></a>

### 4.3 v1.3 候选验收记录

| 项目 | 已验证 | 待确认或边界 |
|---|---|---|
| I01、I06 启动 | 自动与强制交互、登录配置顺序、中文空格 HOME、缺失与读取失败、`-c`、`-lc`、`-s`、脚本及静态模式隔离 | `-lc` 保留项目原有快速启动 |
| I02、I12 终端交接 | Windows 11 10.0.26300 上的 Win32 控制台、Windows Terminal 1.25.3551.0 和 VS Code 1.151.1 通过同一套真实宿主回放。另测启动器被结束后会话仍可用，断开 ConPTY 后 Shell、后台进程和临时文件均回收 | VS Code 使用隔离的 ZIP 和扩展，按键通过控制台回放。实际输入法和显示验收由 I09 跟踪 |
| I03、I04 会话状态 | 多行结构、Heredoc、反斜杠续行、错误后继续输入、变量、别名、函数、目录和进程号保留。`exit 7` 与 EOF 均验证返回值和一次 `EXIT` trap | 显式启用 `set -e` 后，未受保护的失败会结束交互会话 |
| I05 前台中断 | 编辑与 Heredoc 取消，`sleep`、内置循环、阻塞 `read`、原生进程和混合管道中断，Ctrl+Break，连续 100 次取消和后台哨兵存活。超时仍返回 124 | Windows 进程按测试覆盖的控制台场景取消。暂停、继续和完整作业控制由 C07–C08 跟踪 |
| I07、I08 编辑 | `PS1`、`PS2`、常用转义、`PROMPT_COMMAND` 保留上一条状态，重绘不额外运行钩子。基础光标移动、删除、撤销、清屏、搜索和空行 Ctrl+D；`--nolineediting` 可回退 | Unix 使用系统行输入。提示符支持状态和简单变量插值，命令可放进 `PROMPT_COMMAND`。Readline 配置由 C11 跟踪 |
| I09 Unicode | 编辑器分别使用 UTF-8 字节偏移、Unicode 字符簇边界和终端行列。自动化先缩窄再放宽窗口，在换行前后编辑中文、组合音标、Emoji 和字面制表符。验证 Win32 屏幕缓冲区、实际光标坐标和旧行清除，另测外部程序收到的 Unicode 参数 | Windows Terminal 的微软拼音候选提交与窄窗编辑已人工复测。候选取消、字形和其他宿主见下方验收范围 |
| I10、I11 历史与补全 | 多行历史、大小限制、过滤、并行追加和关闭持久化。`read -s` 回答不回显、不落盘。Tab 支持字面命令和路径候选，覆盖带空格、中文、引号和 Windows 路径，补全过程不运行命令替换 | 仅支持基础候选和 `history [-c] [count]`；可编程补全由 C10 跟踪 |

**I09 真实输入法验收**　实现提交 `95f2eea`。用同一构建分别在 Windows Terminal、传统控制台和 VS Code 集成终端执行以下步骤。记录宿主版本、所用字体、输入法和验收结果。

1. 输入 `printf '<%s>\n' '`，切换到微软拼音，键入 `zhongwen` 并选择候选「中文」。候选确认应仅把「中文」送入编辑行。随后取消另一次尚未确认的组合，确认命令未改变。
2. 在同一个引号内粘贴 `é🙂👨‍👩‍👧‍👦`（`e` 后是 U+0301），按 Ctrl+V 后按 Tab 插入字面制表符，再输入 `Z'`。缩窄窗口直到命令换行，再放宽。
3. 在每种宽度下用左右键跨过中文、组合音标和 Emoji，用 Backspace 或 Delete 删掉一个完整字符簇，并在同处重新插入。检查光标停在字符簇边界，未出现半个字符或旧行残影，也没有擦掉上方的历史输出。回车后核对 `printf` 收到的内容。

2026 年 12 月 28 日，Windows 11 的 Windows Terminal 1.25.3551.0 使用下文 MSVC x64 候选复测。用户用微软拼音提交「中文」，缩窄窗口至命令换行，再移动光标、插入字符并分别用退格和 Delete 删除。用户确认光标、重绘和回显正常，结果文件核对为 `E4 B8 AD E6 96 87 0A`。首次试跑只留下换行，未计入通过。本次未单独记录字体及候选取消，也未覆盖传统控制台和 VS Code 的真实输入法。

2026 年 12 月 29 日，用户对 v2.0 RC 追加了缩窄后再放宽窗口的复测。重绘后旧的部分命令仍留在上一行，完整命令又显示在下一行。最终 `received:` 的 Unicode 参数正确，但屏幕残影违反 I09 标准，因此 Windows Terminal 的缩放验收记为失败，I09 不通过。候选的 `tests/windows/unicode_console.py` 单次 ConPTY 短测通过，但没有复现 Windows Terminal 的实际屏幕重排。之前只缩窄窗口的结果不覆盖这条失败。需要修复并重新人工复测后，再继续其他宿主。

2026 年 12 月 29 日，第一版修复根据缩放后的光标行推断清屏起点。单元测试和 ConPTY Unicode 缩放回归通过，但 Windows Terminal 人工复测在第 4 步刚缩窄窗口时，就出现了重复的 `RC-ACCEPT> probe ...` 和另起一行的 Unicode 文本。本轮只记录了屏幕现象，未验证按 Enter 后的参数。I09 仍未通过。

第二版调整在旧编辑起点和新宽度推算的起点中选择较早一行，避免窗口变宽、逻辑行数减少时漏清旧内容。用户随后确认 Windows Terminal 缩窄再放宽正常，但光标左右经过家庭 Emoji 时字形会短暂消失再出现。用户还报告 VS Code 集成终端缩放后命令重影。手测使用的是独立目录中的旧构建，源码中的新修正仍需用户在实际宿主复核，I09 暂不通过。

第三版在每次编辑绘制时保留各字符簇边界对应的控制台光标位置。光标左右移动可直接定位到已绘制的字符簇，避免重绘 Emoji。定向 Rust 单测和 `tests/windows/unicode_console.py` 的 ConPTY 回归通过。回归同时覆盖窄宽往返、家庭 Emoji 两侧移动时不重发其 UTF-8 字节、字符簇删除和重插。ConPTY 结果不能替代最新构建在 Windows Terminal 与 VS Code 的人工缩放验收。

2026 年 12 月 29 日，仓库 `main` 已同步到 `8736f7e`，当前没有更新的远端提交。本机从当前源码构建 `2.0.0-rc.1` Release，3 个编辑器单测及 Unicode ConPTY 缩放回归通过。该回归覆盖窄窗、宽窗和家庭 Emoji 的方向键移动。Release 已装入 `%LOCALAPPDATA%\Programs\fl-bash\fsh.exe`，版本及新启动时的默认 `fsh ~$` 提示符已核对，旧文件备份留在安装目录。安装文件与候选的 SHA-256 均为 `D748ED3C5C12B1F8E70C1D4834D2E159768FEB21F66B336D5704C51FEA1F24E8`。

用户随后在隔离的 VS Code 1.151 集成终端中复测此哈希的候选。长 Unicode 命令缩窄至换行再放宽后无残影，左右经过两个 Emoji 时显示稳定，执行结果完整。该轮没有选择输入法候选词，也没有在 Windows Terminal 中复测此最新构建。VS Code 的缩放与 Emoji 光标项目通过，I09 的输入法和跨宿主总体验收仍需分别记录。

本机 Windows 回归覆盖 Rust 169 项、内置 jq 181 项、路径与进程专项 30 项、作业与进程树 35 项、预热 5 项以及进程替换清理。本地 Git Bash 5.3.20 的 490 项文件模式差分仍为原始 479 项一致，规范化后 483 项一致，无新增差异或超时。报告 `target/conformance-v13.json` 保留 3 项平台差异、3 项候选缺少工具和 1 项参照缺少 jq。进程被强制结束或临时文件被独占时，仍可能残留进程替换文件。

**本机资源测量**　Windows 11 10.0.26300、MSVC x64 release 构建。产物为 3,945,472 字节，较基线 `6f4b19c` 增加 90,624 字节（2.35%）。两轮交互首屏中位数分别为 24.14 和 24.06 ms，P95 分别为 24.90 和 38.63 ms。工作集中位数 4.70 MiB、私有提交量 0.60 MiB，60 秒空闲测量中 CPU 时间增量为 0 ms。最新一轮 1,000 次按键的 ConPTY 往返 P95 为 16.04 ms，未达到 5 ms 目标。仅用 Win32 API 回显的对照程序在同样的 ConPTY 下测得 16.05 ms。此次测量无法将 Shell 处理时间与终端链路开销分开。

普通启动的进程树峰值内存与基线均约 5.1 MiB。下表为非交互耗时中位数的变化，每轮每版本测 21 次。按第 9 节的判断口径，五项负载均未出现三轮中两轮回退超过 5%。

| 负载 | 第 1 轮 | 第 2 轮 | 第 3 轮 |
|---|---:|---:|---:|
| `-c` 启动 | −7.57% | −1.34% | +2.06% |
| `-lc` 启动 | −3.51% | +0.34% | +5.48% |
| 内置管道 | −6.66% | +1.76% | +1.72% |
| 外部进程 | −4.09% | −0.08% | +0.52% |
| 预热往返 | +3.07% | +2.68% | −8.15% |

原始样本保存在 `target/v13-before-after.json` 和 `target/v13-interactive.json`。交互延迟包括 ConPTY 内部传输与渲染，测量范围截至收到回显。

<a id="v14"></a>

## 5. v1.4 · Bash 语义、流式 I/O 与作业控制

### 5.1 支持矩阵

每项列出 v1.4 已实现和验证的行为，以及仍有差异的场景，供后续实现和验证。

| 项目 | 一致或已验证 | 平台差异或未支持 |
|---|---|---|
| C01 输入进程替换 | 进程内 `head`、`cat` 的独立 `<(…)` 参数可流式读取。`< <(…)` 可将实时管道交给 Shell 或原生程序。修复了管道中的 `test -p /dev/stdin`。 | 外部程序以路径参数打开 `<(…)` 时使用可寻址临时文件。原生程序需要实时数据时用标准输入重定向。Windows 通用命名管道路径尚未支持。 |
| C02 输出进程替换 | 覆盖多路 `tee >(…)`、原生程序的 `> >(…)`、嵌套管道、持久化 `exec`、最后写端关闭后 EOF、提前关闭读端以及 `wait "$!"` 返回消费者状态。 | 只有可识别的进程内 `tee` 参数走实时输出路径。通用路径参数保留文件回退。没有复刻 Bash 的全部后台调度和信号传播顺序。 |
| C03 Shell 选项 | `physical`、`keyword`、`verbose`、`onecmd`、`history`、`ignoreeof` 均有执行路径及回归。`-t` 在文件和 stdin 的第一条完整输入后结束，首行注释也计入。用 `-c` 时执行整个命令串。 | 与 GNU Bash 完整选项表有差异，见下方盘点。 |
| C04 行尾与字节 | Windows 默认延续既有行为。`shopt -s strict_line_endings` 保留管道及文件数据中的 CR。覆盖非法 UTF-8、NUL、末行无 LF、`read`、`mapfile`、`sed`、`awk`、`wc`。 | 控制台回车由输入层规范化。Windows 默认数据行尾与 Unix 有已分类差异。 |
| C05 权限状态 | `umask` 在子 Shell、管道、命令替换和显式嵌套 Shell 中继承，子任务可以独立修改。Unix 同时验证新建文件和目录的模式。 | Windows 上的 Shell 状态不会改写 NTFS ACL，也无法约束外部程序的文件创建规则。实际 ACL 由 W04 跟踪。 |
| C06 校验和 | `md5sum` 和 `sha256sum` 对照 LF、CRLF、二进制、含空格文件名，双向读取对方清单。 | Windows 默认使用 Git Bash 的二进制标记。显式 `-b`、`-t` 分别遵循对应清单格式。 |
| C07 作业表 | 区分原生进程、Shell 线程、管道及进程替换。验证 `jobs -l/-s/-n`、`%+/%-`、`wait -n -p`、`disown`，以及完成消息只显示一次、之后还能通过 PID 取状态。 | 原生后台程序直接写终端时可能打断编辑行的显示。异步输出协调与重绘由 E07 跟踪。`disown -h` 会给出诊断。Windows 上 `disown` 无法解除宿主 Job Object 的退出清理。 |
| C08 前后台切换 | `fg` 可等待后台作业，并将终端输入交给等待中的 Shell `read`。可协作作业支持 `kill -STOP/-CONT`、`bg`，Windows 下可用 Ctrl+Z 暂停经 `fg` 接管的进程内 `sleep`。 | Windows 原生后台子进程启动时若会继承终端 stdin，则得到空输入。之后 `fg` 可以等待它，无法替换其 stdin。任意原生程序和其他阻塞 I/O 没有 Ctrl+Z 暂停能力。Windows 对不支持的原生暂停信号会报错，保留目标进程。 |
| C09 协进程 | 支持匿名和命名 `coproc`、描述符数组和 PID。覆盖双向传输 256 KiB、EOF、退出码、嵌套协进程和等待后复用描述符。显式等待后关闭原描述符，并清理仍对应这个 PID 的变量。 | 完成时的即时清理和各类子进程继承规则与 Bash 有差异。可移植脚本应保存 PID、显式关闭写端、读完输出后调用 `wait`。 |
| C10 可编程补全 | `complete`、`compgen`、`compopt` 支持常用候选来源、引号、前后缀和过滤。`compgen -V` 将候选写入数组。Windows 按 Tab 时将 `COMP_LINE`、UTF-8 字节位置 `COMP_POINT`、`COMP_WORDS`、`COMP_CWORD` 交给 `-F`，读取 `COMPREPLY`。 | `-W` 按字面词表解析，不延迟执行替换。`complete -F` 回调的 Shell 变量和选项改动留在副本内，标准输入输出接到空设备，回调仍可显式写文件或启动程序。`compgen -F`、`-C`、完整 Readline 分词和 Linux Tab 集成未支持。 |
| C11 键位兼容 | Windows 支持 `INPUTRC` 或 `~/.inputrc`、`bind -f/-m/-r/-l/-p/-P/-q`、Emacs 编辑和 Vi 插入/命令模式。`read -e/-E` 可编辑 `-i` 初始文本，管道输入继续用普通 `read`。 | 键位支持见下文。系统行输入可用 `--nolineediting`。Unix 目前使用系统输入。`read -e/-E` 的超时、静默、指定字节数与自定义分隔符组合使用普通读取。 |
| C12 语言差分 | 单独验证关联数组、nameref、函数和子 Shell 的 ERR trap、`set -euo pipefail`、别名解析时机，以及 `select` 的菜单、`PS3`、`REPLY`、无效选择和 EOF。`select` 与 `coproc` 通过 `-n` 和 `--inspect`，只读检查会拒绝执行。 | Bash 5.3 的当前 Shell 命令替换 `${ command; }` 与 `${\| …; }` 尚未支持。执行和三个静态入口均报语法错误。多列 `select` 菜单及更广的语法覆盖留待后续。 |

**流式验收方法**　生产者输出首行后等待文件标记。消费者在收到首行时创建标记，生产者随后输出剩余数据。两个进程出现死锁时由独立超时判失败。详见[实时管道和可寻址回退测试](../../tests/compat-edge/procsub_streaming.py)。

### 5.2 选项与键位边界

- `set` 仍接受以下兼容选项名，但不提供对应的 Bash 开关行为。包括 `hashall/-h`、`notify/-b`、`interactive-comments`、`histexpand/-H`、`nolog`、`privileged/-p`。不要把其中的安全、历史展开和即时通知行为视为已启用。
- `SHOPT_MISC` 中有实际调用路径的选项包括 `extglob`、`extquote`、`progcomp`、`promptvars`、`sourcepath`、`patsub_replacement`、`assoc_expand_once`、`localvar_inherit`、`extdebug`、`checkhash`、`globskipdots`、`login_shell`、`strict_line_endings`。带调用路径表示至少有局部实现。完整选项差分仍以实测为准。
- 其余 `SHOPT_MISC` 项可查询或保存设置，尚未接入运行逻辑。包括 `checkwinsize`、`histappend`、`globasciiranges`、`cmdhist`、`complete_fullquote`、`force_fignore`、`hostcomplete`、`interactive_comments`、`shift_verbose`、`gnu_errfmt`、`dirspell`、`cdspell`、`autocd`、`cdable_vars`、`checkjobs`、`direxpand`、`execfail`、`huponexit`、`lithist`、`mailwarn`、`no_empty_cmd_completion`、`noexpand_translation`、`progcomp_alias`、`restricted_shell`。
- `bind -l` 可查看支持的编辑函数。`INPUTRC` 支持 `set editing-mode emacs|vi`、`set keymap …` 和受支持的按键到函数映射。无效行会提示并继续加载。Readline 宏、`bind -x`、条件块内部的指令和任意多键序列尚未支持。Vi 常用键包含 `h/l`、`0/$`、`w/b`、`x/X`、`D`、`u`、`j/k`、`i/a/I/A`。
- [Windows 伪终端回归](../../tests/windows/interactive_v14.py)验证中文字段与字节位置、默认与自定义补全、禁用补全、无效配置恢复、Vi 删除表情后继续插入、初始文本和管道回退。真实输入法结果见 I09。

### 5.3 验收与复跑

- Windows 和 Linux 分别运行严格 Bash 差分。结果分类为一致、平台差异、未支持和参照缺失。新的命令语义检查见 [semantics_v14.py](../../tests/conformance/semantics_v14.py)，原有差分仍覆盖 490 个场景。
- 支持范围以自动化测试为准。对原生后台 stdin、文件回退、NTFS ACL 和 Readline 的限制按上表处理。用户的现有 `fsh.exe` 安装、PATH 和默认 Bash 保持独立。

**本机验收**　功能提交为 `0ee4cdf`。Windows 11 上通过 170 项 Rust 测试、181 项 jq 测试、35 项作业及进程树测试、同会话 100 次中断、Unicode 缩放和 v1.4 伪终端回归。自动化注入的中文文本覆盖编辑和渲染。真实微软拼音候选提交仍由 I09 验收。

**本机测量**　MSVC x64 产物 4,033,536 字节，较 v1.3 基线增加 88,064 字节（2.23%），没有新增依赖。对普通启动、登录命令、内置管道、外部命令和预热协议的三轮对照中，没有负载在两轮或以上超过 5% 的回退阈值。交互首屏中位数为 24.12 ms，60 秒空闲 CPU 时间增量为 0 ms，工作集中位数为 4.75 MiB。ConPTY 的按键响应 P95 为 15.55 ms，高于 5 ms 目标，同机的 Win32 回显对照为 15.58 ms。原始报告分别为 `target/v14-final-before-after.json` 和 `target/v14-final-interactive.json`。

<a id="v15"></a>

## 6. v1.5 · Windows 原生工作流与常用工具

### 6.1 命令查找、路径和诊断

- [x] **W01 命令查找与启动。** 裸名称按 PATH 和 `PATHEXT` 查找，每个目录显示首个命中。带 `.exe`、`.com`、`.cmd`、`.bat` 或 `.ps1` 的完整文件名可直接使用。`PATHEXT` 变化会使查找缓存失效。Windows 上裸 `fsh` 始终运行当前程序，裸 `sh` 和 `bash` 默认转发到当前程序。`FLASH_SH_SELF_SH=0` 让裸 `sh` 和 `bash` 改走 PATH。`bash.exe` 和带路径的名称按文件查找。`command -v`、`type -a`、`env`、`xargs` 和 `find -exec` 有共用回归。`.ps1` 使用 PATH 中的 `pwsh.exe -NoProfile -File`，缺失时报依赖错误并返回 126。shebang 支持常见的 `#!/bin/bash`、`#!/usr/bin/env fsh` 和 `env -S`，暂不支持脚本解释器链。批处理参数遵循 CMD 的标记和引号语义，原生程序按 Windows 参数规则收到独立参数。
- [x] **W02 路径与编码。** 同盘 `C:relative` 相对当前 Shell 目录，跨盘相对路径使用 Windows 的盘符工作目录。`winpath` 和 `unixpath` 分别默认启用 `cygpath -w` 和 `cygpath -u`，`-p` 可转换路径列表。原生参数只自动转换明确的盘符、临时目录和路径列表形式。形似 `/c/路径` 的正则可以通过 `MSYS_NO_PATHCONV=1` 或 `MSYS2_ARG_CONV_EXCL` 原样传递。覆盖长路径、联接、尾随点和空格、中文及非 BMP 字符。CP936 用新建的隔离控制台测，UNC 的普通形式和 `\\?\UNC` 形式都有转换用例。
- [x] **W03 内置 `stat`。** `stat -c` 支持 `%n`、`%s`、`%F`、`%Y`、`%h`、`%a`、`%%` 和 `-L`。多个操作数依次处理，遇到坏路径继续处理其余操作数，最终返回 1。覆盖空文件、目录、硬链接、修改时间和缺失路径。
- [x] **W04 文件权限与安装。** Unix 上 `stat %a`、八进制 `chmod` 和 `install -m` 操作真实模式。Windows 上 `stat %a` 对普通文件返回 `666` 或 `444`，目录和符号链接返回 `777`。这些数值仅表示属性映射。Windows `chmod a-w`、`chmod a+w`、`444` 和 `666` 只改变普通文件的只读属性。其他模式、目录和重解析点会报错。Windows `umask` 仍在 Shell 及其子 Shell 中继承，实际权限由 NTFS ACL 决定。
- [x] **W05 环境诊断。** `fsh --doctor` 输出程序位置、版本、架构、终端状态、PATH 命中和标准位置的 WSL 启动器或别名文件。它不会运行命中的命令、修改 PATH 或输出完整环境。`fsh --doctor --json` 提供版本化 JSON。退出码 0 表示诊断完成，1 表示 PATH 有多份 `fsh` 或首个命中属于另一份安装，2 表示参数或诊断错误。缺少 Git 或 PowerShell 7 不影响退出码。发现 WSL 启动器文件不表示有 WSL 发行版正在运行。

**Windows 安装覆盖。** `install -d DIR...` 创建目录，`install SOURCE DEST` 先将普通文件复制到目标目录的临时文件，再提交替换。新文件继承目标父目录的权限，覆盖时要求保留目标 DACL，并拒绝显式 Unix 模式。只读目标、重解析点和指向同一文件的源与目标会报错。成功覆盖只替换指定目录项，指向旧文件的其他硬链接保留旧内容。验收验证了既有自定义 DACL，以及源文件读失败和目标文件被锁定时原件保持不变。

### 6.2 常用工具取舍

| 项目 | v1.5 交付与后续 |
| --- | --- |
| W06 `rev` | 已交付。按 UTF-8 字符簇反转每行，保留 BOM、行尾类型和未换行的末行。 |
| W06 `dos2unix`、`unix2dos` | 已交付流式转换。默认读标准输入，文件可用 `--stdout FILE`。保留 UTF-8 BOM 和未换行末行，拒绝无效 UTF-8 及含 NUL 的输入。已输出的有效行不会回滚。原地转换延期，待补齐链接、扩展属性及传统编码的保留验证。 |
| W06 `column`、`strings` | 延期。`column` 需要补齐 Unicode 显示宽度、制表对齐和窄列布局。`strings` 需要先明确 UTF-16 与二进制扫描边界。 |
| W07 `tree`、`file` | 延期。`tree` 需要验证联接循环、深度和访问错误。`file` 需要确定有限的签名覆盖和保守的未知格式输出。 |
| W08 `hostname` | 已交付。通过系统 API 读取本机名，不提供修改主机名的选项。 |
| W08 `uptime`、`df`、`free`、`ps` | 延期。`uptime` 待明确休眠与恢复语义，`df` 待验证远程卷超时，`free` 待定义物理内存与提交量，`ps` 待定义权限、可见进程和会话范围。 |
| W09 `winpath`、`unixpath` | 已交付，复用 `cygpath`。 |
| W09 `clip`、`open`、`explorer` | 没有新增同名工具。现有系统程序按 PATH 查找，且不加入只读白名单。内置剪贴板及应用启动功能延后，待有隔离桌面验收。 |

### 6.3 发布回归

- [x] **W10 纯 Windows 验收。** [native_v15.py](../../tests/windows/native_v15.py) 由父进程以绝对路径启动隔离目录里的候选 `fsh.exe`。候选在空 PATH 下完成建目录、文本生成与搜索、排序、JSON 过滤、元数据读取和清理。进程内优化开关各跑一轮，并记录 13 项工具来源。CMD 和 PowerShell 的隔离环境验证 `fsh` 和 `bash` 可分别查找。CI 上传 `native-v15.json`。
- **验证环境。** 本机通过 171 项 Rust 测试、181 项 jq 测试、35 项 Windows 作业测试和双模式原生工作流。Windows CI 的两种模式均通过真实符号链接用例。真实 UNC 读写没有可写共享，提供现成共享时可传 `--unc-root`。I09 的真实微软拼音候选提交仍按第 4 节跟踪。

**差分。** [v1.5 功能提交的 CI](https://github.com/matrixheaven/fl-bash/actions/runs/52291272120) 中，Linux 与 GNU Bash 5.3 匹配 490/490，Windows 与 Git Bash 匹配 486/490。Windows 的四项已知差异为 `read` 的 CRLF 行为和三项 Unix 文件权限差异。权限差异只有在平台、两个退出码和两个输出流均符合记录时才归类为已知。

**性能。** MSVC x64 产物为 4,057,600 字节，比 v1.4 增加 24,064 字节（0.60%），没有新增 crate。ACL API 在覆盖安装时按需从系统目录加载，避免每次启动加载。相同文件名的三轮对照中，没有负载在两轮或以上超过 5% 回退阈值。普通命令中位数变化为 −5.21% 至 +0.39%。预热协议有一轮高于阈值，另两轮在阈值内。ConPTY 首屏中位数 29.13 ms，60 秒空闲工作集 4.82 MiB，CPU 时间增量为 0 ms。按键 P95 为 9.18 ms，高于 5 ms 目标，同轮 Win32 回显对照为 9.04 ms。原始报告为 `target/v15-final-before-after.json` 和 `target/v15-final-interactive.json`。

<a id="v16"></a>

## 7. v1.6 · 可选的现代终端体验

增强功能默认关闭，使用 `FSH_MODERN` 单独开启。开关、宿主限制和终端配置见[使用指南](../MODERN_TERMINAL.md)。

| 任务 | 实现与验证 |
|---|---|
| E01 实时高亮 | 复用解析器的词法规则及 UTF-8 字节范围。容忍未闭合输入。后台检查命令名。ConPTY 测试覆盖浅色、深色和无色，并验证未提交的命令替换不会执行。 |
| E02 历史建议 | 仅在行尾显示符合前缀与历史过滤的后缀，需用右键接受。测试覆盖中文、组合音标、Emoji 和窄窗缩放。真实输入法候选提交仍在 I09。 |
| E03 补全菜单与纠错 | 复用可编程候选，支持循环、分页、Esc 保留原文和显式确认。目录查询在后台运行。键入、移光标或切换会话时，旧结果失效。系统阻塞中的目录调用可能无法立即取消。 |
| E04 Git 状态 | 首屏之后查询，每次最多一个，按工作目录和 PATH 缓存。覆盖脏工作区、分离 HEAD、超时、输出上限、旧目录结果与连发命令。空闲时不轮询。 |
| E05 粘贴保护 | 对支持协议的宿主启用 VT 粘贴边界。测试覆盖分段边界、CRLF、尾随换行、控制字符、取消、显式提交和前台交接。 |
| E06 主题与终端集成 | 浅色、深色、无色配色遵守 `NO_COLOR`。验证两种 OSC 协议及路径转义，关闭后无新增终端标记。提供独立的 Windows Terminal 和 VS Code 配置。 |
| E07 异步输出与重绘 | 协调通过 Shell I/O 写入原控制台的 UTF-8 输出。验证连续输出、窄窗、组合字符和缩放后在原位置插入。原生进程输出继续直连宿主。 |

[Windows 回归](../../tests/windows/interactive_v16.py)以相同事件驱动默认和全开启两种配置，核对解释器收到的参数、状态与输出文件。终端矩阵的手工验收继续由 R02 跟踪。

**同机性能。** 使用 MSVC x64，ConPTY 启动 21 次、逐键注入 1,000 次，稳定后采样 60 秒。全开启组用于测量空闲交互开销，测试 PATH 仅含 Windows 系统目录。Git 查询与后台输出的行为由单独的回归用例验证。

| 指标 | v1.5 | v1.6 默认 | v1.6 全开启 |
|---|---:|---:|---:|
| 首屏中位数 | 25.92 ms | 26.29 ms | 23.59 ms |
| 按键 P95 | 8.42 ms | 8.43 ms | 8.46 ms |
| 空闲工作集中位数 | 4.84 MiB | 4.86 MiB | 5.09 MiB |
| 60 秒空闲 CPU 增量 | 0 ms | 0 ms | 0 ms |

同轮 Win32 回显对照 P95 为 8.38 ms。按键延迟仍高于路线图里的 5 ms 目标。非交互三轮对照中，没有同一负载在两轮超过 5% 回退。原始报告为 `target/v16-baseline.json` 和 `target/v16-interactive-*.json`。

<a id="v20"></a>

## 8. v2.0 · 发布候选与长期使用

- [x] **R01 建立发布测试矩阵。** [CI](../../.github/workflows/ci.yml) 的 Windows MSVC 和 Linux 作业对实际候选文件跑回归，分别覆盖原生 Windows、ConPTY、Git Bash 差分及固定 GNU Bash 5.3 差分。候选与报告分别归档，清单记录提交、目标、版本和哈希。
- [ ] **R02 验证真实程序。** 在 Windows Terminal、传统控制台、VS Code 终端中分别执行下表。记录 OS、宿主、程序版本、终端模式和失败步骤。缺少某个外部程序时标记未测，不能计作通过。
- [x] **R03 长时与压力测试。** 在同一会话连续执行至少 10,000 次混合命令，另做 8 小时空闲与周期负载测试。每 100 次采样私有内存、工作集、句柄数、线程数、子进程和临时文件数。让历史达到容量上限后继续运行，检查是否持续增长。并行启动多个预热进程，验证每个只接收一帧。
- [x] **R04 安装与回退。** 默认安装到 `%LOCALAPPDATA%\Programs\fl-bash\fsh.exe`。[安装器](../../install.ps1)只管理自己添加的 PATH 项和终端配置。[隔离测试](../../tests/windows/install_v20.py)覆盖重复安装、文件占用、两处升级中断、实际 v1.6.0 回退和卸载后保留用户配置。兼容入口位于 `compat\bash.exe`，先检查已有 Bash 冲突。
- [ ] **R05 发布审查。** 核对版本号、校验和、动态库依赖、许可证、变更日志、中英文 README、配置迁移指南、已知差异和 [SECURITY.md](../../SECURITY.md)。复核 `--check`、`--inspect`、`--standby` 的行为与文档。候选产物通过验收后直接发布同一份文件，避免重编译导致哈希变化。

### 2.0.0-rc.1 验收记录

- [候选安装与迁移指南](https://github.com/matrixheaven/fsh/blob/a2b3e89e7ebddd89cac1a2270b2068196a9b964b/docs/RELEASE_CANDIDATE.md)记录校验、升级和推广步骤。CI 将 MSVC x64 和 Linux x64 最终候选文件直接用于回归，并记录构建身份、二进制依赖和每个文件的校验和。Windows GNU 精简构建不在本次候选范围内。
- 提交 `5e45d82` 的 [CI](https://github.com/matrixheaven/fl-bash/actions/runs/52315364623) 两个平台均通过。Linux 的 GNU Bash 5.3 差分为 490/490，Windows 的 Git Bash 差分为 486/490，余下 3 项已知差异和 1 项 Windows 平台差异。Windows CI 候选的 SHA-256 为 `08ee99576ad1a74d87d2be6fea1978fd94271c83270c11fa246a25fbc7eefc43`，通过夹具回退及 10,000 条混合命令。下方本机验收针对单独构建的文件。
- Windows 差分运行器曾在终止 Git Bash 启动进程后留下引用用例的子进程。现于启动前将每个用例分配给独立的 Windows Job Object。超时、启动进程正常退出及运行器终止时均清理所属进程树。回归在 Git Bash 中启动真实子进程并核对其退出。
- 修复前本机运行的 Git Bash 差分留下 9 个持续占用 CPU 的孤儿 Bash 进程。已结束这批遗留测试进程，定向回归覆盖超时和父 Shell 正常退出后的后代回收。提交 `ac0689f` 的 Windows 与 Linux CI 已通过。
- 在 Windows 11 的初版压力测试中，每次输入进程替换都会滞留一个已结束线程的句柄。10,000 条混合命令后，句柄数达到 1,070。候选在交互提示符处回收已结束的进程替换，并释放未报告的已完成原生作业句柄。最近的作业状态仍可查询。
- 本机静态链接 MSVC x64 候选为 4,328,448 字节。SHA-256 为 `f16e185f92235800a2218e96a4852d1f2ffd69c7376178b710b807de24858542`。第 2,000 至 10,000 条命令各采样点均为 70 个句柄，工作集最高 6.88 MiB，没有遗留子进程或测试临时文件。
- 同一候选的长时测试于 2026 年 12 月 28 日 21:57:29 启动，12 月 29 日 06:00:13 完成。报告通过 10,000 条混合命令、28,800 秒周期测试、历史满容量检查、历史文件上限和资源增长核验。周期负载另执行 960 条命令，最终共处理 10,960 条。压力后采样均为 70 个句柄、1 个 Shell 线程、无子进程或临时文件。历史保留 2,000 条，私有提交量增长 24 KiB，空闲 CPU 的 60 秒采样增量为 0 ms。八小时报告保存在本地 `target/v2.0.0-rc.1/soak.json`，未随源码发布。
- [长时测试工具](../../tests/windows/soak_v20.py)分别记录命令压力和八小时周期负载。安装器在隔离路径上使用实际的 v1.6.0 本机对照文件演练，未更改已安装的 `fsh.exe`、真实 PATH 或默认 Bash。
- 从本机候选 ZIP 解压后复核了版本、14 个文件的校验值和依赖清单。解压文件独立完成 10,000 条混合命令，退出后的历史保留 2,000 条。静态检查和 AST 检查未触发启动文件，12 个并行预热进程各处理一个请求帧。
- Windows 11 上，传统控制台、Windows Terminal 1.25 和隔离的 VS Code 1.151 通过读入、全屏切换、嵌套 Shell 和 Ctrl+C 交接。ConPTY 通过 Python 3.12、Node.js 22、Git 与 less、Vim 9.2、PowerShell 7.7 和 CMD 场景。精简 PATH 下的常用工具回归通过。真实程序和宿主的交叉组合仍须单独记录。
- 本机 ConPTY 首屏中位数两轮分别为 27.80 和 37.95 ms，第二轮的 v1.6.0 对照为 38.44 ms。候选空闲工作集中位数分别为 5.47 和 5.50 MiB，两轮 60 秒内 CPU 增量均为 0 ms。候选按键 P95 分别为 8.47 和 15.68 ms，对应的 Win32 回显对照为 8.42 和 15.62 ms。首屏 30 ms 和按键 5 ms 目标仍需复核。非交互三轮对照没有触发相对 v1.6.0 的回退阈值。原始记录位于 `target/v2.0.0-rc.1/`。
- Windows Terminal 已人工复测过微软拼音候选提交与窄窗编辑。当前 Release 已在隔离的 VS Code 1.151 集成终端通过缩放和 Emoji 光标复测，但没有在 VS Code 复测输入法候选。传统控制台、当前 Release 的 Windows Terminal 手测、实际宿主交叉测试及性能复核仍是推广门槛。ConPTY 注入的 Unicode 字符不会计为输入法验收。
- 2026 年 12 月 29 日，用户在 PowerShell 7.7.1 中运行 PATH 上已安装的 `fsh`，实际文件 `%LOCALAPPDATA%\Programs\fl-bash\fsh.exe` 报告版本 1.2.3。用户观察到提示符不显示，按 Ctrl+C 会退出到 PowerShell。该文件早于 2.0.0-rc.1，不能据此判定本候选的交互行为；R02 交叉验收仍须明确使用候选 `fsh.exe`。Python 在旧版中的普通 REPL 输入成功，不覆盖中断交接。
- 2026 年 12 月 29 日，用户在 `RC-ACCEPT>` 候选提示符运行 Python 睡眠子进程并按 Ctrl+C。Python 打出 `Traceback (most recent call last):` 后回到 `RC-ACCEPT>`，记录为 Windows Terminal 中 Python 中断后返回候选 Shell 通过。该结果只覆盖这一组程序与宿主，R02 仍需完成其他组合。
- 2026 年 12 月 29 日，默认提示符复核发现 PATH 上的旧安装 `%LOCALAPPDATA%\Programs\fl-bash\fsh.exe` 是 1.2.3，ConPTY 中没有显示默认提示符。更新后的安装版和新开的 shell 已确认显示 `fsh ~$`。更新前已启动的旧候选进程仍继续运行旧映像。

| 手测场景 | 操作 | 通过标准 |
|---|---|---|
| Python、Node.js | 进入 REPL，输入多行，打断并退出 | 输入只被前台程序读取，退出后恢复 fsh 的键位和回显 |
| Git、分页器 | 在测试仓库查看长日志，搜索并按 q | 正常返回提示符，目录和终端滚动状态正确 |
| Vim 等全屏程序 | 打开临时文件，输入中文、改窗口大小、保存退出 | 文件字节正确，光标与主屏恢复 |
| PowerShell 7、CMD | 嵌套启动、打印含空格参数、返回非零状态 | 参数和退出码可核对，返回后仍能中断下一条命令 |
| 不依赖外部工具 | 精简 PATH 后执行 W10，再重开终端 | 脚本无需 MSYS、WSL 或 Git，系统默认 `bash` 未被替换 |

**发布阻断条件**　确认存在数据丢失、持续泄漏、无法恢复的终端模式、不能中断的前台任务、错误终止其他任务、未解释的差分回归或稳定超出性能预算时，停止发布该候选版本。记录最小复现，修复或撤回对应变更，再跑相关矩阵。

<a id="performance"></a>

## 9. 性能预算与测量方法

下表是建议目标。第 1 节中的非交互抽样不能代表未来的交互性能。B04 建立基线后再确定哪些指标适合作为自动发布门槛。

| 指标 | 目标 | 测量口径 |
|---|---:|---|
| Windows x64 单文件 | ≤ 6 MiB | 记录未压缩发行 exe 的字节数，按工具链分别比较 |
| 非交互耗时回退 | ≤ 5% | 同机比较修改前后 `-c`、`-lc`、预热和主要脚本负载的中位数，逐项报告 |
| 默认交互首屏 | ≤ 30 ms | 已创建终端，空白 HOME，从启动进程到首次收到可输入的完整提示符，报告中位数与 P95 |
| 交互空闲内存 | ≤ 12 MiB | 默认会话无子进程，首屏稳定 10 秒后采样 60 秒，取工作集中位数并附私有提交量 |
| 单次按键响应 | P95 ≤ 5 ms | 通过 ConPTY 注入至少 1,000 个按键，逐个等待相应回显，排除显示器刷新时间 |
| 空闲 CPU | 接近 0 | 空闲 60 秒记录 CPU 时间增量、唤醒和轮询，排查周期性后台任务 |
| 额外运行时、已知功能回归 | 均为 0 | 检查导入表、干净环境和基线差分，单列可选外部工具 |

**比较步骤**

1. 在同一台机器上用相同目标、编译器、优化参数和依赖锁文件构建基线与候选，保存两个独立文件。记录电源模式、终端类型、缓存状态和后台负载。
2. 对每个版本先核对输出、退出码和文件结果，再计时。启动测试预热 3 次、正式至少 21 次，较重负载至少 7 次。交替运行两版，重复三轮，区分首次启动和缓存已热的启动。
3. 对每个工作负载计算 `(候选中位数 / 基线中位数 - 1) × 100%`。若三轮中至少两轮超标，复跑并定位。若同一版本自测的波动也超过阈值，先排除测量噪声。
4. 分别测量关闭增强、默认配置和全部增强。冷启动时的配置读取、按键时的解析、按 Tab 时的文件枚举要能独立计时。新增依赖或可选 Cargo feature 要记录对体积、首屏和非交互调用的影响。

[基线工具](../../bench/verify_baseline.py)覆盖三轮非交互测量。[Windows 交互测量](../../bench/interactive_windows.py)覆盖首屏、至少 1,000 次按键，以及 60 秒的工作集、私有提交量和空闲 CPU 时间。长时资源采样留到 R03。

<a id="verify"></a>

## 10. 验证命令

以下命令从仓库根目录运行。Windows 使用 PowerShell 7。输出报告放在 `target/`，分享前删除用户名、绝对路径和环境中的敏感值。

### 10.1 Windows 构建与快速回归

先准备 Rust stable、MSVC C++ Build Tools 和 Python 3.10+。构建后直接使用候选程序，不覆盖已安装的 `fsh.exe`。

```powershell
$env:PYTHONUTF8 = '1'
git rev-parse HEAD
rustc -Vv
cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw '构建失败' }
$exe = (Resolve-Path .\target\release\flash-sh.exe).Path
& $exe --version
Get-FileHash -LiteralPath $exe -Algorithm SHA256
cargo test --release --locked
if ($LASTEXITCODE -ne 0) { throw 'Rust 测试失败' }
python tests/jq/run.py $exe --expected-only
if ($LASTEXITCODE -ne 0) { throw 'jq 测试失败' }
python tests/windows/job_control.py $exe
if ($LASTEXITCODE -ne 0) { throw '进程树测试失败' }
python tests/compat-edge/standby.py $exe
if ($LASTEXITCODE -ne 0) { throw '预热协议测试失败' }
python tests/interactive/startup.py $exe
if ($LASTEXITCODE -ne 0) { throw '启动配置测试失败' }
python tests/windows/terminal_smoke.py $exe --expect-interactive
if ($LASTEXITCODE -ne 0) { throw '终端冒烟测试失败' }
python tests/windows/interactive_session.py $exe
if ($LASTEXITCODE -ne 0) { throw '长会话回归失败' }
python tests/windows/interactive_v14.py $exe
if ($LASTEXITCODE -ne 0) { throw 'v1.4 交互回归失败' }
python tests/windows/interactive_v16.py $exe
if ($LASTEXITCODE -ne 0) { throw 'v1.6 交互回归失败' }
python tests/windows/unicode_console.py $exe
if ($LASTEXITCODE -ne 0) { throw '交互会话测试失败' }
python tests/windows/classic_console.py $exe
if ($LASTEXITCODE -ne 0) { throw 'Win32 控制台测试失败' }
python tests/windows/terminal_lifetime.py $exe
if ($LASTEXITCODE -ne 0) { throw '终端断开与启动器退出测试失败' }
python tests/compat-edge/procsub_cleanup.py $exe
if ($LASTEXITCODE -ne 0) { throw '进程替换清理测试失败' }
python tests/windows/native_v15.py $exe --json target/native-v15.json
if ($LASTEXITCODE -ne 0) { throw 'v1.5 原生工作流回归失败' }
```

[Windows 旧专项测试](../../tests/windows/wintest.py)目前会按映像名结束 `ping.exe`，可能影响其他任务。只在隔离的 CI 或测试虚拟机运行 `python tests/windows/wintest.py $exe --json target/wintest.json`。后续改用本次创建的进程句柄，参考 `job_control.py`。

桌面可加跑 `python tests/windows/classic_console.py $exe --windows-terminal` 或 `python tests/windows/classic_console.py $exe --vscode 'C:path	oCode.exe'`。命令会打开一个单独的测试窗口。VS Code 测试使用临时配置和本地测试扩展，不读取日常配置。

### 10.2 纯 Windows 冒烟测试

沿用上面的 `$exe`，将 `$ref` 设为 Git Bash 的绝对路径。以下命令记录候选与参照的身份和 SHA-256，并在只含 Windows 系统目录的 PATH 下运行内置管道及嵌套 Shell。进程内优化开启和关闭时均应得到 `6` 和 `nested-ok`。PATH 的变动仅作用于测试子进程。

```powershell
$ref = 'C:\Program Files\Git\bin\bash.exe'
if (!(Test-Path -LiteralPath $ref)) { throw '请设置 Git Bash 的绝对路径' }
$target = 'x86_64-pc-windows-msvc' # 若实际使用其他目标构建，填写实际目标
python bench/verify_baseline.py $exe --ref $ref --target $target --environment-only --json target/environment-windows.json
if ($LASTEXITCODE -ne 0) { throw '环境验证失败' }
```

如需同时核对本机已安装的版本，可在命令末尾加上 `--installed "$env:LOCALAPPDATA\Programs\fl-bash\fsh.exe"`。完整安装隔离仍由 W10 验收。

### 10.3 Windows 差分与性能

沿用 `$exe` 和 `$ref`。`conformance --strict` 遇到意外行为差异或超时会返回 1。已识别的平台差异、缺少工具和已知兼容缺口仍会写入报告。对照依据是退出码和 stdout，stderr 单独保留以便诊断，也用于核对已知差异。`compat-edge` 若发现行为差异会返回 1。

```powershell
python tests/conformance/verify_runner.py $exe $ref
if ($LASTEXITCODE -ne 0) { throw '差分运行器自检失败' }
python tests/conformance/run.py $exe --ref $ref --strict --json target/conformance-win.json
$conformanceExit = $LASTEXITCODE
if (!(Test-Path -LiteralPath target/conformance-win.json)) { throw '差分报告未生成' }
$report = Get-Content -Raw target/conformance-win.json | ConvertFrom-Json
$report | Select-Object raw_passed,passed,total,counts
$report.results | Where-Object { -not $_.ok } | Select-Object name,category,reason
if ($conformanceExit -ne 0) { throw '差分验证失败，参见上方分类和 JSON 报告' }
python tests/compat-edge/run.py $exe --ref $ref --suite all --only io/read-raw-crlf --json target/crlf.json
```

全量比较使用同一参照版本、套件和参数。修改前运行第一行，修改后重新构建并运行后两行。历史归档的版本和用例范围见[兼容性说明](../compat/README.md)。不要直接用旧归档替代本次基线。

```powershell
python tests/compat-edge/run.py $exe --ref $ref --suite all --json target/edge-before.json
python tests/compat-edge/run.py $exe --ref $ref --suite all --json target/edge-after.json
python tests/compat-edge/diff_baseline.py target/edge-before.json target/edge-after.json
```

涉及管道与命令分发时，两版都追加 `--no-inproc`，另存报告。其他专项套件如 `stream-io`、`incremental` 和 `applet-data` 要单独运行，详见[边界测试说明](../../tests/compat-edge/README.md)。

以下命令复跑 B04。第一行用同一候选做对照，检查测量波动。第二行需要事先将同一构建目标、编译器和优化参数编出的修改前二进制保存到 `target/flash-sh-prep-before.exe`。两条命令都会自动测三轮。后续运行可更换报告文件名以保留历次测量。

```powershell
python bench/verify_baseline.py $exe --ref $ref --target $target --warmup 3 --runs 21 --json target/prep-same-binary.json
if ($LASTEXITCODE -ne 0) { throw '同产物性能对照失败' }
python bench/verify_baseline.py $exe --ref $ref --target $target --against target/flash-sh-prep-before.exe --warmup 3 --runs 21 --json target/prep-before-after.json
if ($LASTEXITCODE -ne 0) { throw '修改前后性能对照失败' }
python bench/interactive_windows.py $exe --control-keys 1000 --json target/v13-interactive.json
if ($LASTEXITCODE -ne 0) { throw '交互性能测量失败' }
```

### 10.4 Linux 参照

在独立 Linux CI 中运行，无需在 Windows 安装 WSL。[CI 工作流](../../.github/workflows/ci.yml)校验 GNU Bash 5.3 源码归档后构建参照，并设置 `REFERENCE_BASH`。本地 Linux 可按工作流的同样步骤设置该变量。复测时也应核对参照 PATH 中的工具版本，尤其是 gawk 和 coreutils。

```bash
ref="${REFERENCE_BASH:?请先按 CI 工作流构建 GNU Bash 5.3}"
set -e
"$ref" --version
cargo build --release --locked
cargo test --release --locked
python3 bench/verify_baseline.py target/release/flash-sh --ref "$ref" --target "$(rustc -vV | sed -n 's/^host: //p')" --environment-only --json target/environment-linux.json
python3 tests/conformance/verify_runner.py target/release/flash-sh "$ref"
python3 tests/compat-edge/procsub_cleanup.py target/release/flash-sh
python3 tests/conformance/run.py target/release/flash-sh --ref "$ref" --strict --json target/conformance-linux.json
python3 tests/compat-edge/run.py target/release/flash-sh --ref "$ref" --suite stream-io --json target/stream-linux.json
```

<a id="handoff"></a>

## 11. 任务交接与路线图维护

每个编号可以拆成多个小提交。一次只改变一类行为，先提交能复现的测试，再实现、复测和更新文档。功能提交合并后，在后续记录中引用其提交号。改动影响默认行为时，写清旧行为、迁移方式和回退方法。

| 情况 | 如何更新本页 |
|---|---|
| 开始一项 | 记下编号、前置任务、最小复现和预期结果 |
| 部分完成 | 保持复选框未选中，写明已通过的场景和剩余步骤 |
| 遇到平台限制 | 附参照输出和 Windows 实测，记录退化行为、用户可见提示及下一次评估条件 |
| 完成一项 | 勾选对应编号，补提交、测试和性能证据，更新页首「下一项」 |
| 发布一个阶段 | 更新 [CHANGELOG](../../CHANGELOG.md)、README、支持矩阵和基线。把延期项迁移到新编号并保留引用 |

### 可复制的验收记录

```markdown
#### 任务编号与标题

- 日期、分支、基线提交、实现提交
- 前置任务与本次覆盖范围
- 复现命令、修改前输出、目标行为
- Windows 版本、终端、Rust 目标、参照程序版本
- 新增测试、回归结果、差分报告位置
- 修改前后体积、延迟、内存与测量轮次
- 未覆盖场景、已知限制、兼容开关与回退方式
- 下一步和对应任务编号
```

### 查阅顺序

- 语言与交互行为查 [GNU Bash 参考手册](https://www.gnu.org/software/bash/manual/bash.html) 中的 Bash Startup Files、Interactive Shells、Job Control 和 Command Line Editing。
- Windows 输入与信号查 [Console Modes](https://learn.microsoft.com/en-us/windows/console/console-modes)、[GenerateConsoleCtrlEvent](https://learn.microsoft.com/en-us/windows/console/generateconsolectrlevent) 和 [Creating a Pseudoconsole Session](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session)。
- 仓库实现与历史取舍查[引擎说明](https://github.com/matrixheaven/fsh/blob/a2b3e89e7ebddd89cac1a2270b2068196a9b964b/docs/原理说明-阶段1-引擎.md)、[性能与体积说明](https://github.com/matrixheaven/fsh/blob/a2b3e89e7ebddd89cac1a2270b2068196a9b964b/docs/原理说明-阶段2-性能与体积.md)及[兼容性基线](../compat/README.md)。
