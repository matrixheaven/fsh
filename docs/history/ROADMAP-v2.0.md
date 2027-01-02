# fsh 路线图 v2.0 · Windows 上的 Bash 语义与日常交互

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

> **已归档**　S01–S22 已完成。I09、R02、R05 的后续验收见 [v2.1](ROADMAP-v2.1.md#verify)。
>
> v2.0 是路线图的第二版。起点为 `flash-sh 2.0.0-rc.1`。上一版的实现与测试记录见 [v1.0 归档](ROADMAP-v1.0.md)。本页的复选框代表待完成的工作，实测结果另列。

[第一批修复](#first) · [交互编辑](#editing) · [语言语义](#language) · [管道与重定向](#io) · [终端与作业](#jobs) · [Windows 原生执行](#windows) · [复现与验证](#verify) · [候选验收](#release)

## 怎么判断这个 Shell 足够好用

用同一个 `fsh.exe` 跑完下面五件事。每项都要检查结果和执行后的会话状态。

| 场景 | 用户应当看到什么 |
|---|---|
| 在空配置下启动，编辑一条跨行中文命令 | 立刻看到带目录的提示符。缩窄再放宽窗口，没有旧行、闪烁或光标漂移。按 Ctrl+C 能回到空提示符 |
| 从历史找回带引号的长命令，改一个路径再执行 | 能按词移动、剪切、粘回和撤销。补全后的空格、中文和引号最终传给程序的内容正确 |
| 运行带函数、数组、管道和错误处理的 Bash 脚本 | 展开得到相同的参数，作用域、退出码、错误行号和文件结果有可核对的参照 |
| 启动 Python 或 Vim，打断前台任务，查看后台作业 | 前台程序拥有键盘。回到 Shell 后，原目录、变量、回显和其他作业仍在 |
| 一整天反复执行外部程序和大型管道 | 首行及时到达，消费者提前退出不挂住，空闲时没有持续轮询或逐步积累的句柄 |

**优先级。** 数据损坏、误执行、终端失控、误杀进程、死锁优先修复。其次解决同一条命令在不同入口结果不一致的问题，再扩大语法和编辑能力。保留原生单文件、精简 PATH 可运行及低空闲开销。日常操作无需打开 `FSH_MODERN=all`。

**开发与发布分开记录。** 开发从 S01 开始，按下列章节推进。现有候选的 [I09、R02、R05](#release) 可使用已冻结的文件独立验收。候选文件变更后，重新记录构建和结果。

<a id="first"></a>

## 第一批 · 让开关、内建命令和报错可信

### 修复前已复现的差异

2026 年 12 月 29 日在 Windows 上用本地 Release 与 Git Bash 5.3.20 对照。可执行文件 SHA-256 前缀分别为 `565330caf730ae27` 和 `037a82064724a6dd`。两边用独立临时 HOME、`--noprofile --norc -c`，清除 `BASH_ENV` 和 `ENV`。这里只记录本次探针，完整差分沿用旧套件。

| 命令 | 本地 fsh | Git Bash | 任务 |
|---|---|---|---|
| `set +h; shopt -qo hashall; echo $?` | 输出 `0` | 输出 `1` | S01 |
| `set +h; hash -p /foo noop; echo $?` | 输出 `0`，仍可查到 `/foo` | 输出 `1`，提示缓存已禁用 | S01 |
| `shopt -s shift_verbose; set -- foo; shift 3` | 状态 1，无诊断 | 状态 1，stderr 指出越界 | S02 |
| `help -s cd` / `help -s nosuchname` | 两次都列出全表并返回 0 | 前者只给语法，后者返回 1 | S03 |
| `history -s echo abc` | 状态 2 | 状态 0 | S05 |
| `type -a fc` | 此机只命中 Windows 的 `fc.exe` | 先列出历史内建命令，再列出系统程序 | S05 |
| `set -H; shopt -qo histexpand; echo $?` | 输出 `1` | 输出 `0` | S06 |
| `set -b; shopt -qo notify; echo $?` | 输出 `1` | 输出 `0` | S17 |

同轮验证中，`"$@"` 保留空参数、`pipefail` 配合 `PIPESTATUS`、`set -C` 保护已有普通文件的简单例子都通过。后续保留这些用例，避免修复复杂情形时破坏基本行为。

- [x] **S01　命令缓存真正受 `set -h/+h` 控制。** 从 [选项读写](../../src/builtins.rs) 和 [命令查找](../../src/shell.rs) 入手。检查 `$-`、`set -o`、`SHELLOPTS`、`shopt -qo hashall`、`hash -p/-t/-r` 与实际执行。用两个临时 PATH 目录放置同名程序，先命中后面的，再在前面放新版本。分别检查开启、关闭、重新开启缓存，记下每次真正运行的程序。补测 `checkhash`、临时 PATH、相对 PATH、`PATHEXT` 和子 Shell 的状态隔离。默认开启时保留缓存性能。
  **验收记录 · 2026-12-29 · `e1ae8fc`**　[黑盒用例](../../tests/compat_regressions.rs)中，前目录 A 起初没有程序，后目录 B 首次命中。补上 A 后默认仍运行 B，临时 PATH 运行 A，恢复后运行 B。子 Shell 清表后运行 A，父 Shell 仍运行 B。`set +h` 运行 A，重新 `set -h` 运行 B，删除记录后运行 A。删除 A 时默认执行失败，开启 `checkhash` 后找到 B。空表禁用期间执行不会写入，重设 PATH 清表，相对 PATH 切换目录后依次运行 B、A。

  [Windows 用例](../../tests/windows/native_v15.py)实际执行 EXE → 临时 CMD → CMD 优先 → EXE 优先，`hash -t` 依次显示 EXE、EXE、CMD、EXE。进程内和子进程模式均通过。单元测试 75 项、兼容回归 101 项、Git Bash 语义对照通过。未跑 Linux 对照，宿主未授权创建符号链接，未提供 UNC 共享。

  **缓存性能**　Windows Ryzen 7 9850X3D，PowerShell 下非交互运行，`cargo build --release --locked -j 2`。PATH 前放 48 个空目录，最后放 System32，每轮在同一 Shell 执行 40 次 `cmd /d /c echo ok`，核对全部输出。三组轮换顺序各测 6 轮，中位数为旧版默认 351.3 ms、新版默认 345.5 ms、新版关闭 786.6 ms。默认性能未见明显退化。SHA-256 前缀 `565330caf730ae27` → `7a419978abf77f2d`，体积增加 1,536 字节。本地原始记录在 `target/s01-bench.txt`、`target/s01-final.log`、`target/s01-native.json`。

- [x] **S02　逐项清点只存状态的选项。** 先实现 `shift_verbose` 和 `interactive_comments`。给 `set`、`shopt` 每一项记录默认值、开关入口、读取状态的位置和一个改变可观察行为的例子。区分完整、部分、仅识别、拒绝四种状态。`notify`、`histexpand` 分别跟 S17、S06。对未提供的限制模式明确诊断，不能让脚本误以为已经受限。兼容行为有变动时列出迁移方式。
  **验收记录 · 2026-12-29**　[选项清单与迁移说明](../SHELL-OPTIONS.md)覆盖 `set` 27 项和 `shopt` 49 项，按入口计完整 20、部分 29、仅识别 24、拒绝 3。拒绝项包括启动时才能确定的 `login_shell`。仅识别项中的 `notify` 归 S17、`histexpand` 归 S06。

  `shift_verbose` 启用后越界返回 1、保留参数并报告计数。交互模式用 `shopt -u interactive_comments` 后，下一行 `echo a # b` 输出 `a # b`，用 `set -o interactive-comments` 恢复后输出 `a`。非交互脚本始终输出 `a`。未实现的受限和特权模式在启动时拒绝，在运行时返回失败，不能用作隔离措施。

  [黑盒回归](../../tests/compat_regressions.rs)的 `s02_` 用例逐项核对两种启动方式的默认值、开关与查询，并覆盖交互标准输入、越界和拒绝路径。Windows 本地单元测试 75 项、兼容回归 106 项和 Git Bash 语义对照通过。未跑 Linux 或真实终端逐项手测。

- [x] **S03　按名称查帮助。** 保留无参数 `help` 列表。`help -s cd` 只显示实际支持的语法，`help clear` 说明 `-x` 和 Ctrl+L，未知主题经 stderr 报错并返回 1。首批覆盖目录、选项、历史、作业、`read`、`type`、`bind`、`complete` 和 Windows 清屏命令。帮助列出的选项逐条执行验证。`type -a` 继续区分别名、函数、内建命令、内置工具和外部程序。

  **验收记录 · 2026-12-29 · `f1433c2`**　[帮助实现](../../src/builtins/help.rs)支持 21 个通用主题及 Windows 的 `clear`、`cls`。无参数仍列出全部内建命令和内置工具。按精确名称查询，可一次给多个名称。`help -s cd` 只输出 `cd: cd [-L|-P] [--] [dir]`，未列出只接受但无实际效果的 `-e` 和 `-@`。缺失主题写入 stderr，退出状态为 1，其他已知主题照常输出。

  [六组黑盒回归](../../tests/compat_regressions.rs)覆盖帮助列出的选项、清屏控制序列和 `type -a` 分类。临时 PATH 下同名 echo 依次显示别名、函数、内建命令、外部文件，cat 显示为内置工具。[Windows 伪终端](../../tests/windows/interactive_v14.py)验证 Ctrl+L 保留草稿、`read -E` 使用注册补全，以及按键绑定、前后台切换。单元测试 75 项、兼容回归 112 项、Git Bash 语义对照和 [交互会话](../../tests/windows/interactive_session.py)（2 次中断）通过。未在 Linux 上复跑。

**第一批完成条件。** 前四行差异有自动化回归，核对输出、退出码和实际副作用。同名程序测试仅修改子进程的 PATH。默认开启缓存时，在同一台机器上对比改动前后重复启动外部程序的延迟。

<a id="editing"></a>

## 第二批 · 一条长命令从输入到执行

- [x] **S04　补足按词移动和剪切粘回。** 在 [editor.rs](../../src/interactive/editor.rs) 与 [keymap.rs](../../src/interactive/keymap.rs) 增加 `backward-word`、`forward-word`、`kill-word`、`yank`、`yank-pop`。优先支持 Alt+B/F、Alt+D、Ctrl+Y 和 Alt+Y，允许重新绑定。连续剪切可合并，一次撤销恢复粘回前的草稿。内部剪切内容留在本会话。隐藏输入不能进入剪切记录。用 `bind -l/-q` 核对支持的动作。

  **验收记录 · 2026-12-29 · `d639eb4`**　Windows 默认编辑模式下，Alt+B/F 按词移动，Alt+D 向前剪切。连续的 Alt+D、Ctrl+K 向后追加，Ctrl+W、Ctrl+U 向前拼接。Ctrl+Y 粘回，紧接着按 Alt+Y 可反复轮换，Ctrl+_ 一次恢复粘回前的文本和光标。会话内存最多保留 32 条，普通 `read -e/-E` 单次独立，`read -s` 不进入编辑器。支持 `bind '"\M-z": kill-word'` 和 `bind -r '\ez'`。

  [按键查询](../../tests/compat_regressions.rs)覆盖 `bind -l/-q`、改绑和解绑。[伪终端](../../tests/windows/interactive_v16.py)在默认、`paste`、`all` 三种配置下核对连续剪切、轮换撤销、隐藏输入、会话隔离和缩放后含中文、组合音标与家庭 Emoji 的参数。[经典控制台](../../tests/windows/classic_console.py)覆盖原生 Alt 事件和 AltGr 输入。Windows 单元测试 76 项、兼容回归 113 项、v1.4 与 v1.6 交互套件通过。未做物理键盘和各终端宿主的人工复核。

- [x] **S05　历史可编辑、可合并。** 扩展 [history.rs](../../src/interactive/history.rs) 的 `history -s/-d/-a/-n/-r/-w`。两个会话交错追加与重读，核对条目顺序、多行边界、容量和重复项。Ctrl+R 连续向前查找，取消恢复草稿与光标。分步实现 `fc -l`、编辑后执行、`fc -s`。在 Windows 明确告知 `fc` 名称占用变化，保留 `fc.exe` 直达文件比较工具，并验证 `enable -n fc`。编辑器失败或取消时不得执行草稿。

  **验收记录 · 2026-12-29**　[双会话测试](../../tests/windows/interactive_v16.py)让两个 Windows 伪终端共用历史文件，交错执行 `history -a` 和 `-n`，再用 `-c`、`-r` 从磁盘重建列表。核对重复项、多行中文、容量裁剪、`erasedups`、连续 Ctrl+R、Ctrl+G 和 Esc 取消后在草稿原光标插字。各窗口按本地录入和导入顺序显示，文件按加锁写入顺序保存。`-n` 依据文件内容识别新增条目。旧格式没有唯一编号，若裁剪后整份文件内容与上次完全相同，无法区分新旧副本。

  [命令回归](../../tests/compat_regressions.rs)覆盖删除区间、写入失败后重试、子 Shell 隔离、`-w` 覆盖、[fc](../../src/interactive/history/fc.rs) 编号与前缀选择、编辑后在当前 Shell 执行、替换重放与递归保护。编辑失败、删除草稿、清空或未修改均取消。Windows 比较文件请用 `fc.exe`，或执行 `enable -n fc` 恢复原来的 `fc` 查找行为。两种方式均已用同一对文件验证。Windows 单元测试 76 项、兼容回归 116 项通过。发布版通过交互会话、v1.4 和 v1.6 三套 Windows 回归。

- [x] **S06　历史展开有明确的启停边界。** 先测 `set -H/+H`、`!!`、`!$`、`!前缀`、`:p`、`histverify`，再覆盖单引号、双引号、转义、粘贴和多行。首版保留现有默认行为，显式开启才改变输入。展开失败留在当前会话，`:p` 只打印，`histverify` 回填后需再次确认。用含 `!` 的路径和参数验证未启用时内容原样传递。

  **验收记录 · 2026-12-29**　[历史展开](../../src/interactive/history/expansion.rs)默认关闭，只在交互终端提交时处理 `!!`、`!$`、`!前缀` 和 `:p`。脚本、`-c`、`read` 不展开。查找失败丢弃本次输入，返回 1，保留会话。Windows 编辑器启用 `shopt -s histverify` 时回填，可改写、确认或取消，确认时不重复展开。系统行输入无法回填，只预览。此项未实现数字事件、子串搜索或其他 Bash 修饰符。

  [选项回归](../../tests/compat_regressions.rs)核对 `$-`、`SHELLOPTS`、`BASHOPTS`、`set -o` 和 `shopt`。[Windows 伪终端](../../tests/windows/interactive_v16.py)核对带感叹号的中文路径、单引号和双引号跨行、反斜杠、括号粘贴、失败恢复、只打印、修改后确认、Ctrl+C 取消和关闭行编辑后的预览。通过文件落盘验证执行时机。Windows 单元测试 78 项、兼容回归 117 项通过。发布版通过交互会话、v1.4 和 v1.6 三套 Windows 回归。

- [x] **S07　补全以最终参数为准。** 统一 [候选生成](../../src/interactive/completion.rs) 和 [可编程补全](../../src/interactive/programmable.rs) 对引号、等号、冒号、重定向、光标后缀的处理。补上 `compgen -F`。检查 `COMP_LINE`、`COMP_POINT`、`COMP_WORDS`、`COMP_CWORD` 和 `COMPREPLY`。在 `cd`、命令参数、`>` 后分别按 Tab，用参数探针验证含空格、中文、单引号和末尾反斜杠的路径。慢目录结果过期后不得覆盖新输入。

  **验收记录 · 2026-12-29**　普通 Tab、菜单和可编程补全共用[光标与分词逻辑](../../src/interactive/completion/context.rs)。光标右侧已有的扩展名、闭引号和后续参数保留。默认 `cd` 过滤普通文件，重定向目标直接查路径。`compgen -F` 可配合 `-V`、`-P`、`-S` 和 `-X`。[回调约定与示例](../MODERN_TERMINAL.md#tab-和可编程补全)列出交互与独立调用的区别、UTF-8 字节偏移和分词限制。

  [ConPTY 参数探针](../../tests/windows/interactive_v14.py)用原生 Python 读取实际参数，核对空格、中文、单引号、末尾反斜杠、等号、冒号和光标后缀。进入目录后写文件核对 `cd`，两次 Tab 连续补全目录及重定向文件名，再检查文件内容。回调同时记录 `COMP_LINE`、`COMP_POINT`、`COMP_WORDS`、`COMP_CWORD` 和位置参数，以最终参数验证 `COMPREPLY`。[延迟结果测试](../../src/interactive/modern.rs)控制真实目录结果的交付时机，检查请求代次、文本及光标变化。未用远程共享盘制造真实网络阻塞。Windows 单元测试 80 项、兼容回归 118 项通过。发布版通过交互会话、v1.4 和 v1.6 三套 Windows 回归。

- [x] **S08　多行、提示符和缩放共用编辑状态。** 让续行、Heredoc、历史回填、撤销和带颜色的 `PS1/PS2` 走同一套光标计算。维护字节位置、字符簇、显示列三种坐标。窄窗跨行时按左右键只移动光标，缩放或改字时只刷新受影响区域。重绘不得重跑 `PROMPT_COMMAND`，也不能改掉 `$?`。补齐 `.inputrc` 常见条件块、按键前缀与 Esc 取消，保留 Vi 模式和 `--nolineediting` 回退。

  **验收记录 · 2026-12-29**　[编辑器](../../src/interactive/editor.rs)为每个字符簇记录 UTF-8 字节偏移、绘制前位置和实际光标位置。ASCII 快速追加同步更新位置表。左右移动直接定位，改字从首个文本或颜色变化的字符簇重绘，宽度变化时按编辑区域重新布局。历史调回可撤销到原草稿及光标。[按键与提示符配置](../MODERN_TERMINAL.md#多行编辑和按键)说明嵌套条件、组合键和 Esc 取消。

  [控制台单元格测试](../../tests/windows/unicode_console.py)覆盖彩色提示符、18→12→22 列缩放、宽字符、填满右边界的 Heredoc、跨行移动和插入撤销。[交互回归](../../tests/windows/interactive_v16.py)核对续行、历史回填、最终文件、`PROMPT_COMMAND` 次数及 `$?`，并验证多键绑定和取消。[选项回归](../../tests/compat_regressions.rs)检查条件分支、查询、解绑及错误行号。Windows 单元测试 81 项、兼容回归 119 项通过。发布版通过 Unicode 屏幕、v1.4、v1.6、交互会话和经典控制台回归，多行组合测试覆盖默认模式与 `FSH_MODERN=all`。未逐一人工复核 Windows Terminal 和 VS Code。

**验收动作。** 在 `printf '<%s>\n' 'C:\项目 A\é🙂👨‍👩‍👧‍👦'` 中移到路径中段，剪切到行尾、粘回、撤销、重新粘回。缩窄到折行后恢复宽度，按左右键经过 Emoji。核对最终参数、字符簇边界、光标坐标和上方历史行。随后用 Ctrl+R 取回原命令并取消。这组动作在默认编辑器和开启可选增强时各做一次。

<a id="language"></a>

## 第三批 · Bash 脚本按预期执行

- [x] **S09　参数展开不丢失参数边界。** 在 [参数向量回归](../../tests/conformance/semantics_v14.py) 中用外部 Python 将每次调用的 argv 逐项编码成 JSON，再解析成字符串数组逐项对照。覆盖未设置与空值、空数组、稀疏数组、`"$@"`、`"$*"`、前后缀、嵌套默认值、自定义 IFS、无匹配 glob、隐藏文件，并通过函数、子 Shell 与外部程序验证。JSON 只作为无歧义的测试传输格式，空参数和含空格参数分别断言。
- [x] **S10　变量作用域和错误传播。** 在 [shell.rs](../../src/shell.rs)、[builtins.rs](../../src/builtins.rs) 与差分回归中核对 `local`、`declare -g/-n`、临时赋值、`source` 参数、函数位置参数、`return`、`exit`、条件和短路列表。增加 `set -eEuo pipefail` 场景，以及 `ERR`、`RETURN`、`EXIT` 对照，记录状态、次数、`LINENO`、`FUNCNAME`、`BASH_LINENO`、管道和命令替换结果。修复子 Shell 复合命令未携带起始行号导致 ERR trap 读到上一行的问题。
- [x] **S11　补齐 Bash 5.3 当前 Shell 命令替换。** [parser.rs](../../src/parser.rs) 解析 `${ list; }` 与 `${| list; }`，后者临时提供 `REPLY` 并在返回时恢复调用方值。执行直接运行在当前 Shell，保留变量副作用和失败状态，并捕获普通形式 stdout 后去掉尾随换行。同步 AST、执行、`-n`、`--inspect`、静态只读检查和 [语义测试](../../tests/conformance/semantics_v14.py)。验证嵌套、重定向、函数局部 `REPLY`、状态传播和只解析不执行。
- [x] **S12　语法错误可定位、可恢复。** [语义对照](../../tests/conformance/semantics_v14.py) 覆盖未闭合引号、缺少 `fi/done/esac`、嵌套替换、多份 Heredoc，以及 `-c`、文件和 `-s` 入口。文件模式确认已完成的前一条顶层命令只执行一次，EOF 报错行号保留。交互续行、非法命令恢复和未完成 Heredoc 后 Ctrl+C 清理由 [同一会话回归](../../tests/windows/interactive_session.py) 验证。

**S11 的两个最小对照。** 本机 Git Bash 5.3.20 与 fsh 均输出 `new/ok` 和 `old/new`。第一例保留对 `x` 的赋值，第二例还原调用方的 `REPLY`。

```bash
x=old; y=${ x=new; printf ok; }; echo "$x/$y"
REPLY=old; y=${| REPLY=new; }; echo "$REPLY/$y"
```

<a id="io"></a>

## 第四批 · 管道及时出结果，重定向不损坏数据

- [x] **S13　验证重定向顺序和描述符寿命。** 对照 `>out 2>&1` 与 `2>&1 >out`，覆盖 `exec {fd}>file`、复制、移动、关闭、重复使用和失败恢复。验证函数返回、嵌套调用、内建命令报错后原输出仍可用。`set -C` 下用两个竞争写入者验证已有文件不被截断，另查 `>|`、只读文件、链接和打开失败。所有写入只在临时目录执行。
- [x] **S14　让早退、背压和 EOF 可重复验证。** 沿用[流式测试](../../tests/compat-edge/procsub_streaming.py)的握手方式。生产者写首行后等消费者确认，收到确认才继续。覆盖内置到原生、原生到内置、三段混合管道、`head -n 1` 早退和消费者异常退出。正常模式与 `FLASH_SH_NO_INPROC=1` 各跑一次，比较两路输出、`PIPESTATUS` 和资源释放。测试超时只清理这次启动的进程树。
- [x] **S15　读写边界与进程替换。** 混合 `read -r/-t/-N/-d`、`mapfile`、`cat` 和外部读取器，验证前一个命令未吞掉后一个命令的数据。覆盖 CRLF、NUL、非法 UTF-8、末行无换行以及 `strict_line_endings`。对 `<(…)`、`>(…)` 和 `coproc` 分别记录首字节到达、最后写端关闭、`wait` 状态、取消与临时文件清理。需要 seek 的原生程序保留文件回退，实时标准输入不能退成整段落盘。

**最小判定。** `true | false | true` 在 `pipefail` 开启时状态为 1，关闭时为 0，两种情况下三个阶段均应得到 `0 1 0`。必须在下一条命令的同一次展开中采集 `$?` 和 `PIPESTATUS`。长流测试把输入扩大十倍，记录固定缓冲路径的峰值内存，单列确实需要整份结果的命令替换和排序。

**Windows 验收记录（2026-12-29，提交 `cba7533`）。** [I/O 回归](../../tests/compat-edge/io_contracts.py)在本机发布构建上连续通过三轮，已接入 Windows 和 Linux CI。另通过 9 项相关 Rust 黑盒测试、语义对照、实时进程替换和临时文件清理测试。

- S13 原先在检查路径后以截断方式打开，两个进程都看到路径不存在时可能覆盖先写入的内容。现在用 `create_new` 排他创建。两进程竞争新文件时只有一个成功，对已有文件的硬链接写入时两个都失败，原字节不变。`>|`、只读文件、打开失败和 `/dev/null` 已测。当前 Windows 账户无创建符号链接权限，普通符号链接和悬空链接留给具备权限的 CI 环境验证。
- S14 两种模式下 `yes x | head -n 1` 的阶段状态均为 `141 0`，原生消费者退出 23 时为 `141 23`。三段管道握手后逐块验证 10 MiB。Windows 用独立 Job Object 检查退出后无存活后代，超时仅回收该作业。另用[进程树测量](../../bench/readme_bench.py)跑 `cat blob | cat | wc -c`，输入从 1 增至 10 MiB，每档三次取中位数。默认模式主进程峰值工作集 5.8 → 5.8 MiB，作业峰值提交量 3.0 → 3.0 MiB。禁用进程内执行时分别为 5.7 → 5.8 MiB、5.6 → 5.7 MiB。该结果仅适用于流式路径，命令替换和排序需另计整份数据。
- S15 管道和文件均逐字节核对，Windows 默认 `read -r` 去掉 CRLF 的 CR，严格模式保留。`mapfile -t` 只去掉指定分隔符。超时后的下一次读取仍取得完整数据。三类作业均在对端结束前读到首字节，最后写端关闭后收到 EOF。输入替换、输出替换、协进程的测试退出码分别为 15、16、17，逐个取消后均为 143。原生程序通过标准输入实时读取，需要 seek 的路径参数使用文件回退。

<a id="jobs"></a>

## 第五批 · 谁在前台，谁接收键盘和中断

- [x] **S16　区分取消编辑、打断命令和退出程序。** 联查 [终端模式](../../src/interactive/terminal.rs)、[进程管理](../../src/proc.rs)和 [Windows 启动](../../src/proc/win_spawn.rs)。原 [Python 回归](../../tests/windows/programs_v20.py)按整个前台进程结束验收。新增独立场景，先验证能否让交互 Python 在执行长语句时自行处理 Ctrl+C，回到同一 PID 的 `>>>`，随后还能读取旧变量。另测一次性 Python 命令被打断后回到 fsh。按宿主记录结果，不把退回 fsh 算作 REPL 留存通过。
- [x] **S17　作业通知与状态只消费一次。** 在 [jobs.rs](../../src/jobs.rs) 中核对并发完成、`jobs -n`、`%+/%-`、`wait -n -p`、按 PID 等待与 `disown`。`set -b` 开启后及时显示完成通知，关闭时留到下一提示符，不得吞掉后续 `wait` 的退出码。输入一半的命令、历史搜索、中文组合输入和补全菜单均须保持可用。分别记录 Shell 自身输出和直接写控制台的外部程序。
- [x] **S18　明确 `fg/bg` 的能力。** 协作任务验证暂停、继续、重新接管输入和再次中断。原生后台程序启动时可能已拿到空 stdin，之后 `fg` 只能等待。为这种作业提供清楚的状态说明，另用隔离原型验证可交互的启动与接管。只有能够可靠恢复输入、传递窗口大小、取消和回收时才扩大支持范围。无法暂停的目标应保持运行并报告原因。
- [x] **S19　关闭窗口与异常退出能收尾。** 组合启动器先退出、宿主断开、两次 Ctrl+C、超时、后台子孙和嵌套 Shell。核对只有本次拥有的进程树被清理。每例保留一个独立哨兵，禁止按映像名结束无关进程。用 [terminal_lifetime.py](../../tests/windows/terminal_lifetime.py) 与 [job_control.py](../../tests/windows/job_control.py) 记录句柄、临时文件以及超时后的剩余进程。

| 操作 | 可检查的结果 |
|---|---|
| 提示符输入半行后 Ctrl+C | 半行不执行，下一条能读到 130，Shell PID、变量和目录不变 |
| 运行 `sleep 30` 后 Ctrl+C | 不等到超时即可继续输入，后台哨兵存活 |
| Python REPL 中断长语句 | 单独核对 Python PID、旧变量及回到 `>>>` 的能力。没做到则保留平台差异 |
| Vim 退出或分页器按 q | 原屏幕、输入回显、光标可见性和下一条命令的快捷键恢复 |
| 嵌套 fsh 退出 7 | 父会话可读到 7，再按 Ctrl+C 不会退回外层 PowerShell |

**验收记录 · 2026-12-29 · `a3af94b`**　Windows 11 26300，Python 3.12.10。发布构建 SHA-256 为 `3af74b640a8762840f24d0c94ff2d543d9033db4fe01b4d39d64ef0ffc5697dc`。

| S16 宿主 | 长语句中断后读取同一 PID 和旧变量 | 一次性 Python 中断 | 本地报告 |
|---|---|---|---|
| ConPTY | 捕获 `KeyboardInterrupt` 后匹配 `>>>`，核对 PID 和 37，显式退出 19 | fsh 130 | `target/s16.json` |
| Win32 新控制台 | 再次执行 Python 语句，文件核对 PID 和 37 | fsh 130 | `target/s16-classic.json` |
| Windows Terminal | 同上 | fsh 130 | `target/s16-wt.json` |
| 隔离 VS Code 集成终端 | 同上 | fsh 130 | `target/s16-code.json` |

- **S16** 原先 Ctrl+C 立即终止整个前台树。现在仅在等待直接启动且三路标准流连接控制台的交互 Python 时，让解释器自行处理控制台 Ctrl+C。范围见[候选说明](https://github.com/matrixheaven/fsh/blob/a2b3e89e7ebddd89cac1a2270b2068196a9b964b/docs/RELEASE_CANDIDATE.md)。[宿主测试](../../tests/windows/classic_console.py)核对恢复后的输入模式。其他程序在 ConPTY 的单独结果不代替 R02。
- **S17** 原先 `notify` 固定关闭，通知后 `wait -n` 也找不到作业。[编辑测试](../../tests/windows/interactive_v16.py)验证 `set -b` 在有作业时约每 80 ms 检查一次，复用现有编辑重绘，不重跑提示符。`set -m +b` 在下一次主提示符报告，`set +m +b` 保留静默模式。关闭行编辑时只在提示符前检查。完成通知、`jobs -n` 和 `wait -np` 分别核验，已通知的完成状态可供一次 `wait -n`。非 POSIX 模式保留按 PID 再查状态的原有行为。
  - Shell 输出走编辑器重绘，半行输入、光标、历史搜索、补全菜单通过。Windows Terminal 中，用户在微软拼音候选未提交时收到 `Exit 37`，候选仍在，选词后输出「中文」，无重影。
  - 外部 Python 直接写控制台绕过编辑器。实测通知后继续插入字符，提交值为 `direct-XZ`。不保证所有外部程序直接写屏时的视觉布局。
- **S18** [协作作业测试](../../tests/windows/interactive_v14.py)覆盖 STOP、bg、fg、读取前台输入和再次 Ctrl+C。修复 `fg` 中断后已退出作业残留在 `jobs -p` 的问题。最多等 250 ms 确认退出，仍运行的作业保留。原生作业不支持暂停时返回 1 并保留进程。若启动时脱离控制台输入，`fg` 明示只能等待。独立 ConPTY 原型验证输入隔离、接管、73×19 缩放、取消与退出 27，未启用通用原生作业接管。
- **S19** [宿主断开测试](../../tests/windows/terminal_lifetime.py)在启动器退出后确认父会话可用，嵌套 Shell 返回 7，两次 Ctrl+C 均返回 130。句柄 70 → 70，关闭宿主后 Shell、后台子进程、孙进程均退出，临时替换文件为零。[作业回归](../../tests/windows/job_control.py)全部 36 项通过，独立哨兵存活。嵌套后台超时返回 124，已跟踪的后台进程及子进程残留为零。64 次失败启动前后句柄均为 83。记录见 `target/s19-jobs.log`。

<a id="windows"></a>

## 第六批 · Windows 路径和原生程序可预测

- [x] **S20　命令解析和实际执行一致。** 临时目录内构造同名函数、内建命令、内置工具、`.exe`、`.cmd` 和 `.ps1`。分别检查 `type -a`、`command -v`、`command`、`env`、`xargs` 和 `find -exec` 各自应跳过的层。显式路径必须命中所指文件。覆盖 PATH 与 PATHEXT 顺序、空项、当前目录变化及 `FLASH_SH_SELF_SH` 开关。保留 `fsh.exe` 独立安装名。
- [x] **S21　参数传递可逐项核对。** 扩展 [argv 探针](../../tests/windows/argv_v15.rs)。原生程序、批处理和 PowerShell 脚本分别验证空参数、双引号、末尾反斜杠、中文、Emoji、`%`、`!`、`&`、长参数和超长命令行。路径转换只应用到明确匹配的参数。URL、正则和看起来像盘符的普通文本都要有反例。无法无损传递的组合要说明限制，超长输入不得静默截断。
- [x] **S22　目录状态一致。** 测试 `cd -`、`CDPATH`、`pushd/popd/dirs`、`pwd -L/-P`、驱动器相对路径、联接、UNC 与已删除目录。成功后对比 `PWD`、`OLDPWD`、提示符、补全根目录和原生子程序得到的工作目录。失败时目录栈与先前状态不变。没有可用共享时，UNC 实际访问记为未测。

### S20–S22 验证记录

实现与测试见 `712d341`。本地发布构建 SHA-256 为 `70C56BC9EE252E560B411ADBD415BE7C6338B7EEB7C5206558BE23F8F8081BCF`。[原生工作流](../../tests/windows/native_v15.py)在默认模式和 `FLASH_SH_NO_INPROC=1` 下均通过，含真实 PowerShell 7 和 ConPTY。另通过启动配置测试及 6 项 Rust 定向回归。复跑命令如下。

```powershell
python tests/windows/native_v15.py target/release/flash-sh.exe --pwsh "$PSHOME\pwsh.exe" --json target/s20-s22.json
python tests/interactive/startup.py target/release/flash-sh.exe
cargo test -j 2 --test compat_regressions -- hashall v106_f938ce1 s03_directories windows_walks_parent windows_directory_operands --test-threads=1
```

**S20**　原来关闭自托管并运行外部 bash 后，再开启仍会命中旧路径。命令缓存现在核对 `FLASH_SH_SELF_SH`，切换 0 → 1 → 0 实测依次执行外部探针、当前 fsh、外部探针。`fsh.exe` 保留独立名称。普通 PATH 与精简 PATH 均验证了临时安装，未修改系统 Bash。Windows 跳过空 PATH 项，用 `.` 显式搜索当前目录。先按目录，再按 PATHEXT 选择，`type -a` 每个目录列首个命中。

| 入口 | 同名 echo | 同名 cat |
|---|---|---|
| 直接运行、`command -v` | 函数 | 函数 |
| `command`、`xargs`、`find -exec` | 内建命令 | 内置工具 |
| `env` | PATH 中的程序 | 内置工具 |
| 显式指定文件 | 直接执行指定的 .exe、.cmd 或 .ps1 | 同左 |

**S21**　修复前超长批处理交给 CMD 报错，超长 PowerShell 命令只给系统错误 206。现在按最终引号和转义后的 UTF-16 单元数检查，批处理保守限制为整条命令 8191，其他进程为含结尾 NUL 的 32767。超限在启动前报错并返回 126。原生和 PowerShell 逐项比对数量与 UTF-8 字节，覆盖首尾空参数和 4096 字符长参数。批处理的 `%1` 保留外层引号，内嵌双引号会双写，带空格的尾反斜杠会加倍。`%*` 转发测试覆盖空值、中文、Emoji、尾反斜杠、百分号、感叹号和与号。脚本自行启用延迟展开、再次解析或剥离引号时不能保证无损。URL、正则与盘符样式文本反例保持原样。与真实路径同形的文本可用 `MSYS2_ARG_CONV_EXCL` 排除。

**S22**　原来无参数 `pushd` 失败会丢栈顶，`OLDPWD` 只读时可能报错却已切换目录。现在先检查目录变量，切换成功才更新栈。只读、循环引用、整数或强制大小写的目录变量会阻止相应写入。CDPATH 识别 Windows 盘符和分号。实测 `cd -`、驱动器相对路径、联接的逻辑与物理路径以及原生子进程 cwd 和环境变量。ConPTY 验证进栈、失败和出栈后的提示符与 Tab 补全。当前目录被删除后，`pwd -L` 保留逻辑路径，`pwd -P` 和对应命令替换报错返回 1，默认逻辑模式可用 `cd ..` 恢复。

**未测范围**　无可用共享，真实 UNC 访问未测。可给原生工作流追加 `--unc-root` 和已有可写共享路径。主机未授予符号链接创建权限，跳过符号链接，目录联接已通过。

<a id="verify"></a>

## 每次修改如何验证

### 先复现，再修正

在项目根目录用 PowerShell 7 运行。以下命令针对构建目录，不覆盖已安装的 fsh。Git Bash 只作差分参照，先确认它的完整路径。如果尚未构建，可运行 `cargo build --release --locked -j 2`。

```powershell
$exe = (Resolve-Path .\target\release\flash-sh.exe).Path
$ref = (Get-Command bash.exe -CommandType Application).Source
$exe, $ref | ForEach-Object {
    $_
    & $_ --version | Select-Object -First 1
    Get-FileHash -LiteralPath $_ -Algorithm SHA256
}
```

确认第二个程序报告 GNU Bash 后，比较下列短命令。每行独立启动，`echo $?` 打印前一个操作的状态，外层进程在最后一次 `echo` 成功时会返回 0。

```powershell
$cases = @(
    'set +h; shopt -qo hashall; echo $?'
    'set +h; hash -p /foo noop; echo $?'
    'shopt -s shift_verbose; set -- foo; shift 3'
    'help -s cd'
    'set -o pipefail; true | false | true; printf "%s %s\n" "$?" "${PIPESTATUS[*]}"'
)
foreach ($case in $cases) {
    foreach ($shell in @($exe, $ref)) {
        Write-Host "$shell  $case"
        & $shell --noprofile --norc -c $case
        Write-Host "exit=$LASTEXITCODE"
    }
}
```

上面是快速观察。自动化用隔离 HOME 和清空启动钩子的子进程复现，分别捕获 stdout、stderr、退出码、文件变化和进程状态。对比时只归一化临时根目录和程序名前缀，保留错误位置、空参数和 CR 字节。

### 按改动选测试

| 改动 | 优先扩展的现有测试 | 还要验证 |
|---|---|---|
| S01–S03、S09–S12 | [语义对照](../../tests/conformance/semantics_v14.py)、[黑盒回归](../../tests/compat_regressions.rs) | Git Bash 与 Linux GNU Bash 5.3 分开记录，已知差异不能掩盖新差异 |
| S04–S08 | [交互回归](../../tests/windows/interactive_v14.py)、[Unicode 控制台](../../tests/windows/unicode_console.py)、[可选增强](../../tests/windows/interactive_v16.py) | 用户按键、最终参数和屏幕位置分别核对 |
| S13–S15 | [I/O 回归](../../tests/compat-edge/io_contracts.py)、[实时管道](../../tests/compat-edge/procsub_streaming.py)、[临时文件清理](../../tests/compat-edge/procsub_cleanup.py) | 提前退出、超时、读写失败和两种执行路径 |
| S16–S19 | [同一会话](../../tests/windows/interactive_session.py)、[作业](../../tests/windows/job_control.py)、[真实程序](../../tests/windows/programs_v20.py) | Ctrl+C 后再次输入，同一 PID 以及无关进程存活 |
| S20–S22 | [原生工作流](../../tests/windows/native_v15.py)、[启动配置](../../tests/interactive/startup.py)、[Windows 参数](../../tests/windows/argv_v15.rs) | 普通 PATH 和精简 PATH 分开跑，系统默认 Bash 保持原样 |

本地一次只跑相关小集。Rust 构建用 `-j 2`，测试串行。跨平台全量差分由 [CI](../../.github/workflows/ci.yml) 执行，长时测试单独安排。任何新增进程测试都要设超时，并回收本次创建的子孙进程。以下为独立入口，按需选择。

```powershell
python tests/conformance/semantics_v14.py $exe $ref
python tests/windows/unicode_console.py $exe
python tests/compat-edge/io_contracts.py $exe
python tests/compat-edge/procsub_streaming.py $exe
python tests/compat-edge/procsub_cleanup.py $exe
```

**本次复跑。** 2026 年 12 月 29 日，Git Bash 5.3.20 与发布构建 fsh 的 [语义差分](../../tests/conformance/semantics_v14.py)通过。新增用例逐项核验参数向量、作用域、陷阱与行号、两种当前 Shell 替换、只解析和静态检查，以及语法错误在 `-c`、文件和 `-s` 入口的行为。[Rust 单元与黑盒回归](../../tests/compat_regressions.rs)通过 81 项和 119 项。[交互会话](../../tests/windows/interactive_session.py)通过，含续行、非法语法恢复、未完成 Heredoc 的 Ctrl+C 清理和重复中断。`interactive_v16.py` 的按键、历史、补全、重绘和交互工具测试也通过。

**勾选规则。** 一项任务至少附上修改前复现、实现提交、自动化用例、实测结果和仍不支持的边界。已有行为通过对照即可记录，不为勾选任务改写正常代码。未测宿主、缺少依赖、平台无法提供的能力分开记录。子项只完成一部分时保留未勾选状态并写下下一步。

<a id="release"></a>

## 候选验收与性能预算

原候选的记录在 [v1.0 第 8 节](ROADMAP-v1.0.md#v20)。`8d1e8e3` 增加了 Windows 版 `clear` 和 `cls`，`306918b` 更新了相关回归。以实际待发布文件的 SHA-256 关联测试，不按同一版本字符串合并证据。

- [ ] **I09　中文输入与宽字符。** Windows Terminal 早期构建曾通过拼音提交。VS Code 的后续构建通过缩窄再放宽、方向键跨 Emoji 和完整回显。两次覆盖范围不同。按[手测步骤](ROADMAP-v1.0.md#v13-acceptance)在同一候选的三种宿主分别验证候选提交与取消、组合音标、Emoji、制表符、缩放、删除与重插。终端注入 Unicode 不能替代实际选词。
- [ ] **R02　真实宿主交叉验收。** 在 Windows Terminal、传统控制台和 VS Code 集成终端中，分别运行 Python、Node.js、Git 分页器、Vim、PowerShell、CMD 和嵌套 fsh。每格记录构建、宿主、应用版本、退出状态、光标与下一条输入。缺失的程序单列。尤其核对 S16 的两类中断。
- [ ] **R05　发布审查。** 按[候选指南](https://github.com/matrixheaven/fsh/blob/a2b3e89e7ebddd89cac1a2270b2068196a9b964b/docs/RELEASE_CANDIDATE.md)核对版本、哈希、系统依赖、许可证、支持矩阵、安装升级和回退。最终包保留两版路线图。核对 R03 的 10,000 条命令和八小时报告是否属于待发布文件，有变化时重测。发布通过验收的原始文件。

| 项目 | 目标与判定 |
|---|---|
| 启动和按键 | 默认首屏中位 ≤ 30 ms，按键 P95 ≤ 5 ms。旧记录有首屏 37.95 ms、按键 15.68 ms 的一轮，同轮 Win32 回显为 15.62 ms。附同机原始数据和对照，不直接扣掉宿主耗时宣称达标 |
| 体积和空闲 | Windows x64 单文件 ≤ 6 MiB，空闲工作集中位 ≤ 12 MiB，60 秒空闲 CPU 增量接近 0。另记私有提交量、线程、句柄和残留进程 |
| 脚本和管道 | 普通 `-c`、`-lc`、外部程序和主要管道逐项对照。非交互中位耗时回退目标 ≤ 5%，三轮中两轮超标先复查测量噪声，再定位改动 |
| 兼容与稳定 | 历史固定集为 Linux 490/490、Windows 486/490。四项已知差异为一项 CRLF 和三项权限行为。新用例另列，不用固定集分数推断完整兼容。数据损坏、误杀、死锁、持续资源增长、无法恢复终端或未解释的差分回归均阻止推广 |

测量复用 [交互基准](../../bench/interactive_windows.py)、[非交互基准](../../bench/verify_baseline.py)和[长时测试](../../tests/windows/soak_v20.py)。记录基线与候选哈希、编译参数、机器、终端、测量轮次和原始报告位置。完成任务后同步更新页首的下一项。
