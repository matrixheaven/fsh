# 补全 2.5 前三批验证记录

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

[路线图 S100–S111](ROADMAP-v2.5.md#depth) · [使用与关闭](../MODERN_TERMINAL.md#匹配与偏好) · [规则格式](../../completions/README.md)

## 规则变化

对照主仓库 `2f462ba`。以下按作用域计数，同一个选项在两个子命令上出现会计两次。取值包含位置候选和枚举。gh、uv 部分位置候选移到独立子命令下，因而可以继续补下一层参数。运行 `python tests/completions/inventory.py` 重建表格，加 `--detail` 列出每个作用域前后的原始参数、取值和说明。需要本地保留基线提交。

| 工具 | 子命令 | 选项 | 取值 | 描述 |
|---|---:|---:|---:|---:|
| git | 19 → 51 | 76 → 174 | 0 → 0 | 17 → 49 |
| gh | 10 → 37 | 2 → 83 | 30 → 22 | 3 → 25 |
| node | 0 → 0 | 16 → 25 | 2 → 7 | 4 → 4 |
| npm | 11 → 12 | 25 → 64 | 5 → 8 | 10 → 25 |
| pnpm | 10 → 10 | 20 → 38 | 0 → 0 | 7 → 7 |
| python | 0 → 0 | 15 → 18 | 6 → 24 | 2 → 3 |
| pip | 9 → 11 | 26 → 49 | 3 → 10 | 8 → 10 |
| uv | 12 → 26 | 23 → 43 | 14 → 0 | 9 → 13 |
| cargo | 14 → 19 | 70 → 194 | 27 → 33 | 30 → 43 |
| winget | 9 → 13 | 34 → 65 | 6 → 16 | 11 → 25 |

[参考版本表](../../completions/README.md#覆盖范围)中，git、gh、Cargo、Node、npm、pnpm、Python、pip、winget 版本在本机复核。本轮抽查原始帮助使用 `git stash -h`、`gh pr merge --help`、`cargo clippy --help`、`node --help`、`npm run --help`、`pnpm run --help`、`python -h`、`pip install --help` 和 `winget install --help`。uv 延用原版参考标签，本轮新增参数与其版本的对应关系待核实。其他未逐条比对的参数也待工具版本实测。[深度用例](../../tests/completions/depth.py)每个原工具有 5 个正例和 3 个负例，检查补全器行为。候选不会调用目标工具。

## 离线覆盖与体积

71 个 applet、35 个 Shell 入口、20 个外部工具共 126 个入口，含别名。用 [catalog.py](../../tests/completions/catalog.py) 核对源数组、独立文件、嵌入规则和停止选项后的回退，再用 depth.py 遍历位置候选、已声明的取值及文件策略。[Windows 原生工作流](../../tests/windows/native_v15.py) 在切换目录后验证 `printf '%s' unique-` 的路径补全。原先新增的规则阻止了文件回退，现已恢复，并在格式串后停止补 `-v`。本机进程内和子进程复测通过，未测符号链接和真实 UNC。无可用开关的 yes、expr 保留空列表。2.6 开发版已移除 chmod 规则。jq 暂不描述需要连续两个值的 `--arg`。

以下按加入外部数组的顺序，使用 [packed.py](../../tests/completions/packed.py) 对前 10 至 20 条分别打包取差值，共 3,770 字节。字符串池共享，单项增量与顺序有关。工具本体需另行安装。

| 新工具 | 增量 B | 场景与适配边界 |
|---|---:|---|
| curl | 619 | 下载与请求头，本机 8.23.0 |
| tar | 278 | 归档和解压，本机 bsdtar 3.8.9。未穷举组合短选项和无横杠写法 |
| where | 244 | Windows 查找程序，`/r` 接目录 |
| cmd | 323 | Windows 批处理，`/c`、`/k` 后停止建议外层开关，不解析内嵌命令 |
| powershell | 475 | Windows PowerShell 的脚本、配置和执行策略，按列出的大小写匹配 |
| scp | 272 | SSH 文件复制，本机文件版本 9.5.6.5。无主机枚举 |
| sftp | 237 | SSH 批处理，同上 |
| wget | 322 | 下载和重试，本机无对应程序，版本待核实 |
| 7z | 498 | 压缩和解压，版本待核实。未建模全部紧贴参数形式 |
| git-lfs | 502 | 项目大文件管理，本机 3.8.1 |

v1 的运行时已支持嵌套动词和目录参数，内置构建校验器补齐这两项。原先 `where /r` 无法通过横杠拼写限制，现允许单斜杠选项，只有声明此类选项的作用域才将斜杠作为选项前缀。旧规则无需更新。独立库 40 个包与新增命令无重叠。ssh、pwsh、wsl、rg、rustup 仍按需安装。用 [packages.py](../../tests/completions/packages.py) 验证禁用抑制、explain、pin、锁、回滚和移除，用 [author_v24.py](../../tests/windows/author_v24.py) 验证显式回调优先级。

Windows x64，rustc 1.100.1，锁定依赖，Release。基线重建 4,872,704 B，本轮 4,933,632 B，增加 60,928 B。索引、字符串池和规则体从 356 / 8,638 / 16,461 B 变为 508 / 14,743 / 30,774 B，净增 20,570 B。其余 40,358 B 包含引擎、链接及对齐变化。本机候选 SHA-256 为 `A86DF26D59B92B6E5BEEB27E5EEE30E14CE87978B9418FFE10C67D23F3CE2249`。

## 六组冷启动和首个 Tab

[completion_v25.py](../../tests/windows/completion_v25.py) 对基线传 `--baseline`，对候选省略此参数。每行新建系统 ConPTY 和进程，输入前无其他参数，光标在行尾，无后缀。除基线 curl 为通用回退外均为 builtin。每格依次为建终端至提示符、Tab 至首个可见结果、菜单确认至回显的毫秒数。横线表示没有可见结果或无需确认。每格一次观测，包含宿主开销，未清文件系统缓存。禁止用这组数据判断第七批首屏和按键 P95 是否达标。

| 输入 | 字节点 | 基线 ms | 本轮 ms | 原生探针 argv，不含程序名 |
|---|---:|---|---|---|
| `git sta` | 7 | 43 / 16 / — | 52 / 16 / 16 | status → stash，可继续选 status |
| `git rem` | 7 | 48 / — / — | 41 / 15 / — | rem → remote |
| `git stash p` | 11 | 43 / — / — | 43 / 16 / 15 | stash p → stash pop，可继续选 push |
| `cargo cl` | 8 | 43 / 16 / — | 42 / 16 / 16 | clean → clean，另可选 clippy |
| `gh pr ch` | 8 | 50 / 16 / 15 | 49 / 16 / 16 | pr checkout，两版均可继续选 checks |
| `curl --he` | 9 | 48 / — / — | 48 / 16 / 15 | --he → --head，另可选 --header 和 --help |

## 同一构建的按键对照

[completion_tasks.py](../../tests/windows/completion_tasks.py) 在同一 Release 的两个新会话重放相同 32 个草稿，均用 stable 排序。6 个精确、8 个歧义、12 个缩写、2 个拼错，另有 2 个撤销和 2 个无匹配只计按键与误接受。命中率的分母为 28。首次候选顺序由显式 query 读取，按该顺序向真实终端发送按键，原生探针核对执行次数与参数。统计从空行打出草稿、Tab、切换、菜单确认和撤销，排除最后的执行及测试标记。未命中时退到共同前缀并重打余下字符。P95 取升序第 31 项。

| 策略 | 首选 | 前三 | 按键中位 | P95 | 缩写中位 | 误接受 / 提前执行 |
|---|---:|---:|---:|---:|---:|---:|
| prefix | 8/28 | 14/28 | 12.5 | 19 | 16 | 0 / 0 |
| fallback | 20/28 | 26/28 | 11 | 17 | 9 | 0 / 0 |

缩写中位减少 43.75%，六个精确任务的按键数逐项一致。这里测的是固定脚本策略，真人试用待记录。另测 session 与 history 的排序、取消、撤销、重启与清空，动态候选和参数值不记入偏好。使用 [底部滚屏](../../tests/windows/resize_stress.py) 逐项核对四页、提示符、光标、接受与撤销，结合 [光标中间帧与延迟回调](../../tests/windows/interactive_v16.py)、[刷新选择](../../tests/windows/project_v24.py) 和后台输出回归。跨平台及正式发布验收沿用各自 CI 与路线图后续批次。

<a id="extensions"></a>
## 第四至第六批验收

- Windows Release 为 4,976,128 字节。签名目录 catalog-1 在隔离 HOME 下通过 [推荐演练](../../tests/completions/recommend.py)。用 `python tests/completions/recommend.py EXE RELEASE_DIR` 复查，目录需有有效签名和原版包。另用测试密钥验证损坏、过期、拒绝降级、事务及并发写保护。
- [项目夹具](../../tests/completions/project.py) 覆盖依赖改名、同名工作区、授权变化、远端上下文拒绝、NUL 文件名和无脚本执行。Git 使用真实程序。WSL 与 Docker 使用受控替身，尚未连接真实服务。300 ms 为子进程运行预算，输出合计 64 KiB，轮询间隔 4 ms。SSH 解析预算 100 ms。路径检查和程序指纹读取另计。Windows [编辑器](../../tests/windows/project_v24.py) 两种模式均验证实参、输入取消与子进程清理，0.8 秒空闲窗口 CPU 增量 0 ms，句柄差 0。常用目录可能泄露客户名，进程名及 PID 存在泄密和复用误选风险，均未启用。
- [独立库 a1f4710](https://github.com/matrixheaven/fsh-completions/blob/a1f47100bf070bf9dc10b663979e69fb0c01a9fb/REVIEW.md) 有 17 组、200 个候选，780 条静态用例。旧客户端和本次构建生成相同预览。独立库 Linux 离线 CI 52899145733 通过。主仓 [分组演练](../../src/interactive/completion/packages/tests_v25.rs) 可将 `FSH_TEST_CATALOG` 设为含未过期 catalog.json 和各包原件的目录，执行 `cargo test tests_v25 -- --nocapture --test-threads=1`。只在测试构建使用测试签名。生产公钥和旧资产未改。
- 修正 kubectl 的版本递增后，独立 AI 静态复核通过。[catalog-2](https://github.com/matrixheaven/fsh-completions/releases/tag/catalog-2) 于 2026-12-31 从 d836f47 正式签发。已核对 202 个资产摘要，验证旧目录 40 个包的升级、kubectl 回滚与再次升级、两个客户端的 17 组离线安装和线上刷新。[签发记录](https://github.com/matrixheaven/fsh-completions/blob/main/REVIEW.md) 说明来源核验范围。S123 尚待真实独立贡献者完成从模板提交到离线安装的验收。
