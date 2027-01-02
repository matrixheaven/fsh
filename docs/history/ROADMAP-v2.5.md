# Roadmap 2.5 · 补全生态与智能交互

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

**前五批及 S120–S122 的本地实现和演练已完成。** [查看验收记录](COMPLETION-v2.5.md#extensions)。[正式目录 catalog-2](https://github.com/matrixheaven/fsh-completions/releases/tag/catalog-2) 已签发 17 组共 200 包。S123 仍待独立贡献者完成模板提交到离线安装的验收。S124–S127 尚未开始。 从 [2.4](ROADMAP-v2.4.md) 接续编号。第一步先让用户在常用命令里按一次 Tab 就有用，第二步让候选多起来后仍然好选。用户可以只带一个 fsh.exe 离线工作，也可以给自己的工具写规则或从 GitHub 按需选装。

未勾选项和第七批预算仍为设计目标。现有用法见[交互指南](../MODERN_TERMINAL.md)、[规则作者指南](../../completions/README.md)与[补全包管理](../../completions/PACKAGES.md)。2.4 的 [S94–S99](ROADMAP-v2.4.md#verify) 仍待验收。可并行做 2.5 的规则和原型，发布前须复核两版共同的验收项，分别保留报告。

| 批次 | 任务 | 用户可以试什么 |
|---|---|---|
| [一](#depth) | S100–S103 · P0 | Git、Cargo 等已有命令补得更深 |
| [二](#builtin) | S104–S107 · P0 | 无需安装就能补齐常用工具与 Shell 参数 |
| [三](#interaction) | S108–S111 · P0 | 输入缩写、少按几次键、选中项不乱跑 |
| [四](#discover) | S112–S115 · P1 | 查出电脑上哪些工具有可选包，自己决定装哪些 |
| [五](#dynamic) | S116–S119 · P1 | 从当前项目补依赖、文件、分支与目标 |
| [六](#ecosystem) | S120–S123 · P1 | 在独立仓库选装 200 个以上外部命令的规则 |
| [七](#verify) | S124–S127 · P0 | 用同一候选构建验证体验、性能与升级回退 |

## 起点与边界

基线取主仓库 `2f462ba` 和[独立补全库](https://github.com/matrixheaven/fsh-completions) `7761f3e`。本地 Windows Release 为 4,872,704 字节，正式对照须用同一工具链重建。沿用已实现的快速连按、Shift+Tab、菜单内筛选与退格、Esc 保留手打内容、Ctrl+_ 撤销、菜单 Enter 只接受。以上计入回归，不重复计为新增功能。

| 统计对象 | 2.4 开发基线 | 2.5 目标与计数口径 |
|---|---|---|
| applet | 72 个入口 | 逐入口检查有意义的参数及文件回退，别名共享规则 |
| Shell 与 fsh 自身 | 7 个入口 | 至少 30 个已实现且有行为测试的入口 |
| 内置外部工具 | 10 个 | 20 个为交付目标，预算允许时扩到 25 个 |
| 官方选装 | 6 组 40 个包 | 至少 200 个不同命令，含现有包。版本、别名、分组不重复计数 |
| 动态能力 | npm/pnpm 脚本、Cargo 目标、可选 Git 引用等 | 按命令、参数位置、数据源分别列出支持范围和失败回退 |

独立统计内置、官方可选、已装、已启用、实际命中和已验证。重叠命令在总覆盖数中只计一次。Windows 测真实交互，Linux 测同一解析、查询和离线包流程。Unix 行编辑器另立项目。

<a id="depth"></a>
## 第一批 · 先把已有命令补深

- [x] **S100　冻结缺口和复测方法。** 从[内置源](../../completions/external.json)生成十个工具的子命令、参数、取值、描述和适配版本清单。用下表扩展[固定查询集](../../tests/completions/query.py)，分别记录冷启动、首次 Tab、选中和实际 argv。冻结输入、光标字节位置、前后参数、规则来源及预期缺失项。
- [x] **S101　Git 与 GitHub CLI。** 优先完善 stash、remote、worktree、reset、revert、show、config、submodule，以及 gh 的 pr、issue、repo、run、release。覆盖嵌套动词、全局选项、路径分隔符、重复参数和互斥项。优先沿用 v1，缺少表达能力时先给最小反例与兼容方案。为常见候选写清中文动作说明。
- [x] **S102　Rust、JavaScript 与 Python。** 补 Cargo 的 clippy、remove、tree、metadata、bench 子命令及工作区与目标选择参数，核对 node、npm、pnpm 的工作区、脚本与参数透传，补 python、pip、uv 的模块、环境和包操作。针对每个工具验证选项值、位置参数及无效位置。明确区分工具参数和转交给子程序的参数。
- [x] **S103　Windows 工具与十项交付。** 补 winget 的源、版本、范围、架构与匹配模式。为十个工具各保留至少 5 个正例和 3 个负例，含路径空格、中文、引号中间、已有后缀和无关选项。对照固定版本的原始帮助或上游文档，缺少版本证据的项标记待核实。用[真实按键测试](../../tests/windows/completion_v24.py)验证接受、取消与撤销。

| 可复跑输入 | 基线观测或已有能力 | 验收结果 |
|---|---|---|
| `git sta` | 只有 status | stash、status 都能选，不能直接写入其中一项 |
| `git rem` | 无对应候选 | remote |
| `git stash p` | 无对应候选 | pop、push |
| `cargo cl` | 只有 clean | clean、clippy 都能选 |
| `gh pr ch` | checkout、checks | 保留二者，继续输入时逐步筛选 |
| `curl --he` | 无内置候选 | 第二批覆盖 --head、--header、--help |

**兼容变化**　候选增加会使原来的唯一匹配变成菜单。记录受影响前缀，新增项不能改变已有完整命令的拼写。将 [Windows 菜单滚屏测试](../../tests/windows/resize_stress.py)中的 Cargo 页数与顺序改为固定夹具或已核对清单，继续严格比较每一页、光标和最终参数。

<a id="builtin"></a>
## 第二批 · 扩充离线内置规则

- [x] **S104　选出首批十个新工具。** 首选 curl、tar、where、cmd、powershell、scp、sftp、wget、7z、git-lfs。候补为 zip、unzip、ssh-keygen、rustfmt、java。按本机与典型项目使用场景、平台差异、现有包重叠和实测增量决定入选顺序。记录无法覆盖的语法，如 cmd 的嵌套命令与 tar 的组合短选项。规则不附带工具本身。
- [x] **S105　补 Shell 自身。** 从[内建实现](../../src/builtins.rs)核对候选池。优先 history、alias、unalias、export、unset、declare、typeset、local、readonly、printf、read、mapfile、readarray、bind、compgen、type、command、builtin、source、pushd、popd、dirs、jobs、wait、kill、trap、enable、exec。参数名取自实际实现，拒绝项不能显示成可用功能。让 `fsh --completions` 能补管理动作与合法参数。
- [x] **S106　补 applet 的常见参数组合。** 从[入口清单](../../completions/applets.json)逐个检查，先处理 grep、find、sed、awk、sort、xargs、jq、chmod、gzip。固定选项后应当出现的文件、目录、枚举或空结果。对于无参数的命令，验证不冒出无关候选。按[构建校验器](../../completions/build.rs)和[打包对照](../../tests/completions/packed.py)核对源码与嵌入结果。
- [x] **S107　验证重叠与升级。** ssh、pwsh、wsl、rg、rustup 等已有独立包，默认继续按需安装。若提升为内置，测试显式 complete、手写、已启用包、内置、生成草稿及已有禁用状态。保留 pin、来源、旧锁和回滚。禁用包继续抑制内置及生成层，删除包后才恢复下层。用 explain 显示当前生效规则及遮蔽原因。未通过前不迁移同名包。

<a id="interaction"></a>
## 第三批 · 找得快，选得准

- [x] **S108　可预测的模糊匹配。** 支持 `FSH_COMPLETION_MATCH=prefix|fallback|fuzzy`。先以 prefix 为对照，验收后菜单默认 fallback。精确和前缀优先，没有前缀匹配结果时再按词首、连续片段、按序子序列匹配。fuzzy 可在前缀结果后补充弱匹配。`cargo bld` 可见 build，`git chp` 可见 cherry-pick，`git co` 有合法前缀时不得挤掉 commit。模糊唯一项也须确认。只在已解析的命令槽位内匹配，保留 `--`、引用、重定向和用户回调边界。
- [x] **S109　让筛选和翻页连贯。** 在[编辑器](../../src/interactive/editor.rs)沿用原始插入范围，匹配展示名与插入文本分开处理。支持已打开规则菜单的模糊筛选、退格恢复、选中项消失后选首项。截断集合用完整本地索引重新筛选或提示再按 Tab，不能把当前页当全集。路径和回调先维持旧行为。说明列对齐，窄屏先隐藏说明，有空间再标注来源与匹配位置。无色模式也能识别当前项。
- [x] **S110　可关闭的个性化排序。** 支持 `FSH_COMPLETION_RANK=stable|session|history`，默认 stable。仅同一匹配等级内比较当前参数上下文、明确接受次数和最近使用，最终以稳定 ID 打破平局。session 只存会话内计数，history 显式开启后只记录允许的静态候选 ID 与汇总计数，提供查看和清空入口。禁止保存原始命令行、路径、主机、动态值及敏感参数。取消、预览和撤销不能增加偏好。
- [x] **S111　锁定当前选择。** 菜单打开时固定候选顺序，异步刷新按 ID 保持选中项，过期结果丢弃。保留慢查询时的 Tab 计数与 Enter 保护。测快速 Tab × 3、Shift+Tab、跨页、连续删字、Esc、Ctrl+C、Ctrl+_、后台输出与窗口底部滚动。比较实际屏幕、光标中间帧、最终 argv 和是否误执行。普通 Tab、脚本和固定查询默认继续使用可复现排序。

**体验验收**　在同一套至少 30 个任务上分别跑稳定模式与新模式，覆盖精确、歧义、缩写、输错、撤销和无匹配。每项从相同前缀开始，计入输入、翻页、切换和确认。报告首选命中率、前三命中率、按键中位数、P95 和误接受数。缩写任务按键中位数目标减少 20%，精确场景不增加确认步骤，自动误执行为零。真实用户试用另记，不能用脚本命中率替代。

<a id="discover"></a>
## 第四批 · 发现本机工具，自选安装

- [x] **S112　只读推荐。** `fsh --completions recommend [--json]`。主动调用时从本地已验证目录按命令名检查 PATH 与 PATHEXT，不递归遍历磁盘，不启动工具或运行 --version。默认跳过空路径项、相对目录及网络共享，单列未检查原因。未缓存或已过期时明确提示刷新，不能自行联网。启动、普通输入和 Tab 均不触发扫描。
- [x] **S113　把推荐理由说清。** 分开列出发现工具且缺规则、已有手写覆盖、已禁用、已固定、已有内置和平台不符。默认只展示可新增项。输出名称、组、来源、版本、大小、已核实范围和冲突原因。JSON 按命令排序，默认不输出绝对路径，不上传本机清单。
- [x] **S114　可预览的选装。** `recommend --select` 在交互终端用方向键移动、空格勾选、Enter 预览、Esc 退出。初始不勾选，展示下载总量与磁盘增量，确认后复用[已有包事务](../../src/interactive/completion/packages.rs)。非交互只列建议，沿用显式 install 与 --dry-run。选择结果变化时重新确认，禁止自动解锁、换源或启用曾禁用的规则。
- [x] **S115　离线与失败演练。** 临时 PATH 放置不允许启动的替身程序、重复名称、带空格与中文路径、断开的目录。验证未执行程序、无联网、未写安装索引。覆盖空目录、目录过期、无匹配、取消、部分文件损坏、并发安装和断网重启。推荐失败不影响手工安装或现有补全。

已缓存目录时可按以下顺序操作，前两步均不会安装。

```bash
fsh --completions recommend
fsh --completions install rg --dry-run
fsh --completions install rg
```

<a id="dynamic"></a>
## 第五批 · 从当前项目取候选

- [x] **S116　统一请求与取消。** 沿用[项目查询](../../src/interactive/completion/project.rs)与[异步会话](../../src/interactive/modern.rs)。键包含工作目录、工具、输入代次、参数位置、相关清单状态和授权变化。切目录、切分支、写清单、撤销权限后废弃旧结果。静态项先出现，动态项不抢焦点，状态未变时复用快照。失败、超时、缺工具时保留静态项和允许的路径回退。
- [x] **S117　优先读本地清单。** npm uninstall、pnpm remove 读取当前包依赖，cargo remove 读取对应清单中的依赖名与重命名，区分 workspace 和成员包。复测 npm run、pnpm run、Cargo 目标。固定多工作区、同名包、--prefix、--manifest-path、无效和超大文件、路径越界、变更后刷新。禁止执行项目脚本或安装依赖。
- [x] **S118　扩展已有 Git 授权。** 沿用[显式指定 Git](../../src/interactive/completion/project/git.rs)和现有分支补全。新增 stash pop/apply 的 stash 引用、git add 的修改文件、remote 子命令的远端名。文件名以 NUL 分隔处理，含空格、换行、前导短横线和非 ASCII 时验证实际参数，不能安全表达时跳过并提示。覆盖 worktree、detached HEAD、空库、重命名和 `git -C`。不得执行钩子、外部过滤器或触发联网，无法保证的查询保持关闭。
- [x] **S119　分级试验外部来源。** 第一优先级为显式授权的本地 SSH 配置别名和 WSL 发行版。只读取字面 Host，跳过通配、Match exec 与 Include。第二优先级为本地容器名称，远程上下文、联网依赖或未授权时不查询。常用目录、进程名与 PID 先做隐私与误选评估，不列为默认功能。每种来源独立启用、停用、限时与清缓存，静态包不能注册执行逻辑。

**验收**　用[离线夹具](../../tests/completions/project.py)与[Windows 真机参数测试](../../tests/windows/project_v24.py)分别验证。慢任务期间继续输入、粘贴、切目录和退出，旧候选不得覆盖新输入。若提供者一次返回大量数据，记录进程树、输出上限、取消耗时与空闲资源。

<a id="ecosystem"></a>
## 第六批 · GitHub 独立目录扩到 200+

各组是候选池，命令须通过逐项核验后才能上线。以下为官方目录的**净增配额**，组名为提案。已有工具只补深度时不算新增。若迁移或撤销导致目录减少，应补足差额再计里程碑。

| 方向 | 净增 | 优先验证的命令举例 |
|---|---:|---|
| @ai | 12 | codex、claude、gemini、ollama、opencode、aider |
| @frontend | 16 | next、nuxt、eslint、prettier、webpack、tailwindcss |
| @backend | 14 | javac、php、composer、rails、spring |
| @database | 14 | sqlite3、psql、mysql、mongosh、redis-cli |
| @cloud | 16 | aws、az、gcloud、wrangler、vercel |
| @media | 10 | ffmpeg、ffprobe、yt-dlp、magick |
| @mobile | 10 | adb、fastboot、flutter、dart、gradlew |
| @rust | 8 | cargo-nextest、cargo-watch、cargo-expand、cargo-audit |
| @cpp | 12 | gcc、g++、clang、clang++、gdb、lldb |
| @terminal | 12 | starship、zoxide、tmux、nvim、eza |
| @windows-dev | 12 | msbuild、devenv、nuget、reg、schtasks |
| 现有六组补缺 | 24 | nerdctl、pipenv、hatch、meson、just、task |
| **合计** | **160** | 现有 40 加净增 160，按规范化命令名去重 |

- [x] **S120　先建清单和校验。** 在独立库列满候选池，逐项登记规范命令名、平台、上游版本证据、维护者、许可、参数边界、测试与状态。检查 g++、clang++ 等名称是否可由 v1 安全表示，不支持时单列协议提案或替换候选。核对单包 512 KiB、目录与索引各 2 MiB 的现有限制，使用 500 包合成库预演。不得靠放宽限制掩盖问题。
- [x] **S121　40 → 80。** 优先 AI CLI、前端和 Windows 开发，对新工具的帮助文本生成草稿后人工复核。至少包含一个真实子命令或选项、一个非法位置和一个参数边界负例。已有 40 包逐个补适配版本和差异说明。没有来源证据或只有 --help 的空壳不纳入已验证数。
- [x] **S122　80 → 140。** 扩展数据库、云、后端、构建与语言工具。每组验证单装、整组、排除、禁用、更新、固定、回滚、移除及离线导入。检查旧客户端对新组、未知字段、平台限制和 min_fsh 的处理，不能破坏旧目录的可用性。
[200 包变更和离线报告](https://github.com/matrixheaven/fsh-completions/blob/a1f47100bf070bf9dc10b663979e69fb0c01a9fb/REVIEW.md) 已生成。下列发布验收仍未完成。

- [ ] **S123　140 → 200+。** 补齐剩余组和缺额。在独立库生成可复查的目录差异、大小与测试报告。发布使用现有签名目录、递增序号、撤销机制和不可变版本。验证一个独立贡献者从模板提交到离线安装的全流程。主程序不携带完整目录或额外包，也不在 Tab 时请求 GitHub。

**发布分工**　主仓库负责格式、引擎、内置数据和兼容测试。独立库负责各包、版本、目录与贡献流程。扩展批次可独立发版，未达 200 时如实报告进度，不把引擎通过等同于生态目标达成。

<a id="verify"></a>
## 第七批 · 回归、性能和发布

- [ ] **S124　生成覆盖报告。** 用 2.4 清单做逐项差异。每个命令列出处、平台、已核实工具版本、支持的参数位置、动态授权、测试名和已知缺口。分别导出 JSON 与 Markdown。正例、负例和实际参数失败单列，保留旧测试分母，不能把缺少测试记成通过。
- [ ] **S125　真实可见性和手感。** 在[宿主矩阵](../TERMINAL-MATRIX.md)记录系统与独立 ConPTY、Windows Terminal、VS Code、经典控制台。每种 ConPTY 跑 3 轮 × 80 次缩放，另跑 12 列、底部菜单、快速翻页、中文 IME、组合字符、灰色建议连续退格、异步输出与菜单同屏。检查屏幕单元格、光标中间帧和 argv。重影、误提交、选错参数或撤销丢字均阻断交付。未实测宿主明确标注。
- [ ] **S126　同机对照。** 对照 S98 方法，用 2.4 固定构建和 2.5 候选交错 3 轮，关闭、纯内置、40 包、200 包、500 个合成包分别测。每轮首屏 21 次、按键和静态查询各 1,000 次、动态查询 100 次、空闲 60 秒。按冷读、热缓存、无结果、失败和取消记录 P50/P95/P99、样本、主机、哈希与版本。确认未触发补全时不扫描包、不创建目录、不启动查询线程、不联网。
- [ ] **S127　升级和退路。** 在同一候选上跑 `cargo test --locked -j 2 -- --test-threads=1`、[查询](../../tests/completions/query.py)、[包](../../tests/completions/packages.py)、[交互](../../tests/windows/interactive_v16.py)、[缩放](../../tests/windows/resize_stress.py)及 2.3 工作流。验证空 HOME、旧 rc、旧锁、手写覆盖、离线升级、撤销与卸载。更新中英文说明、迁移指南、格式与目录快照，分别记录产品版本、引擎和包版本。发布与签名另行执行。

### 建议预算

| 项目 | 验收目标 |
|---|---|
| Windows x64 单文件 | 延续 6 MiB 硬上限。2.5 新增内置规则数据目标 ≤ 128 KiB，单列引擎增量。2.4 的 5,043,200 字节阶段上限仍单独复核 |
| 启动与空闲 | 首屏中位 ≤ 30 ms，相比对照增量 ≤ 1 ms。空闲工作集中位 ≤ 12 MiB，60 秒 CPU 增量接近 0 |
| 交互 | 普通按键端到端 P95 ≤ 5 ms，静态匹配与热缓存分别 ≤ 5 ms，热菜单筛选到可见 P95 目标 ≤ 30 ms。另报首次 Tab 到可见结果 |
| 动态 | 小项目冷查询到可见 P95 ≤ 150 ms，外部查询 300 ms 超时，取消后受控进程树 1 秒内清零 |
| 非交互 | 分别比较 -c、-lc、管道、脚本和 standby，中位回退超过 5% 时同机复测并定位 |

系统 ConPTY 以往已出现首屏和按键超预算。补测相同宿主的最小回显对照，报告绝对值与增量。不同宿主不能混算，无法达标时记录差距与发布决策。

### 交付顺序与回退

1. **第一版可试用**　S100–S107 完成后提供规则差异、唯一匹配变化和二进制大小。体积紧张时把低频候选留在独立库。
2. **交互试用**　S108–S111 自动化对照通过后菜单默认 fallback，排序默认 stable。若误选或手感指标退化，恢复 prefix 与 stable，保留 2.4 的快速 Tab、反选和行尾筛选。现有 `FSH_MODERN=off` 可回到普通 Tab，`FSH_COMPLETIONS=off` 用于关闭规则层。
3. **生态试用**　S112–S119 与 S120–S123 分线验证。用户可以只用静态规则，逐个停用动态来源。包故障沿用 disable、rollback、remove 和离线恢复。
4. **交付复核**　S124–S127 汇总两仓提交、候选哈希、体验对照、未验证环境与未完成任务。没有真实数据的指标保留待验收状态。
