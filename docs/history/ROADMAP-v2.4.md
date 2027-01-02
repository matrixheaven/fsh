# fsh 路线图 v2.4 · 命令补全与按需扩展

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

> **前五批 S73–S93 已完成 · 2026-12-30 · 下一项 [S94](#verify)**。起点为 [fsh 2.3.0](ROADMAP-v2.3.md)，源码 `3c3a16f`。当前开发版支持静态规则、带说明的菜单、本地项目补全、[自定义规则与作者工具](../../completions/README.md)、离线查询和来源诊断，见[终端指南](../MODERN_TERMINAL.md#tab-和可编程补全)。[补全包 v1](../../completions/PACKAGES.md) 已实现。S94–S99 待验收。

**第一次使用就能补常用参数，想用更多命令时只装自己选的规则。** 安装 fsh 仍只需要一个程序。新增补全功能在启动、敲字、按 Tab 时都不下载内容，不扫描本机来推荐开发套件，也不把命令行、目录或历史发送出去。

[使用体验](#experience) · [一 引擎](#engine) · [二 内置规则与菜单](#builtin) · [三 项目数据](#dynamic) · [四 自定义](#local) · [五 GitHub 生态](#packages) · [六 验收](#verify)

<a id="experience"></a>

## 用户能得到什么

| 选择 | 具备的能力 | 成本与边界 |
|---|---|---|
| 只装 `fsh.exe` | 命令、路径、fsh 自身参数、全部 applet、10 个高频外部命令的静态规则 | 离线可用，额外规则文件 0 个。普通 Tab 仍可用 |
| Windows 默认交互界面 | 语法高亮、历史建议、带说明的分页菜单和宿主自动识别 | 默认 `highlight,suggest,menu,integration`。用 `FSH_MODERN=off` 恢复普通 Tab，保留补全规则 |
| 在项目中按 Tab | 从本地清单取脚本名，选择启用可信 Git 后查询本地分支 | 按上下文查询。没有工具或被禁用时仍可补静态参数 |
| 自己写一条规则 | 单个 JSON 文件，或继续用 `complete -W/-F` | 不用注册账号、发布包或改源码 |
| 另装一个命令或一组命令 | 从 GitHub 选择规则、看体积和来源、锁版本、可回滚 | 首批目录提供至少 40 个可选外部命令，可单独安装。扩展不安装对应软件 |

### 先用这些输入验收

竖线 `│` 表示光标。以下每例都检查屏幕、最终编辑文本及参数打印程序实际收到的 argv。

| 输入 | 期望结果 | 应防止的行为 |
|---|---|---|
| `git ch│` | 菜单列出 `checkout`、`cherry-pick` 等及简短说明 | 不因首批只到一个结果就改写命令 |
| `git -C "项目 A" checkout fe│` | 已启用的 Git 查询只取项目 A 的本地候选，分支和标签分组 | 不混入上一个工作区，不访问远程 |
| `git checkout -- src/│` | 切为文件路径 | 不再推荐分支 |
| `git push origin HEAD:fe│` | 只替换冒号后缀，使用本地已有的远程跟踪引用 | 不执行 `fetch`、`ls-remote` 或 `push` |
| `npm run build:│` | 从最近的 `package.json` 取 `build:dev` 等完整键名 | 不重复插入 `build:`，不显示脚本正文，不运行 npm |
| `cargo build --message-format=js│` | 只补等号右侧的值 | 不破坏左侧选项和后续参数 |
| `git status > "报│.txt"` | 补到 `报告 1.txt`，保留引号和后缀 | 不调用 Git 规则，不重复扩展名 |
| `kubectl get po│` | 未装时保留通用回退，装包后提供资源类型 | 不因 Tab 自动安装、查询集群或要求登录 |

### 从三个 Shell 取哪些设计

| 参考 | 在 fsh 中落地 |
|---|---|
| Fish 的[按需加载和条件补全](https://fishshell.com/docs/current/completions.html)、[说明与继承](https://fishshell.com/docs/current/cmds/complete.html) | 一条命令按需读一份规则。声明子命令、选项取值、何时允许文件补全。包装命令可继承规则 |
| Fish 的[手册生成](https://fishshell.com/docs/current/cmds/fish_update_completions.html) | 把用户提供的帮助文本变成可审核的草稿，始终低于手写规则 |
| Zsh 的[补全系统](https://zsh.sourceforge.io/Doc/Release/Completion-System.html) | 借鉴 `compinit` 索引、`compaudit` 来源检查、标签和样式。候选分组与匹配逻辑分离，能解释为何选中某条规则 |
| Bash 的[可编程补全](https://www.gnu.org/software/bash/manual/html_node/Programmable-Completion.html) | 保护 fsh 已实现的注册、回调、引用和回退行为。差异用实测记录 |

规则按 fsh 的数据格式独立编写。首版不解释 Fish/Zsh 脚本，不承诺直接运行整套 bash-completion。引入第三方内容前逐份核对许可、署名和再分发条件。

<a id="engine"></a>

## 第一批 · 先保证补对位置，且随时可以退回原行为

- [x] **S73 · P0　冻结 2.3 行为。** 记录版本、哈希、空 HOME、PATH、PATHEXT 与开关。当前 Windows 实测 `fsh --applets` 列 72 个入口，`compgen -A builtin` 列 62 个，跳过启动文件后 `complete -p` 为空。建立 `tests/completions/` 夹具，逐例保存输入、UTF-8 光标偏移、候选、替换范围、选定结果、argv 和禁止发生的副作用。普通 Tab 与菜单先各跑一遍。新增规则关闭时必须重现基线。
- [x] **S74 · P0　同一份上下文服务三个入口。** 在[现有分词器](../../src/interactive/completion/context.rs)之上保留原始字节区间，再为规则解析出命令、子命令、已用选项、待填值、位置参数和 `--`。普通 Tab、菜单、离线查询共用。`COMP_WORDS` 中单列的 `=`、`:` 和 `COMP_POINT` 的字节语义不变。覆盖短选项组合、`-Cdir`、`--key=value`、盘符、UNC、管道、赋值、续行、词中光标和未闭引号。遇到不确定的替换表达式只作字面处理。
- [x] **S75 · P0　明确优先级并提供关闭开关。** 按下方顺序为每一对相邻来源写同名冲突测试，含显式空结果、移除、同名函数、别名循环和大小写。提议 `FSH_COMPLETIONS=off` 仅关闭新增层，`static` 禁用新增动态查询，默认 `auto`。`shopt -u progcomp` 同时跳过注册及新增命令规则，保留普通路径与命令名查找。`FSH_MODERN=off` 只关增强界面。
- [x] **S76 · P0　复现一次补全，解释规则来源。** 在 [main.rs](../../src/main.rs) 多调用分发之后、初始化 Shell 之前加入 `fsh --completions`，保留 `fsh completions` 运行同名脚本的语义。`query --line 'git ch' --cursor 6 --json` 返回模式、替换字节区间、候选与来源。`explain git` 说明遮蔽、被拒原因、回退路径和规则版本。默认只用静态数据，允许指定离线夹具。独立进程不读取 rc，结果不包含父会话的函数和别名。会话内用 `complete -p` 核对注册。错误写 stderr，管道提前关闭不 panic。

### 第一批验收记录

Windows 基线为已安装的 fsh 2.3.0，SHA-256 为 `afcebb0717b8ece2c409b053f4e8bfde649fa770c934f4907701681fb80a1193`。每次使用独立临时 HOME，`PATH=%SystemRoot%\System32`，`PATHEXT=.COM;.EXE;.BAT;.CMD`，清空 BASH_ENV 和 ENV，启动参数为 `--noprofile --norc`。普通 Tab 和菜单分别用 `FSH_MODERN=off`、`menu`。基线和开发版均设置 `FSH_COMPLETIONS=off`，各通过 [10 个编辑案例](../../tests/completions/baseline.json) × 2 种界面。每例重置注册、启用 progcomp 和 progcomp_alias，再执行案例指定的设置。

- [Windows 回放](../../tests/windows/completion_v24.py) 用 `python tests/windows/completion_v24.py fsh.exe --baseline-only` 检查旧版。开发版去掉末尾开关，额外以真实参数打印程序检查规则路由、词中编辑、覆盖与回退。
- [离线检查](../../tests/completions/query.py) 用 `python tests/completions/query.py fsh.exe` 检查字节范围、上下文、来源冲突、禁用、继承、异常输入与断管。CI 在 Linux 和 Windows 执行离线检查，Windows 另跑 ConPTY。
- 第一批以少量静态规则验证路由。用户、已安装和生成来源目前由显式离线夹具模拟，交互不会扫描这些目录。第二批覆盖见下。

### 选择顺序与回退

1. 沿用[原有入口](../../src/interactive/completion.rs)的空行保护、重定向和 `read -e` 边界。命令位置仍查实际可调用的名字，安装规则不会让不存在的程序出现在命令名列表里。
2. 先运行[现有可编程补全](../../src/interactive/programmable.rs)选择逻辑，包括 `-E/-I`、显式命令、简单别名继承和 `-D`。明确返回空时停止。指定 `-o default/bashdefault` 且为空时走原有通用回退，跳过新增层。`complete -p/-r` 继续只管理显式注册。
3. 无显式规则时，从 **用户手写 → 用户选定的已安装包 → 内置 → 本机生成** 取第一份适用规则。默认整份替换，不拼接碰巧同名的参数。只有显式声明的继承才合并，检查环与深度。支持禁用某个来源后回落，以及为单条命令禁用全部新增层。
4. 无规则、失败、主动不给候选、允许文件回退四种结果分开处理。失败回到安全的通用补全，`cd` 仍只查目录。`progcomp_alias` 打开时简单别名可继承规则，先尝试别名自己的规则，再带固定参数解析原命令。函数遮蔽、`git.exe`、`npm.cmd`、绝对路径、`env KEY=v cmd` 与外部优先的 `jq` 都要和实际命令分发对齐。

<a id="builtin"></a>

## 第二批 · 单文件里的规则和菜单

- [x] **S77 · P0　建立一份规则源。** 新增可读的规则目录、v1 格式说明与校验器。静态数据按命令编索引，构建期校验并去重字符串，运行时按需解码。仓库保留生成输入和确定性校验，`cargo build --locked` 不联网取规则，不额外要求 Node、Python 或 Git。记录索引、规则、解码器各自的体积。用同一组测试比较 JSON、内置形式和独立包输出。
- [x] **S78 · P1　覆盖 fsh 和 applet。** 以 [applets::names()](../../tools/src/applets/mod.rs) 与实际构建输出交叉核对，当前目标 72/72。列出每个入口真实支持的参数、值、路径策略及负例。检查 `gzip/gunzip`、`grep/egrep/fgrep`、`nproc --ignore=`、`envsubst -v` 和无选项命令。逐入口检查，另报共享规则数。不虚构选项。验证 `FLASH_SH_NO_APPLETS`、`FLASH_SH_JQ=builtin`。单列 `fsh` 自身、`cd`、`help`、`set`、`shopt`、`complete` 等 Shell 内建覆盖，禁止混入外部命令分母。
- [x] **S79 · P1　10 个高频外部命令随程序提供。** 首批选 `git`、`gh`、`node`、`npm`、`pnpm`、`python`、`pip`、`uv`、`cargo`、`winget`。每个记录参考工具版本、支持到哪一层、未覆盖项和维护者。优先补常用子命令、互斥选项、可重复选项、枚举值和文件位置。单条规则至少有正常、错误位置、停止补选项与回退用例。每个工具按真实语法验收，只有命令名或通用路径不计数。
- [x] **S80 · P0　让菜单解释候选，不影响输入。** 在 `label/insert` 外增加类别、说明、来源、稳定标识和替换范围。按上下文区分子命令、选项、值、分支、路径。优先精确前缀，再按组稳定排序。可选弱匹配仅在无前缀结果时展示，拼写建议需确认。保留 `nosort`、`nospace`、`filenames` 和原有引用路径。普通 Tab 保留紧凑输出，菜单按列宽先收起说明，再裁切显示名，插入值不截断。

菜单示意，说明可用中文或英文，缺少翻译时回退到已有文本。Tab 或方向键切换，PgUp/PgDn 翻页，Esc 保留原文，首次 Enter 只接受候选，下一次才提交。插入可一次撤销。

```text
fsh> git ch
  子命令
  › checkout      切换分支或恢复路径
    cherry-pick   应用选定的提交
```

保留现有普通列表 40 项、菜单 256 项的显示上限。超过上限提示继续输入缩小范围。先在完整有效集合上判断唯一性和公共前缀，结果被截断或尚未到齐时不得据此自动插入。高亮、说明、来源标签永远不能进入 argv。

### 第二批验收记录

[规则源、v1 字段、版本与边界](../../completions/README.md) · [逐入口测试](../../tests/completions/catalog.py) · [确定性校验](../../tests/completions/packed.py)

| 类别 | 入口 | 独立规则 | 核对内容 |
|---|---:|---:|---|
| applet | 72/72 | 65 | Rust 名单与实际 `--applets` 输出。无选项入口检查不虚构开关和路径策略 |
| fsh 与 Shell | 7 | 6 | fsh、flash-sh、cd、help、set、shopt、complete |
| 外部命令 | 10/10 | 10 | 常用子命令、参数位置、枚举、互斥、重复和文件回退。各工具覆盖深度不同 |

Windows MSVC x64 Release 单文件 **4,589,056 字节**，比 2.3 增加 70,144 字节。命令索引 356 字节，规则体 16,309 字节，共享字符串池 8,545 字节。MSVC 链接映射按相邻符号地址估计，解码相关的 token、decode、offset 合计约 614 字节，包含它们在内的 catalog 函数组约 8,902 字节。该估算包含符号间填充，不重复计入共享 JSON 解析器。用 `cargo rustc --release --locked -- -C link-arg=/MAP:target/completions.map` 复测。

三种形式逐命令比较，独立文件可直接用 `--file` 预览。Windows ConPTY 复测菜单说明、按键选择、Esc 取消、一次撤销、13 列截断后完整插入以及两种列表上限。保持已有命令名纠错，未增加参数模糊匹配。分支类别和本地查询见 [S83](#dynamic)。

<a id="dynamic"></a>

## 第三批 · 在真实项目里补分支、脚本和目标

- [x] **S81 · P0　先让慢查询可取消。** 复用[菜单会话](../../src/interactive/modern.rs)的代次和唤醒机制。每会话同时最多 1 个补全任务，另留 1 个最新请求。普通 Tab 先用静态和缓存，冷查询放后台，下一次 Tab 取结果，不主动改写输入。菜单可原位补充结果，按候选标识保持用户选择。输入、移光标、Esc、Ctrl+C、退出、切换目录或规则变化即取消。已有输入、选区和撤销栈不受迟到结果影响。
- [x] **S82 · P1　优先直接读项目数据。** `npm run`、`pnpm run` 只取指定目录或最近项目 `package.json` 的 `scripts` 键。`cargo run --bin`、`cargo test --test` 首先支持清单中明确声明的目标，列出自动发现和工作区支持边界。允许中文、空格和冒号。限制向上搜索在项目边界内，最多 8 层、单文件 1 MiB。格式错误、重复键、超限、无权限、网络共享、重解析点均有无副作用的退路。不得启动包管理器、构建脚本或解析执行脚本值。
- [x] **S83 · P1　Git 使用本地数据。** 支持 `switch`、`checkout`、`branch`、`push`、`restore` 的常用位置，区分分支、标签、远程名和路径。仅当用户以 `fsh --completions provider enable git --exe <绝对路径>` 指定可信 Git 后，方可用内置固定参数查询本地引用和远程名。支持 `provider disable git`。固定工作目录，禁分页、提示、可选锁和延迟拉取，不拼接用户输入给 Shell。目录、程序或配置无法满足离线限制时只给静态候选。测试普通仓库、worktree、空仓库、分离 HEAD、同名分支与标签、`-C`、切换仓库和伪装的同名程序。提示符 Git 状态开关独立。
- [x] **S84 · P0　控制资源并证明没有残留。** 每次外部查询初始上限 300 ms、输出合计 64 KiB，超时或取消回收整棵查询进程树，不能影响用户作业。慢磁盘调用可迟返，不得因超时反复创建线程。缓存按命令与参数上下文、规范化 cwd、项目根、工具身份、相关开关及规则版本区分。清单变动立即失效，Git 结果最长 2 秒，错误短暂缓存，内存 LRU 初始限 1 MiB。项目结果只在内存中保留。用慢工具、超量输出、子孙占管和连续按键验证输入响应、取消、空闲 CPU 与资源回收。

新增动态查询只在明确的补全请求后发生。内置提供者只与固定的命令及参数位置绑定。下载的数据不能改变程序、参数模板、读取路径或触发条件。第三方命令需要任意代码时，由用户自行审阅并显式注册本地 `complete -F`。该接口仍具有用户进程权限。

### 第三批验收记录

[使用方法](../MODERN_TERMINAL.md#在项目中补全) · [项目查询与进程树测试](../../tests/completions/project.py) · [真实按键与 argv](../../tests/windows/project_v24.py)

- 普通 Tab 冷查询只预热，下一次 Tab 校验并接受缓存结果。菜单中的项目候选始终由 Enter 确认，再按 Tab 刷新时根据候选标识保持选择。默认诊断仍只查询静态规则，`query --project` 可显式预览项目数据。
- 清单缓存按内容摘要校验。npm 和 pnpm 只取脚本键。Cargo 只取当前或指定清单中显式命名的 `[[bin]]` 和 `[[test]]`，不扫描源码或遍历工作区成员。Git 默认关闭，程序更新需重新启用。Git 结果最多保留 2 秒，查询或解析错误缓存 400 毫秒。
- Windows MSVC x64 本地运行 `cargo test --locked -j 2 -- --test-threads=1`，229 项通过。Release **4,727,808 字节**，比 2.3 增加 208,896 字节。普通和菜单模式下，连续取消后句柄增量均为 0，随后 800 毫秒窗口内测得进程 CPU 时间均为 0 毫秒。这是资源回收抽查，完整性能基准见 S98。
- Windows ConPTY 验证同长度清单改写、菜单重排、真实 Git 查询和参数打印器、撤销、切换提供者和独立哨兵。原有交互、Unicode 和四组各 20 轮缩放回归通过。Linux 的命令行测试与 Windows 的按键测试分别接入 CI。

<a id="local"></a>

## 第四批 · 不发包也能给自己的工具加补全

- [x] **S85 · P1　一个文件即可使用。** 约定 `~/.fsh/completions/<命令>.json` 放手写规则。按规范化命令名定点读取并校验，不递归扫描 HOME。手改后下一次相关 Tab 检查变更，解析失败标明文件、位置和原因。已有会话保留最后一次有效内容，首次失败回退。删除文件即撤销覆盖。`--norc` 跳过手写、托管、生成层和用户启用的提供者，保持纯内置基线。项目目录中的同名文件不自动加载。
- [x] **S86 · P0　发布 v1 格式和作者工具。** `init` 生成模板，`validate` 做结构和语义校验，`test` 运行随附的纯数据用例，`query --file` 预览。v1 支持子命令树、选项名称和别名、取值类型、互斥与重复、位置参数、有限条件、路径策略、说明和显式继承。见下例。拒绝未知字段、重复键、保留文件名、越界长度、循环继承和不兼容版本。数据不能提供命令字符串、函数、代码、网络地址作为查询源或原样免引用插入。描述与候选拒绝控制符和终端转义，按[统一引用规则](../../src/interactive/completion/files.rs)插入。
- [x] **S87 · P1　生成草稿，保留手工编辑。** `generate mytool --from-help help.txt` 或 `--from-man manual.txt` 仅解析用户提供的文本，输出至 stdout 供检查，`--save` 才写低优先级的 `~/.fsh/completions-generated/`。识别常见长短选项、枚举、帮助说明和换行，去掉终端样式。歧义处给出警告，保留输入指纹和生成器版本。拒绝覆盖手写文件。测试中英文、CRLF、过期帮助、意外截断及没有安装原工具的机器。
- [x] **S88 · P1　让原有脚本继续工作。** 以 [v1.4 回归](../../tests/windows/interactive_v14.py)、[别名回归](../../tests/windows/interactive_v21.py)和[选项回归](../../tests/windows/interactive_v22.py)覆盖 `compgen -V`、`compopt`、`COMPREPLY`、`-W` 字面量、空结果、`FIGNORE`、`hostcomplete`、`dirspell`、`direxpand`、`complete_fullquote`。给 Bash 用户列出已实测的可迁移片段和差异，单列 `complete -C`、自定义 `COMP_WORDBREAKS` 等缺口，不隐式执行下载脚本。

### 最小作者示例

将以下内容保存为 `~/.fsh/completions/ship.json`。文件名与 `command` 必须匹配。用 `ship deploy --region=e│` 验收，结果应为 `ship deploy --region=eu`，保留一个等号。`ship status --r│` 不推荐 `--region`。

```json
{
  "schema": 1,
  "command": "ship",
  "subcommands": [
    {
      "name": "deploy",
      "description": "部署到指定区域",
      "options": [
        { "names": ["--region"], "values": ["eu", "us"], "repeatable": false }
      ],
      "files": "never"
    },
    { "name": "status", "description": "查看状态", "files": "never" }
  ]
}
```

```bash
# validate 与 query 均不执行 ship
fsh --completions validate ~/.fsh/completions/ship.json
fsh --completions query --file ~/.fsh/completions/ship.json --line 'ship deploy --region=e' --json

# 2.3 已支持的临时写法，在交互会话中生效
complete -W 'deploy status' ship
complete -r ship
```

### 第四批验收记录

[作者指南](../../completions/README.md) · [离线作者回归](../../tests/completions/author.py) · [Windows 真实按键和 argv](../../tests/windows/author_v24.py) · [Bash 迁移说明](../MODERN_TERMINAL.md#给-bash-补全脚本作者)

- 2026-12-30，Windows x64 MSVC。串行 Rust 229 项通过，Release 下 14 组 Python 回归通过，包括普通 Tab 和菜单、离线作者工具、89 个内置入口、项目补全、v1.4/v1.6/v2.1/v2.2 交互、80 轮缩放及 Unicode。另跑 v2.2 语义对照 29 例。当前环境跳过文件符号链接和 UNC，保留硬链接和目录联接。
- 手写与生成层按同名文件读取。每会话保留最近 16 份有效原文，每份最多 64 KiB。继承局限在同一个文件，生成器不执行目标程序，两个保存入口均拒绝覆盖。已验证首次错误回退、同长度改写、改坏后保留、删除撤销、显式注册和 `--norc`。
- 本机 Release 单文件 4,759,552 字节，SHA-256 `fe3a3ee92575d20f89866b89b40a5d1f999a42b6167d3e6b74495ab24c7b2092`，比 2.3 基线增加 235 KiB。Linux 离线测试和 Windows 真机交互入口已接入 CI。完整性能矩阵留在 S98。

<a id="packages"></a>

## 第五批 · GitHub 上按需选装，断网照常用

[包管理指南与协议](../../completions/PACKAGES.md) · [签名与撤销测试](../../src/interactive/completion/packages/tests.rs) · [跨平台事务测试](../../tests/completions/packages.py)

Windows 本地通过 231 项 Rust 测试及 15 组 Release 回归，包括普通 Tab、菜单、禁用、--norc 和 80 次缩放。程序 4,867,072 字节。独立本地规则库 6 组 40 包共 64,443 字节，167 条静态用例通过，未逐项核验工具版本。测试专用签名覆盖整组失败、缓存复用、模拟个人来源迁入目录、同序冲突和持续撤销。主仓库 02079c5 两平台 CI 与独立规则库 7761f3e 离线 CI 均通过。

2026-12-30 已发布 [catalog-1](https://github.com/matrixheaven/fsh-completions/releases/tag/catalog-1)。GitHub 42 个资产共 84,530 字节，逐个比对 SHA-256 和长度。正式公钥构建在空 PATH、独立 HOME 首次同步目录（19,959 字节）和签名（128 字节）用时 6,335 ms，单包安装 kubectl 1.2.0（2,583 字节）用时 1,496 ms。重复安装跳过下载，另一个 HOME 离线恢复后 `kubectl get --ou` 仍返回 `--output`。文件来源迁入官方目录需要显式 `--switch-source`。独立第三方作者发布尚未实测。

**分发单位定为一条命令的规则包。** 官方目录由[独立模板仓库](https://github.com/matrixheaven/fsh-completions)发布。主仓库只保留协议、内置规则、测试夹具和信任配置。目录、扩展包、完整源码和仓库历史不打进 `fsh.exe`。不要求安装 Git、GitHub CLI 或登录账号。以下流程以 `kubectl` 为例。

```bash
# 使用带正式公钥的开发构建。只有显式刷新和下载会联网
fsh --completions list
fsh --completions catalog refresh
fsh --completions search kube
fsh --completions info kubectl
fsh --completions install kubectl@1.2.0 --dry-run
fsh --completions install kubectl@1.2.0

# 组名可以一次选择多个包。预览不会下载或安装
fsh --completions install @containers --dry-run
fsh --completions explain kubectl
fsh --completions disable kubectl
fsh --completions enable kubectl
fsh --completions update kubectl --dry-run
fsh --completions update kubectl
fsh --completions rollback kubectl
fsh --completions remove kubectl
```

### 让用户知道自己选了什么

- `search` 按命令、用途和分组匹配。列表区分随程序提供、可下载、已装、已禁用、被覆盖和版本不兼容。`info` 给出支持的参数示例、未支持的场景、当前版本、来源链接和文件大小。未安装命令按 Tab 时不插入安装广告。
- `install kubectl` 只请求这一个包。首次没有目录时提示先同步，绝不顺带下载整组。`install @containers --exclude kind,kustomize` 只选择剩下四个工具。已装同版本同摘要时跳过下载。已安装的相同命令若要换来源，必须单独确认。
- `disable kubectl` 让该命令回到 2.3 的补全行为，保留文件。`remove kubectl` 移除托管版本并释放无引用的数据。用户手写和显式注册的规则始终保留。两种操作都能在断网时完成。
- 不使用在线管理器时，可以从 GitHub Releases 手动下载单个 JSON，经独立校验后离线导入。团队可共享已锁定的规则和离线包，克隆项目不会触发安装。

### 首批目录目标

| 分组 | 可独立安装的命令 |
|---|---|
| `@containers` | docker、podman、kubectl、helm、kustomize、kind |
| `@web` | yarn、bun、deno、npx、vite、tsc |
| `@python` | pipx、poetry、conda、pytest、ruff |
| `@build` | rustc、rustup、go、cmake、ninja、make、dotnet、mvn、gradle |
| `@windows` | pwsh、wsl、scoop、choco、wt、code |
| `@tools` | rg、fd、bat、fzf、ssh、rsync、terraform、ansible |

10 个内置加 40 个可选，首批共 **50 个不同外部命令**。这是交付目标，未安装、未适配和已验证数量分开报。组只展开为固定清单，不隐含其他依赖。允许跳过成员，重复选择去重。后续可独立扩展 AI CLI、云工具及语言工具链，不影响主程序发版。

- [x] **S89 · P0　先定发布与信任边界。** 每个版本使用 GitHub Release 的单文件 UTF-8 JSON 资产，含清单、规则、声明式测试及许可信息，不解压、不运行安装钩子。目录列包 ID、命令、版本、格式、最低 fsh 版本、适用工具版本、平台、字节数、SHA-256、作者、许可、来源提交与资产定位。[GitHub 资产元数据](https://docs.github.com/en/rest/releases/assets)可辅助核对。以随程序分发的公钥和成熟验签实现验证官方目录，目录带序号、签发和失效日期，拒绝降级和过期更新，定义密钥轮换和撤销演练。签名失败时保持本机已验证版本，不能把同源下载的散列值当作独立信任依据。
- [x] **S90 · P1　目录与包分开下载。** `list/search/info` 只读本地，空目录提示 `catalog refresh`，不自动刷新。同步只取目录与签名，支持条件请求与本地快照。`--dry-run` 从本地目录显示将安装、替换、跳过的命令、来源、许可、下载量和磁盘增量，不取包。安装默认选兼容的稳定版本。明确指定的版本不存在就报错。组安装逐项展示，一次确认。仅显式联网操作可启动可信系统下载器，固定 HTTPS、校验重定向目标、限时限量，不继承项目目录下载配置。无下载器、限流或代理不可用时给出离线入口，不影响 Tab。
- [x] **S91 · P0　安装、更新、回退必须可恢复。** `~/.fsh/completions-store/` 独立存放按内容摘要命名的不可变数据、命令索引和锁文件。只允许规范化包 ID，防止路径越界、链接跳转与大小写冲突。压缩或分块传输同样按最终数据限量。目录限 2 MiB，单包限 512 KiB，嵌套限 16 层。先在同卷暂存，验证长度、摘要、格式、平台、版本、测试和冲突，再持写锁原子切换整组索引。两个会话只看见完整的旧版或新版。不在后台自动更新。指定版本只决定本次安装，`pin kubectl` 后批量和单独更新均跳过，`unpin` 恢复。默认保留上一版，`prune --dry-run` 先报可收回空间。更新不覆盖手写规则，不改 PATH、rc 或主程序。卸载一个包不移除其他命令。
- [x] **S92 · P1　支持社区来源和离线迁移。** 官方目录之外允许 `install github:owner/repo/ship@1.0.0 --sha256 <独立核对的摘要>`，约定标签 `ship-v1.0.0` 与资产 `ship.json`。固定仓库、版本和摘要，不跟踪分支、不接受任意 URL，第三方来源显式显示且不参与自动换源。`install --file` 同样校验。自写文件可直接按 S85 使用。`export --lock` 记录包、来源、摘要、版本与启用状态，`export --bundle` 携带数据文件。`restore --offline` 必须仅凭本地受信锁和文件完成，缺包不联网。导出不含绝对用户路径、历史、凭据或手写文件。
- [x] **S93 · P1　开放作者贡献。** 提供模板仓库、v1 规范、样例 PR 和维护者指南。作者可先在个人 GitHub Release 发布，再申请进入目录。CI 用离线夹具校验重复命令、选项位置、最小 fsh 版本、体积、许可、描述和回退。贡献者提交的数据不触发工具执行。审核通过后从固定提交构建、签发目录并记录变更。记录包的停更、替代、撤回和申诉流程。已知撤销的摘要停止加载，回落到内置规则，显示原因。至少完成一次从个人包到目录包的兼容迁移，切换来源需用户选择。

### 故障时用户看到什么

| 情况 | 处理与验收 |
|---|---|
| GitHub 无法访问、限流或本机离线 | 已装包可用。提示上次成功同步时间和离线导入命令，退出状态非零 |
| 下载中断、磁盘满、进程被关、另一窗口在更新 | 旧索引仍能加载。重试清理本次暂存，保留用户文件 |
| 两个包声明同一命令，或手写规则已覆盖 | 展示当前提供者和冲突，未选择不替换。`explain` 能追溯每层 |
| 下载内容损坏、目录签名错误、规则超限 | 安装失败，拒绝激活。缓存损坏时只隔离对应包，普通输入继续工作 |
| 系统回退到较旧的 fsh | 跳过不兼容格式，保留包文件和锁，允许切回兼容版本 |

<a id="verify"></a>

## 第六批 · 从验收数据决定能否交付

- [ ] **S94 · P0　验证平台和启动方式。** [常规交互](../../tests/windows/interactive_session.py)、[菜单](../../tests/windows/interactive_v16.py)、[真实参数](../../tests/windows/argv_v15.rs)、[启动](../../tests/interactive/startup.py)与 [Rust 黑盒](../../tests/compat_regressions.rs)分别加测。隔离 HOME，比较关闭、纯内置、10 包、40 包、500 个合成包。脚本、`-c`、`--standby`、`--inspect`、`--check=read-only`、`--nolineediting` 以及没有触发补全的交互启动，不得因新增层扫描规则库、创建目录、运行提供者或联网。`--doctor --json` 保持格式。Linux 跑同一规则解析、查询、离线包与错误码夹具。Windows 另跑真实按键。当前[行编辑器](../../src/interactive/mod.rs)仅 Windows 启用，Unix 交互 Tab 单独立项。
- [ ] **S95 · P0　把重影和误选列为阻断项。** 扩展[缩放压力测试](../../tests/windows/resize_stress.py)、[Unicode 测试](../../tests/windows/unicode_console.py)及[经典控制台](../../tests/windows/classic_console.py)。窄至 12 列、宽窄反复、菜单跨页时切宽、异步结果到达时退格、后台通知、中文 IME 提交、组合字符、家庭 Emoji、无色和长说明。核对上下行哨兵、光标、清屏、撤销、实际 argv。保留每键尺寸与光标校验，尺寸查询失败时使布局失效。系统与独立 ConPTY 各 3 轮 × 80 次。Windows Terminal、VS Code 与经典控制台的真实输入另记。
- [ ] **S96 · P0　完整跑一遍扩展生命周期。** 固定本地目录、签名与测试包，在无外网的 CI 跑首次安装、换源冲突、重复安装、组内失败、升级、降级、撤销、断电恢复、并发读写、锁定、回滚、卸载和离线恢复。参考[安装器隔离测试](../../tests/windows/install_v20.py)。在干净环境另做一次真实 GitHub 下载，记录实际请求、包版本、字节、耗时和结果，不把网络抖动引入普通 PR 验收。关闭网络后重启复验。
- [ ] **S97 · P1　逐项验证覆盖。** CI 输出命令级清单，区分内置、已装、目录可用、仅文件回退和未支持。每条写明规则来源、测试名、适配工具版本、已知差异。静态和动态分列，实际执行测试只用隔离的已知工具与参数打印器。首批要求全部 applet 入口、10 个内置外部命令、40 个可选外部命令均有可复跑的正反例。邀请首次使用者按文档试用，从空 HOME 完成自定义、安装、定位冲突和恢复。
- [ ] **S98 · P0　单独测补全延迟。** 在[交互基准](../../bench/interactive_windows.py)之外增加补全基准。记录引擎计算、Tab 到首批候选可见、动态结果刷新、按键响应和取消回收，区分冷读、缓存命中、空结果与失败。空库和满库用同一二进制，2.3 对照同机交错三轮。每轮首屏 21 次、普通键和静态查询各 1,000 次、动态查询 100 次、空闲 60 秒。保存提交、工具链、二进制哈希、规则集、终端宿主、样本与 P50/P95/P99。
- [ ] **S99 · P0　发布前给用户一条可验证的退路。** 更新中英文说明、选项表、作者指南、包目录、兼容矩阵、第三方许可与[安全说明](../../SECURITY.md)。在同一个候选上运行锁定构建、串行 Rust 测试、2.3 工作流、历史差分与新增补全集，保留[既有发布要求](ROADMAP-v2.1.md#verify)。验收升级、旧配置、禁用、回退和卸载，记录仍需手工验证的宿主。发布说明分别标明引擎版本、规则格式版本和目录快照。

### 性能预算

| 项目 | 验收口径 |
|---|---|
| 单文件 | Windows MSVC x64 对照 2.3 的 4,518,912 字节，**总增量 ≤ 512 KiB**，即最多 5,043,200 字节，同时保留 6 MiB 总上限。包含规则引擎、内置数据、验签和管理接口。另列目录、已选包与上一版占用 |
| 冷启动和空闲 | 首屏中位增量 ≤ 1 ms，绝对目标 ≤ 30 ms。空闲工作集中位 ≤ 12 MiB，60 秒 CPU 增量接近 0。未触发 Tab 时新增长驻线程为 0 |
| 普通键和静态候选 | 端到端按键 P95 ≤ 5 ms。内存中静态规则匹配 P95 ≤ 5 ms。另报首次触盘和 Tab 到可见结果，不能把引擎耗时当整屏耗时 |
| 动态请求 | 本地热缓存 P95 ≤ 5 ms。小型本地项目冷查询到首批动态结果 P95 目标 ≤ 150 ms。外部查询 300 ms 超时。取消后下一次绘制不含旧结果，受控查询进程树 1 秒内清零 |
| 非交互 | `-c`、`-lc`、外部程序、管道与 standby 分开比较，中位回退超过 5% 时同机复测并定位。无可用网络或下载器也要通过 |

[2.3 的首轮数据](ROADMAP-v2.3.md)中，系统 ConPTY 首屏 38.45 ms、按键 P95 16.05 ms，独立版分别为 16.08 ms、0.17 ms。前两项已有超预算记录。按[宿主矩阵](../TERMINAL-MATRIX.md)分开报告，绝对值和增量分别判定。若体积超标，先压缩共享数据、拆分低频扩展，再评估下载器和验签实现。未达目标就标明差距，不能靠关闭验证、减少正确性检查或改变覆盖分母通过。

### 交付顺序

| 检查点 | 可以试用什么 | 进入下一阶段的条件 |
|---|---|---|
| S73–S80 | 离线静态补全和带说明的菜单 | 补全位置、原有回调、体积增量和缩放回归通过 |
| S81–S88 | 项目数据、手写规则、帮助文本生成 | 慢任务可取消，用户规则可替换、可撤销，离线测试通过 |
| S89–S93 | 官方目录、个人包、分组安装、导出回退 | 先完成可信目录和本地事务，再开放真实下载。至少一个独立作者能按指南发布 |
| S94–S99 | 可复核的候选版本与覆盖清单 | Windows 与 Linux、自动与人工、达标与未达标分别记录。不以勾选任务代替发布验收 |
