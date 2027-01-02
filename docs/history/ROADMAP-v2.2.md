# fsh 路线图 v2.2 · 让选项真正影响行为

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

> **下一项 [S56 · Linux 复跑](#results5)**　已完成[第一批](#results)、[第二批](#results2)、[第三批](#results3)和[第四批](#results4)。起点 14 项中 13 项已有行为，`nolog` 仅做状态兼容。[第五批实测](#results5)中首屏和按键超预算。另待 [V01–V03](#release)。
>
> 2026-12-30，以 `d53b100` 为起点。[v2.1 的 S23–S29](ROADMAP-v2.1.md#results) 已完成。v2.2 是计划编号，勾选项表示该阶段已验收，不改变现有程序版本和选项默认值。

[现场差异](#baseline) · [目录与终端](#first) · [补全与脚本](#second) · [依赖与兼容](#third) · [40 项后续完善](#partial) · [回归与发布](#release)

<a id="baseline"></a>

## 基线与目标

[选项清单](../SHELL-OPTIONS.md) 和起点 Release 的 `set -o`、`shopt` 共列出 **77 个入口**。两个拼写映射到同一状态时仍分别计数。

| 起点程度 | set | shopt | 合计 | 计划 |
|---|---:|---:|---:|---|
| 仅识别 | 1 | 13 | 14 | S30–S43 逐项验收 |
| 部分 | 19 | 21 | 40 | S44–S54 按场景补测，确认差异后再修 |
| 完整 | 6 | 14 | 20 | 保留现有行为回归 |
| 拒绝 | 1 | 2 | 3 | 保留诊断和启动边界 |

前两批优先解决十个日常选项，再处理主机名、翻译、邮件与兼容占位。缺少依赖时保留原评级，说明原因。不能通过删除入口、改变默认值或只读回开关状态来减少待办数。

### 修改前实测

Windows x64，本地开发构建 SHA-256 前缀 `d7490d349eef8443`，Git Bash 5.3.20。两边各用独立临时 HOME 和工作目录，清空 BASH_ENV、ENV，以 `--noprofile --norc -c` 运行。以下三项已实测，后文其余用例为验收设计。

| 探针 | fsh | Git Bash | 结论 |
|---|---|---|---|
| `shopt -s gnu_errfmt; fsh_missing_22` | 位置为 `line 1` | 位置为 `:1:` | 都返回 127。关闭后都用 `line 1` |
| 依次 `set +o nolog`、`set -o nolog`、`set +o nolog`，每次检查 `shopt -qo nolog` | 1 → 1 → 1 | 1 → 0 → 1 | 仅 Git Bash 在中间将 nolog 加入 SHELLOPTS |
| `mkdir sub; shopt -s autocd; ./sub; echo $?` | 输出 126 | 输出 126 | 留作非交互反例，正例必须在交互会话中运行 |

**每项完成条件**　先固定失败样例或差异，再测默认、切换、恢复和子 Shell 隔离。记录输入、退出码、两路输出、文件或终端状态、提交、构建哈希和未测边界。同步核对[选项实现](../../src/builtins.rs)、[支持程度查询](../../src/builtins/help.rs)、清单和迁移说明。按实际覆盖范围标记 `partial` 或 `full`。

<a id="first"></a>

## 第一批 · 目录导航与窗口尺寸

- [x] **S30　`autocd`（默认关）**　交互输入 `./项目/` 和带引号的空格目录，核对实际目录、PWD、OLDPWD 和目录栈。用同名函数、别名、内建、PATH 程序和目录对照解析顺序。测多参数及尾部分隔符。脚本、`-c` 和 standby 不自动跳转，失败后原目录仍可用。
- [x] **S31　`cdspell`（默认关）**　交互式 `cd` 在正常解析失败后尝试修正。分别测漏字、多字、相邻字符颠倒、逐级路径、中文和无权限目录。正确路径优先，核对 CDPATH 和 `cdable_vars` 的顺序。建议多个同等候选时提示歧义并保持原目录，记录与参照可能不同的取舍。
- [x] **S32　`dirspell`（默认关）**　目录分量不存在时，Tab 尝试纠正后继续补全下一级。用 `Documetns/报` 和两个相近目录验证唯一匹配、候选选择、Esc 取消、一次撤销。Tab 不执行命令、不改 cwd。单开 S31 或 S32，验证两者互不代替。
- [x] **S33　`direxpand`（默认关）**　补全 `$HOME/`、`${HOME}/` 和波浪号路径，比较展开前后的编辑文本及真实 argv。覆盖空格、中文、尾部反斜杠、未定义变量和光标位于词中。预览不执行命令替换。关闭时保留输入拼写，与 S35 交叉测试。
- [x] **S34　`checkwinsize`（默认开）**　外部程序运行期间缩放窗口，返回后从连接终端的 stderr 查询行列，核对 `LINES`、`COLUMNS`。分别测关闭、再开、stderr 重定向、非 TTY、子 Shell 和手工设值。关闭时编辑器仍应正确重绘，不增加空闲轮询。

**验证入口**　[执行器](../../src/shell.rs)、[目录内建](../../src/builtins.rs)、[补全](../../src/interactive/completion.rs)、[终端](../../src/interactive/terminal.rs)。复用 [ConPTY 会话](../../tests/windows/interactive_v21.py) 和 [原生参数测试](../../tests/windows/interactive_v14.py)。默认编辑器和 `FSH_MODERN=all` 分别执行。

<a id="results"></a>

### 第一批验收 · 2026-12-30

Windows x64，提交 `282f05d`，`cargo build --release --locked -j 2`，本地 `flash-sh.exe` 为 4,403,200 字节，SHA-256 为 `880c628702d486e996ad67893b7bdb9a6a996d0059a938d351a124c29545018a`。五项均改为 `partial`。77 个入口中完整 20、部分 45、仅识别 9、拒绝 3。默认值不变，手工设置窗口尺寸的用户可用 `shopt -u checkwinsize` 保留设定。详见[迁移说明](../SHELL-OPTIONS.md#升级与迁移)。

| 项目 | 输入与观察结果 |
|---|---|
| S30 | 交互开启后输入 `./项目/` 成功，stderr 显示 `cd -- './项目/'`，PWD、OLDPWD 和 dirs 一致。同名命令优先，多参数返回 2。关闭后以及文件、`-c`、standby 中直接运行目录返回 126。 |
| S31 | `cd Documetns/文中/` 返回 0，stdout 打印 `Documents/中文/`。CDPATH、变量回退优先。Cats 和 Cuts 同时存在时 `cd Cots` 返回 1，stderr 提示歧义，保留工作目录和目录栈。另用临时目录拒绝列目录权限，`cd locked` 返回 1 并报 Permission denied，未进入 locker。 |
| S32 | `Documetns/报` 按 Tab 后原生程序收到单个参数 `Documents/报告 one.txt`。一次撤销恢复原文，现代菜单支持在 Cats、Cuts 中选择或 Esc 取消。仅开 cdspell 不纠正 Tab，反向也独立。 |
| S33 | 对照历史文本和 Python 收到的 argv，验证波浪号、两种 HOME 写法、带空格的中文路径、词中光标、未定义变量、尾部反斜杠和 `complete -f`。预览命令替换后取消，没有创建哨兵文件。 |
| S34 | 等待外部程序时缩放窗口，返回后 `LINES:COLUMNS` 依次为 `24:93`、关闭时 `8:9`、重开但重定向 stderr 时 `8:9`、恢复终端时 `26:108`。子 Shell 更新为 26 行，父 Shell 仍为 5。无终端时保留手工值和外部退出码 7。 |

[黑盒回归](../../tests/compat_regressions.rs) 随 `cargo test --locked -j 2 -- --test-threads=1` 通过 82 + 126 + 3 项。[Windows ConPTY](../../tests/windows/interactive_v22.py) 在默认与 `FSH_MODERN=all` 下通过 6 组。另通过 interactive_v14、v16、v21、interactive_session（100 次中断）、job_control（36 项）与 Git Bash semantics_v14 对照。

**边界**　多条路径匹配时拒绝自动跳转，Git Bash 可能选择其中一条。目录纠错跳过 UNC 和盘符相对路径。补全限 Windows 编辑器和简单前缀，完整引用组合留给 S35。窗口刷新限直接等待的外部程序。本轮未在 Unix 终端验证，也未执行发布验收。

<a id="second"></a>

## 第二批 · 候选、匹配、诊断与退出

- [x] **S35　`complete_fullquote`（默认开）**　以 `$HOME/报告 1`、含字面美元符号的文件名、单引号和反斜杠区分变量与真实文件名。测未引用、单双引号、光标中段、`compopt -o noquote` 和 S33 的组合。核对编辑文本、COMP_LINE 和最终 argv，防止重复转义和意外执行。
- [x] **S36　`force_fignore`（默认开）**　先实现冒号分隔的 `FIGNORE` 后缀过滤。用 `.o:.tmp` 覆盖有正常候选、只剩忽略项、无匹配、重复后缀及目录。仅剩忽略项时，开应过滤，关可恢复候选。单独测默认文件补全、`-f` 和回调结果，避免错误过滤自定义候选。
- [x] **S37　`globasciiranges`（默认开）**　在[模式匹配](../../src/pattern.rs)区分 ASCII 范围与区域排序。对 `[a-z]`、`[A-Z]`、否定集合、重音字符和字面连字符，在 C 与可用的非 C 区域下对照文件展开、case、双方括号和大小写开关。找不到能区分两种规则的区域时记录未验证。
- [x] **S38　`gnu_errfmt`（默认关）**　统一可定位的诊断前缀。先固定上表缺失命令，再测带空格和中文盘符路径的脚本、source、函数、语法错误、重定向和内建参数错误。比较文件名、真实行号、次数和状态。保留默认格式和外部程序原始 stderr。
- [x] **S39　`huponexit`（默认关）**　仅在交互式登录 Shell 正常退出时验证额外挂断通知。Unix 用 HUP trap 写标记，对照普通会话、运行及暂停作业、脱离的作业和 S28 的首次退出提醒。Windows 分开验证协作作业与原生进程。Job Object 收尾不能作为收到 HUP 的证据，独立哨兵必须存活。

**验证入口**　复用[语义差分](../../tests/conformance/semantics_v14.py)、[黑盒回归](../../tests/compat_regressions.rs)、[作业与哨兵](../../tests/windows/job_control.py)。涉及环境的用例记录文件系统、区域设置和宿主版本。

<a id="results2"></a>

### 第二批验收 · 2026-12-30

Windows x64，NTFS，系统区域 zh-CN，Git Bash 5.3.20。提交 `1f920fc`，`cargo build --release --locked -j 2`，本地 `flash-sh.exe` 为 4,410,880 字节，SHA-256 为 `9baa42896d6955c7cf9fbf77c32f0e5d7cc70725ecdb27d057555f09f82af0a9`。五项均为 `partial`，默认值保持不变。当前完整 20、部分 50、仅识别 4、拒绝 3，合计 77。详见[选项清单和迁移说明](../SHELL-OPTIONS.md#升级与迁移)。

| 项目 | 实测结果及边界 |
|---|---|
| S35 | 设置 `VAR=expanded`，补全 `cash$VAR one.txt`。默认传入字面文件名，关闭后传入 `cashexpanded one.txt`。对照编辑历史、COMP_LINE 和原生 argv，覆盖单双引号、显式转义、词中光标、direxpand 两态、fullquote 和 noquote。含命令替换外观的文件名未创建哨兵文件。关闭引用只放宽简单变量名。 |
| S36 | `FIGNORE=.o:.tmp::.o` 时默认补全和 `complete -f` 均只留下 mixed.txt。只剩 alone.o 时，开启保留原输入，关闭可补全，再开恢复。folder.tmp 目录、无匹配输入和回调结果 answer.o 均保留。 |
| S37 | C 和 en_US.UTF-8 下对照 Git Bash 的文件展开、case 和双方括号，覆盖两种大小写开关、否定集合和字面连字符。后者关闭范围限制后 `[a-z]` 匹配 B 和 é。C 下单个 `[!a-z]` 无法匹配两字节的 é。其余区域取决于宿主排序库。 |
| S38 | 缺失命令返回 127，stdout 为空，stderr 一条，打开后位置为 `:1:`。中文带空格路径的 source 和函数定义定位到第 3 行，重定向第 4 行，错误选项第 5 行，另一个源文件的语法错误第 2 行，最终返回 2。fsh 共 5 行诊断，Git Bash 共 7 行，后者对 cd 仍用 line 并附用法，语法错误另附源行。外部 stderr 原样保留。 |
| S39 | 交互登录会话开启后，首次 exit 提醒期间没有 HUP 标记，再次退出返回 17，运行和暂停的线程作业各写出一次标记。普通交互、非交互登录、关闭和 disown 均无标记。Windows 原生进程随 Job Object 清理，独立哨兵存活。原生清理不计作信号送达。 |

[黑盒回归](../../tests/compat_regressions.rs)随 `cargo test --locked -j 2 -- --test-threads=1` 通过 82 + 129 + 3 项。[ConPTY](../../tests/windows/interactive_v22.py) 默认与 `FSH_MODERN=all` 共 8 组通过。另通过 [Git Bash 语义对照](../../tests/conformance/semantics_v14.py)、[启动测试](../../tests/interactive/startup.py)、interactive_v14、v16、v21、interactive_session（100 次中断）和 job_control（36 项）。

**未验证**　本机没有 WSL 发行版。Linux 原生运行与暂停进程的 SIGHUP 标记测试已接入启动测试，Unix 排序与信号路径待 Linux CI 验证。本轮未执行正式发布验收。

<a id="third"></a>

## 第三批 · 依赖能力与兼容占位

- [x] **S40　`hostcomplete`（默认开）**　从临时 `HOSTFILE` 读取本地主机名和别名，覆盖注释、重复、切换文件、缺失文件、`user@` 和普通含 @ 文件名。关闭后不注入主机候选，其他文件与可编程补全仍可用。测试不发起网络请求。
- [x] **S41　`noexpand_translation`（默认关）**　先核对 `$"..."`、TEXTDOMAIN、TEXTDOMAINDIR 和 LC_MESSAGES。构造离线消息目录，译文含 `$name` 和空格。翻译命中时验证开启后按单引号语义保留字面量，关闭时对照双引号语义。无译文、C 区域、普通双引号各做反例。缺少翻译后端时先评估单文件体积和依赖。
- [x] **S42　`mailwarn`（默认关）**　用显式配置的临时 MAIL 或 MAILPATH 文件验证 MAILCHECK 周期、已读提醒和去重。区分新邮件与已访问事件，核对关闭、轮换、不可读和访问时间不更新的文件系统。用可控时间戳复现，避免常驻线程和空闲扫描。
- [x] **S43　`set -o nolog`（默认关）**　补齐状态兼容。将忽略路径改成可读写状态，对照 `set -o`、`set +o`、`shopt -qo`、`SHELLOPTS`、启动参数和子 Shell。上表应得到 1 → 0 → 1。切换前后 `history`、HISTFILE 和执行跟踪保持不变。帮助中明确它不提供隐私保护，单独统计状态验收。

<a id="results3"></a>

### 第三批验收 · 2026-12-30

Windows x64、NTFS、Git Bash 5.3.20。提交 `7b74b67`，`cargo build --release --locked -j 2`。本地 `flash-sh.exe` 为 4,424,704 字节，较第二批增加 13,824 字节，SHA-256 为 `73d5a67fa18fca36dc6d354fbc5442d6ee62b5dda1fba35a519c76fb681fdb66`。未增加 Cargo 依赖。程序版本及四项默认值保持不变。

[选项清单](../SHELL-OPTIONS.md)的 77 个入口中，完整 20、部分 54、仅识别 0、拒绝 3。部分支持中有 53 项可改变行为，另有 1 项只保存兼容状态。第四批的 40 项指起点清单，新增部分支持项的范围见[迁移说明](../SHELL-OPTIONS.md#升级与迁移)。

| 项目 | 输入与观察结果 |
|---|---|
| S40 | 临时 HOSTFILE 中重复别名只补全一次，IPv6 主机、`user@`、切换文件、注释和缺失文件均符合预期。关闭后 `notes@local.txt` 和注册补全仍有效。仅用本地文件，无 DNS 请求。 |
| S41 | 使用本地 UTF-8 MO 文件对照 Git Bash。变量 name 为“世界”时，默认输出“你好 世界”，开启后输出“你好 $name”。退出 0，stderr 为空。大、小端目录经脚本文件、`-c` 和 standby 验证，未命中、C 区域和损坏目录回退到双引号。复杂译文按字面保留，未创建命令替换标记文件。 |
| S42 | 两种编辑模式下用固定时间戳控制 MAIL、MAILPATH 的写入和访问。新邮件和已读提示各只出现一次，关闭后不提示已读。检查了 MAILCHECK 为 0、600、取消设置、时间戳不变、重复路径、缺失文件、独占锁拒绝读取和同名文件轮换。没有空闲轮询。 |
| S43 | Git Bash 与 fsh 的 `shopt -qo nolog` 均返回 1 → 0 → 1。检查了 `set -o`、`set +o`、SHELLOPTS、启动参数和子 Shell 隔离。切换前、中、后的命令在 history、HISTFILE 和 xtrace 中均可见。帮助明确说明无隐私保护。 |

[黑盒回归](../../tests/compat_regressions.rs)随 `cargo test --locked -j 2 -- --test-threads=1` 通过 82 + 131 + 3 项。[ConPTY](../../tests/windows/interactive_v22.py) 默认和 `FSH_MODERN=all` 共 14 组通过。另通过[语义对照](../../tests/conformance/semantics_v14.py)、启动测试、interactive_v14、v16、v21、100 次中断及 36 项作业控制测试。

**边界**　本轮未在 Linux 执行。未验证真实禁用访问时间更新的文件系统，以固定时间戳模拟。MO 仅支持单数消息及简单变量，不包含完整 gettext 运行时。正式发布验收仍待执行。

<a id="partial"></a>

## 第四批 · 40 个部分支持项的后续完善

下列项目按场景验收。通过范围、已修差异和未测平台见[第四批验收](#results4)。

- [x] **S44　错误传播**　`errexit`、`errtrace`、`nounset`、`execfail`。覆盖函数、条件、管道、命令替换、空数组和包装后的 exec。检查 trap 次数、退出码及后续文件是否产生。
- [x] **S45　调试与调用栈**　`functrace`、`extdebug`、`xtrace`。测试嵌套 source、递归、DEBUG 返回 2、RETURN、PS4 和跟踪描述符。检查调用位置、跳过范围和输出去向。
- [x] **S46　赋值与作用域**　`allexport`、`keyword`、`assoc_expand_once`、`localvar_inherit`、`localvar_unset`。覆盖数组、属性、nameref、同名局部变量、尾部赋值。用计数器确认下标求值次数，检查子进程环境和函数返回后的值。
- [x] **S47　解析与入口**　`noexec`、`onecmd`、`posix`、`expand_aliases`。测试复合命令、别名定义时机、here-doc、语法错误和模式切换。文件、标准输入和命令字符串分别检查消费范围与副作用。
- [x] **S48　文件与目录**　`noclobber`、`physical`、`cdable_vars`。覆盖普通文件、链接、目录联接、UNC、物理路径及 CDPATH 冲突。失败后验证原文件、目录栈和真实 cwd。
- [x] **S49　模式匹配**　`extglob`、`globstar`、`nocaseglob`、`nocasematch`。覆盖嵌套模式、隐藏目录、深层树、链接环、大小写敏感卷和 Unicode。与 S37 共用样例，验证匹配集合与终止条件。
- [x] **S50　交互编辑**　`emacs`、`vi`、`ignoreeof`、`promptvars`。测试切换键位、组合字符、重复操作、连续 EOF 计数与提示符展开。核对光标和下一次输入，避免提示符重复执行。
- [x] **S51　历史**　`history`、`histexpand`、`histverify`、`cmdhist`、`lithist`、`histappend`。测试三会话交错删除、截断、重复记录、验证取消、嵌套引号和 here-doc。重启重放并比较 argv，忽略的输入不落盘。
- [x] **S52　可编程补全**　`progcomp`、`progcomp_alias`、`no_empty_cmd_completion`。覆盖链式别名及环、带固定参数的路径、回调取消、空白行和管道后的命令位。比较 COMP_WORDS、索引、撤销后的草稿和真实参数。
- [x] **S53　作业控制**　`monitor`、`notify`、`checkjobs`。交叉检查 lastpipe、Ctrl+D、后台完成与前台中断同时发生时的通知和退出。验证已通知的状态仍可由 wait 获取，避免重复通知和重复消费。
- [x] **S54　行尾**　`strict_line_endings`。分别比较文件、read、命令替换和管道中的 LF、CRLF、裸 CR 和无末尾换行的字节。保留 sed 原地编辑约定，记录 Windows 与 Unix 的差别。

<a id="results4"></a>

### 第四批验收 · 2026-12-30

Windows x64、NTFS、Git Bash 5.3.20。提交 `81bcb75`，本地 Release 为 4,426,240 字节，SHA-256 为 `bfaaaef364179a5b95ec6178ba9740aad3044a887acf0ee18ebd81a704a744f2`。本批覆盖起点的 40 项。保留原有评级，77 个入口仍为完整 20、部分 54、仅识别 0、拒绝 3。开关默认值和程序版本不变。[迁移说明](../SHELL-OPTIONS.md#升级与迁移)列出会改变脚本结果的修改。

[脚本回归](../../tests/conformance/semantics_v22.py)中 S44–S47 与 Bash 分目录对照，比较状态、输出、诊断及文件。S48、S49、S54 按文件系统和字节约定断言。[交互回归](../../tests/windows/partial_v22.py)用 ConPTY 检查 S50–S53。两套已接入 CI。

| 项目 | 验收结果和边界 |
|---|---|
| S44 | 条件中的函数继续执行，开启 pipefail 后失败管道触发一次 ERR，失败命令替换内外各触发一次。空数组整体展开成功，读取缺失元素返回 127。包装 exec 可回退，开启 errexit 后退出 127，未写后续文件。 |
| S45 | 修复 source 继承 DEBUG 和 RETURN 调用行。两层 source 与递归函数的返回行依次为 1、2、3、3。extdebug 联动 E、T，DEBUG 回调返回 2 只退出当前函数或source 脚本。PS4 简单参数和嵌套前缀写入 fd 5，命令自身的 stderr 文件为空。未实现完整调试器和 PS4 命令替换。 |
| S46 | 修复继承 nameref 时误写外层目标。检查整数属性、数组副本、同名局部变量 unset、子进程环境和尾部赋值。关联数组下标计数在双方括号内开关均为 1，在 test 中关闭为 1、开启为 0。 |
| S47 | 文件、stdin、`-c` 的别名重定义、POSIX 切换、复合命令和 here-doc 通过。语法检查无副作用，缺少 fi 返回 2。与 Bash 相同，`-t` 在文件和 stdin 只执行首个输入单元，在 `-c` 执行整个字符串。 |
| S48 | 普通文件、硬链接和目录联接下的重定向均未覆盖原字节。物理目录解析、CDPATH 优先于同名目录和变量、失败后 PWD、OLDPWD、目录栈及落盘位置通过。创建文件符号链接缺权限。未提供受控共享，UNC 未测，可用 `FSH_TEST_UNC` 指定可写测试共享。 |
| S49 | 复用 S37 的 B、m、é，增加中文、嵌套扩展模式、隐藏目录和 36 层树。两种 globstar 遍历在目录联接环上均终止，匹配集合符合预期。本机目录不区分大小写，B 与 b 共存的分支待 Linux 验证。 |
| S50 | vi 连续删除后切回 Emacs，组合字符和中文保持完整。连续 EOF 计数被输入重置，阈值为 2 时第三次退出。提示符变量开、关、再开，三个主提示符各执行一次 PROMPT_COMMAND。 |
| S51 | 三会话共享 5 条上限的历史文件，交错删除、追加和截断，保留两条相同记录。重启后搜索回放嵌套引号、空参数和 here-doc，实参及字节一致。关闭历史和带前导空格的输入未落盘，取消验证无执行。 |
| S52 | 修复链式字面别名补全，遇环停止。含空格路径及固定中文参数的 COMP_WORDS、索引 4、撤销和最终 argv 通过。检查空白 Tab、管道后命令位和取消。异步模式下取消慢回调后下一行保持原样。 |
| S53 | lastpipe 在 monitor 开关下分别检查变量。前台中断返回 130，后台完成只通知一次，连续 wait -n 得到 37、127。活动作业使首次 Ctrl+D 列出作业，第二次退出，独立哨兵存活。 |
| S54 | LF、CRLF、末尾裸 CR 和无末尾换行逐字节通过。Windows 默认 read 与命令替换移除 CRLF 中的 CR，严格模式保留 CR。裸 CR 保留。文件和管道透传，sed -i 保留行尾。Unix 预期两种模式都保留 CR，待 Linux 验证。 |

**回归**　Rust 82 + 131 + 3 项通过。新增 ConPTY 默认与 `FSH_MODERN=all` 共 8 组在最终 Release 连续通过 4 轮。另通过 semantics_v14、启动测试、interactive_v14、v16、v21、v22、100 次中断和 36 项作业控制测试。文件模式严格对照 490 例中 481 例原始匹配、4 例规范化后匹配、3 例已知 Windows 权限差异、1 例 Windows CRLF 差异、1 例参考端缺少 jq。本机未执行 Linux 和正式发布验收。

<a id="release"></a>

## 第五批 · 回归与发布

- [x] **S55　按行为核对清单。** 延续 `s02_option_inventory_matches_both_startup_modes` 与 `s25_option_support`。为各项登记默认值、行为测试、平台和剩余差异。`help --support` 保持四种现有返回值。完整的 20 项继续跑回归。`privileged`、`restricted_shell` 保持明确拒绝，`login_shell` 由启动方式决定。
- [ ] **S56　复跑真实工作流。** Windows 和 Linux 分开记录。运行 `cargo test --locked -j 2 -- --test-threads=1`、[S29 离线工作流](../../tests/workflow_v15.rs) 和 [v2.0 验证集](ROADMAP-v2.0.md#verify)。保留空 PATH、单帧 standby、进程内与子进程两种执行方式。新差分与历史固定集分别计数。
- [x] **S57　复核性能与迁移。** 对照[既有预算](ROADMAP-v2.0.md#release)，单文件 ≤ 6 MiB，空闲工作集中位 ≤ 12 MiB，首屏中位 ≤ 30 ms，按键 P95 ≤ 5 ms。非交互中位耗时回退超过 5% 时同机复测。新增补全、邮件、区域与终端查询分别记录冷启动和空闲开销。说明默认开启项从无行为到生效的变化与关闭方式。

<a id="results5"></a>

### 第五批实测 · 2026-12-30

**结论**　S55 清单核对、S57 性能与迁移复核已完成。S56 仅 Windows 已验证。首屏和按键两项超预算，Linux 尚无本轮结果，暂不发布。V01–V03 仍以 [v2.1 原表](ROADMAP-v2.1.md#verify) 为准。

**S55**　[清单](../SHELL-OPTIONS.md)逐项列出启动默认值、可定位的测试函数、平台和剩余限制。77 项共完整 20、部分 54、仅识别 0、拒绝 3。保留 `help --support` 四种输出。完整项中 15 项用 `s55_full_behaviors` 比较开关前后输出、文件、描述符或状态。其余 5 项复用 hashall/checkhash、两种交互注释入口和 shift_verbose 的测试。拒绝特权与受限模式，验证登录与非登录时均不能用 shopt 改写 login_shell。

#### S56 · 两个平台分开记

| 验证 | Windows 11 x64，NTFS，Git Bash 5.3.20 | Linux |
|---|---|---|
| Rust 串行 | `cargo test --locked -j 2 -- --test-threads=1` 通过 82 单元、134 兼容、3 工作流，共 219 项 | 待跑 |
| [S29](../../tests/workflow_v15.rs) | 另跑 s29_offline_entry_points。空 PATH 下构建回退、中文 NUL 清单、CRLF 原地编辑，文件、`-c`、单帧 standby 各跑默认和 `FLASH_SH_NO_INPROC=1`，18 组均通过 | 待跑 |
| [固定集](../../tests/conformance/cases.txt) | 486/490。482 项原始匹配、4 项脚本路径归一后匹配。3 项 Windows 权限差异和 1 项 CRLF 差异与历史一致 | 待跑，历史 490/490 不计入本轮 |
| [新增对照](../../tests/conformance/semantics_v22.py) | S44–S47 共 29/29，另过目录、模式、行尾 3 组。未验证真实 UNC、文件符号链接和区分大小写的目录 | 待跑 |
| [v2.0 验证集](ROADMAP-v2.0.md#verify) | semantics_v14、启动、I/O、进程替换流式和清理、standby 均通过。手册 5 个短命令中 cd 帮助仅列 fsh 支持的参数 | 跨平台子集待跑 |
| Windows 终端与原生程序 | v14、v16、v21、v22、partial_v22、100 次中断、36 项作业控制通过。ConPTY 真实程序 8 例通过，含 Python 中断、Node、Git 分页、Vim、pwsh 和 CMD。native_v15 两种模式各核验 13 个工具来源 | Windows 专用 |

首次固定集 485/490，缺少参考端 jq。核对 jq 1.7.1 官方校验清单后，仅在复跑进程的 PATH 中加入独立目录，未更改系统 PATH。Unicode 回归首次误判首帧为重复绘制，屏幕缓冲区已更新时 ConPTY 输出可能仍在传输。[测试](../../tests/windows/unicode_console.py)改为先等待完整首帧，保留原断言，连续通过 15 次。未修改运行时代码。

**Linux 阻塞**　本机未安装 WSL 发行版。[CI](../../.github/workflows/ci.yml) 已在两个平台增加同一串行命令。提交 `889d2b1` 的 [Actions 运行](https://github.com/matrixheaven/fl-bash/actions/runs/52591579296) 因账户付款或支出额度限制未启动任何作业。恢复运行条件后需复跑 Linux，分别记录 Rust、S29、固定集、增量差分及 I/O 结果。

#### S57 · 性能与升级

[终端兼容性矩阵与独立终端评估](../TERMINAL-MATRIX.md)记录了恢复逐键宽度检查后的性能、缩放压力测试和光标异常恢复结果。

Ryzen 7 9850X3D、Windows 11 26300、PowerShell 7、Python 3.12.10、rustc 1.100.1，`cargo build --release --locked -j 2`。同机 2.0.0 发布包 SHA-256 为 `ea68edcb8c2165dcd3a636f9b83b80bb5eeafd62efb0d9a3fe230667430e4d9a`。候选与第四批相同，复核为 `bfaaaef364179a5b95ec6178ba9740aad3044a887acf0ee18ebd81a704a744f2`。

[默认 ConPTY 基准](../../bench/interactive_windows.py)每轮 21 次首屏、1,000 次按键、1,000 次 Win32 对照，空闲 60 秒。下表按原始耗时判定，未扣除宿主开销。

| 指标 | 2.0.0 | 候选首轮 | 候选复测 | 预算与结果 |
|---|---:|---:|---:|---|
| 文件 MiB | 4.18 | 4.22 | 4.22 | ≤ 6，通过 |
| 工作集中位 MiB | 4.67 | 4.66 | 4.62 | ≤ 12，通过 |
| 私有提交中位 MiB | 0.64 | 0.64 | 0.68 | 记录 |
| 空闲 CPU 增量 ms | 0 | 0 | 0 | 接近 0，通过 |
| 首屏中位 ms | 38.98 | 39.00 | 38.82 | ≤ 30，超标 |
| 按键 P95 ms | 15.56 | 15.56 | 15.57 | ≤ 5，超标 |
| Win32 回显 P95 ms | 15.57 | 15.56 | 15.57 | 同机对照 |

##### 2026-12-30 交互延迟复测

[同机样本](../compat/logs/s57-latency.json)中 `before` 为上表候选，`final` 为本轮 Release 构建（SHA-256 前缀 `cd5315ddaa871ed3`）。交互启动跳过不必要的窗口句柄查询、首次无提示钩子时的重复模式恢复和多余的宽度查询。行尾普通 ASCII 追加使用最近绘制的宽度，窗口变化事件触发重绘。撤销队列复用最旧的缓冲区，仍保留 48 步。

| 宿主与测量方式 | 首屏中位 ms，前 → 后 | 按键 P95 ms，前 → 后 | 优化后 Win32 对照 P95 ms |
|---|---:|---:|---:|
| 系统 ConPTY，原预算 | 36.71 → 38.18 | 16.055 → 16.047 | 16.052 |
| 独立 ConPTY 1.24.2607.10001 | 16.35 → 16.57 | 0.166 → 0.155 | 0.179 |

每版每宿主预热 3 次，首屏 21 次，按键与对照各 1,000 次。另按次交换先后顺序，每版预热 3 次后各测 63 次首屏，系统为 38.38 → 38.29 ms，独立版为 16.25 → 15.87 ms。首屏变化方向随轮次波动。系统宿主两项仍超预算。独立版两项在改动前后均达标，差距主要来自宿主。测量止于输出管道，不含终端绘制到显示器的时间。空闲 60 秒两种宿主下新版 fsh 的 CPU 增量均为 0 ms，工作集中位分别为 8.07 和 4.70 MiB。非交互三轮每组 51 次，最大回退 0.86%。

[分层诊断](../../bench/console_delivery_windows.py)在已启动的系统 ConPTY 内由观察进程启动 fsh，轮询屏幕字符，另在外部读取同一会话的输出。21 次启动、336 键，提示符出现在缓冲区的中位耗时从 10.18 降到 9.81 ms，按键到缓冲区 P95 从 0.264 降到 0.248 ms，同批按键至管道 P95 仍为 16.05 ms。观察进程会引入开销，这组数据只用于定位。

```powershell
python bench/interactive_windows.py target/release/flash-sh.exe --control-keys 1000 --json target/system.json
python bench/console_delivery_windows.py target/release/flash-sh.exe --json target/delivery.json
# $dll 指向可信的微软独立版 conpty.dll，保留配套的 x64/OpenConsole.exe
python bench/interactive_windows.py target/release/flash-sh.exe --conpty-dll $dll --control-keys 1000 --json target/standalone.json
```

独立版测试会响应宿主启动时的设备属性查询。该选项仅供基准使用，fsh 启动后沿用终端提供的宿主。Windows 通过 83 + 134 + 3 项 Rust 测试和 11 组交互脚本，覆盖窗口缩放、Unicode、100 次连续中断、36 项作业控制及终端交接。

##### 第五批原始非交互和功能对照

[非交互对照](../../bench/verify_baseline.py)每组预热 5 次、采样 51 次，三轮交替先后顺序。各轮中位数相对发布包的变化如下。最大回退 1.84%，未触发 5% 复测线。

| 工作负载 | 第一轮 | 第二轮 | 第三轮 |
|---|---:|---:|---:|
| `-c` | −1.08% | −0.72% | +1.11% |
| `-lc` | −0.55% | +1.33% | +1.47% |
| seq 与 grep 管道 | +1.06% | −1.19% | −0.93% |
| 外部 Python | +0.96% | +1.84% | +0.59% |
| standby | +1.19% | +1.06% | −5.51% |

[功能分项基准](../../bench/options_windows.py)轮换启动顺序，每种配置 18 个新进程，未清系统文件缓存。每格按对照组 → 功能组列出中位数。首次操作计至下一个提示符，包含终端回显。各组首次使用后空闲 60 秒，CPU 增量均为 0 ms，各 1 个线程，无残留子进程。另一次非配对预跑中补全组空闲 CPU 为 31.25 ms。不同进程的工作集有波动，不能据此推断节省内存。

| 场景 | 首屏 ms | 首次操作 ms | 空闲工作集 MiB | 私有提交 MiB | 句柄 |
|---|---:|---:|---:|---:|---:|
| HOSTFILE 补全关 → 开，Tab | 39.235 → 39.178 | 15.472 → 15.487 | 5.156 → 4.992 | 0.656 → 0.656 | 66 → 66 |
| 无邮箱 → 本地邮箱，每个提示符检查 | 38.973 → 38.950 | 15.493 → 15.484 | 5.133 → 5.000 | 0.625 → 0.629 | 66 → 66 |
| ASCII → en_US.UTF-8 区域范围匹配 | 39.138 → 39.341 | 15.482 → 15.493 | 5.137 → 5.117 | 0.637 → 0.641 | 66 → 67 |
| checkwinsize 关 → 开，cmd.exe 返回 | 39.227 → 39.010 | 30.984 → 31.005 | 5.410 → 5.398 | 0.664 → 0.672 | 69 → 69 |

[测量样本](../compat/logs/s57-windows.json)保留非交互轮次、首屏、回显和资源数据，省略本机二进制路径。完整本地报告在 `target/s57-{pair,old,interactive,repeat,options,paired-options}.json`。参见[默认开启项与关闭方法](../SHELL-OPTIONS.md#v22-默认开启项速查)，包括 checkwinsize、complete_fullquote、force_fignore、globasciiranges、hostcomplete。

**沿用 v2.1 的发布验收**　继续在 [V01–V03 原表](ROADMAP-v2.1.md#verify) 记录，避免两份清单分叉。冻结同一候选后验证三宿主真实中文输入、七种前台程序的 21 个组合、万条命令、八小时耐久及安装回退。文件变化后重新核对哈希。误执行、数据损坏、误杀、死锁、终端无法恢复或未解释的回归阻止推广。
