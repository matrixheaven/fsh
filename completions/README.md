# 内置补全与本地规则

修改随 Shell 一起编译的规则时编辑本目录的 JSON。个人工具可使用下方的本地规则。需要通过目录分发时请转到[可选补全包](../catalog/README.md)。三种来源共用 v1 数据格式。

[补全包、社区来源与离线迁移](PACKAGES.md) · [applet 清单](applets.json) · [Shell 入口](shell.json) · [外部命令](external.json) · [构建校验器](build.rs)

交互 Tab 会检查 PATH 命中的程序。对可选工具，只有匹配配套镜像的入口才使用随附参数规则。未知实现回退到文件名，用户显式配置优先。`query` 与 `explain` 默认预览离线规则。要按本机来源筛选，请使用 `fsh --completions query --live --line 'gzip -S ' --json` 或 `fsh --completions explain gzip --live`。`recommend --details` 查看版本和限制。详见[迁移指南](../docs/history/PRODUCT-v2.7.md)。

三个 JSON 数组是唯一的内置规则源。每个对象可以单独保存为 UTF-8 JSON 文件进行离线预览。用以下命令从仓库根目录核对结果。

```bash
fsh --completions query --line 'git ch' --json
fsh --completions query --line 'git ch' --file completions/external.json --json
fsh --completions query --line 'nproc --ignore=' --json
```

`--file` 只读取显式指定的文件，限 64 KiB，必须包含匹配的规则。预览沿用内置来源标签以便逐字段对照。单条规则的预览只读文件。托管包另含 manifest，使用 [install](PACKAGES.md) 导入。作者工具和用户目录加载见 [S85–S86](../docs/history/ROADMAP-v2.4.md#local)。

## 给自己的工具写补全

不需要发布包，也不需要安装目标工具。以下命令在开发版 fsh 中运行。先生成带一条测试的模板，再试着把 `--help` 补全。

```bash
fsh --completions init ship --save
fsh --completions validate ~/.fsh/completions/ship.json
fsh --completions test ~/.fsh/completions/ship.json
fsh --completions query --file ~/.fsh/completions/ship.json --line 'ship --h' --json
fsh --completions explain ship
```

省略 `--save` 时模板写到标准输出。修改文件后再按 Tab 即可。Windows 普通 Tab、菜单和独立查询按命令名定点读取启动环境 HOME 下的文件，缺少 HOME 时使用 USERPROFILE。只从绝对本地目录加载，跳过链接、重解析点和项目目录中的副本。Windows 查找前去掉路径、常见可执行后缀并将 ASCII 转成小写，例如 `Ship.EXE` 对应 `ship.json`。

显式 `complete` 注册优先，其次是手写规则、已启用包、内置规则和生成草稿。禁用包会抑制下层，移除包才恢复下层。同名规则整份替换。文件错误会显示路径和 JSON 字节位置或字段位置。交互会话保留最近 16 份有效原文，改坏时继续使用，首次失败或缓存淘汰后回退到下一层。删除文件后下一次查询撤销覆盖。用 `FSH_COMPLETIONS_DISABLE=ship@user` 临时跳过手写层，或用 `--norc` 启动交互会话跳过用户层及用户启用的 Git 提供者。独立查询在新进程中运行，没有上一次的缓存。

### 从帮助文本生成草稿

```bash
fsh --completions generate ship --from-help help.txt
fsh --completions generate ship --from-man manual.txt --save
fsh --completions validate ~/.fsh/completions-generated/ship.json
```

只解析提供的 UTF-8 文本，限 64 KiB。手册输入使用已排版的纯文本。支持常见的 `-v, --verbose`、`--mode={fast,slow}`、`-o FILE` 和缩进续行，去掉终端样式。歧义或截断提示写入标准错误。生成器无法确认工具版本或推断所有参数关系，请检查草稿。可用 `generator.sha256` 对照原始帮助内容，用 `generator.version` 区分生成算法。输入变更后重新预览，手动合并需要的改动。两个 `--save` 命令均只创建新文件，已有文件会报错。生成草稿保存在 `~/.fsh/completions-generated/`，复制到手写目录并编辑即可获得更高优先级。

## 数据格式

```json
{
  "schema": 1,
  "command": "ship",
  "files": "never",
  "subcommands": [
    {
      "name": "deploy",
      "description": "部署项目",
      "options": [
        {"name": "--region", "values": ["eu", "us"]},
        {"name": "--config", "takes": "file", "repeatable": true},
        "--quiet", "--verbose"
      ],
      "exclusive": [["--quiet", "--verbose"]]
    }
  ]
}
```

| 字段 | 含义 |
|---|---|
| `schema`、`command` | 必填。版本为数字 1。命令名限 64 字节，允许字母、数字及 `_-.+`，禁止前导点或短横线、尾点、Windows 设备名和路径分隔符 |
| `files` | `paths`、`directories` 或 `never`。根缺省为 `never`，子命令缺省沿用父层 |
| `aliases` | 内置索引和显式预览可共用入口。用户目录只读取与命令同名的文件，其他入口需另存对应的命令文件 |
| `subcommands` | 最多八层，使用 `name` 与可选的 `description`。进入后使用该层的选项、互斥组和位置值 |
| `options` | 开关可直接写字符串。支持以 `-` 开头的拼写，也支持 `cmd /d` 这类单斜杠选项。对象用 `name` 或 `names`，如 `{"names":["--region","-r"],"values":["eu","us"]}`。最多八种拼写，共享重复与互斥判断。可加 `description`、`repeatable`，默认不重复 |
| `takes`、`values` | 二选一。前者为 `text`、`file` 或 `directory`。后者为非空建议值数组。枚举搭配 `attached: true` 时只在等号后建议值 |
| `exclusive`、`requires` | 前者是同层互斥组数组。后者写在选项对象内，如 `"requires":["--region"]`，列出的同层选项必须都已出现才建议该选项 |
| `positions` | 静态位置候选，如 `gh pr` 的动作或 `shopt` 的选项名 |
| `extends` | 显式继承同文件数组中的命令，最多八条，拒绝环与重复定义。保留父选项、位置、子命令和互斥组，子规则可覆盖根路径策略 |
| `tests` | 最多 128 条纯数据断言。每条含 `line` 和按排序顺序列出的 `candidates`，光标在行尾。校验检查结构，`test` 比较静态结果，零用例报错 |

例如把下面的数组保存为 `ship.json`，执行上面的 `validate` 和 `test`。输入 `ship deploy --region=e` 按 Tab 后得到 `ship deploy --region=eu`。所有依赖都在这一个文件里。

```json
[
  {"schema":1,"command":"base","options":["--help"]},
  {"schema":1,"command":"ship","extends":"base",
   "subcommands":[{"name":"deploy","options":[{"names":["--region","-r"],"values":["eu","us"]}]}],
   "tests":[{"line":"ship deploy --region=e","candidates":["eu"]},{"line":"ship --h","candidates":["--help"]}]}
]
```

自动发现、`validate` 和 `test` 要求文件名匹配其中一条主命令。`query --file` 可临时预览其他文件名。文件最多 128 条规则，每层最多 512 个选项拼写，单个字符串限 1–256 字节，禁止控制字符、未知字段和重复键。用例、说明和候选都不会作为脚本执行。

`--` 后停止建议选项。普通 Tab 和独立查询对参数值和位置候选按字面前缀匹配。菜单另支持[模糊筛选](../docs/MODERN_TERMINAL.md#匹配与偏好)，沿用编辑器引用与后缀保护。没有静态命中时按路径策略回退。规则不运行脚本，不能指定外部查询源。构建校验字段、候选长度、控制字符、选项取值、重复名、互斥引用与段大小。重复 JSON 键另由 CI 检查。

## 覆盖范围

维护者为本仓库 fsh 补全维护者。各项只覆盖 JSON 中列出的拼写和参数位置。新增或调整命令时同时维护数据和 [catalog.py](../tests/completions/catalog.py) 的正反例。

- **110 个外部工具共 96 条规则**。共享规则包括 zstd/unzstd/zstdcat、xz/unxz/lzma/unlzma、xzcat/lzcat、bzip2/bunzip2、 awk/gawk、cygpath/unixpath/winpath、dos2unix/unix2dos、grep/egrep/fgrep、md5sum/sha256sum/sha1sum/sha512sum。每个入口都对照工具仓的 components.json 和 tools.txt，检查选项集合、无效前缀 `--invalid-24` 和 `--` 后的回退。expr、yes 无建议开关。gzip 和 gunzip 分开维护。外部 jq 或其他外部工具实际被选中时，交互跳过同名 applet 规则。
- **35 个 Shell 入口共 32 条规则**。fsh/flash-sh、declare/typeset 和 mapfile/readarray 各自共享。cd 保留目录过滤，help、set、shopt、complete 提供部分选项或名称。仅针对常用位置，未模拟完整的 Shell 语法或所有组合。
- **18 个其他外部命令（tar 与 7z 规则已归入选装工具）**。原有十项参考环境如下，新增十项、版本证据和语法边界见[2.5 记录](../docs/history/COMPLETION-v2.5.md)。测试使用空 PATH，不启动这些工具。

| 工具 | 参考版本 | 已覆盖的代表位置 | 未覆盖示例 |
|---|---|---|---|
| git | 2.56.1.windows.2 | -C、-c、checkout、commit、switch、本地引用和远程名 | Git 自定义别名 |
| gh | 2.108.0 | pr、repo、issue 等动作 | 远端对象、仓库发现 |
| node | 22.23.5 | 输入类型、预加载、脚本前参数 | V8 参数、模块清单 |
| npm | 10.9.9 | install、ci、run、publish、scripts | 包名 |
| pnpm | 12.31.0 | add、install、run、过滤参数、脚本名 | 工作区包 |
| python | 3.12.10 | -m 常见模块、解释器参数 | 环境模块发现、脚本参数 |
| pip | 25.0.1 | install、list、freeze、需求文件 | 索引、安装包清单 |
| uv | [0.8.15](https://github.com/astral-sh/uv/blob/0.8.15/crates/uv-cli/src/lib.rs) | sync、run、pip、python | 环境与依赖发现 |
| cargo | 1.100.1 | build、run、test、消息格式、显式目标 | 跨工作区目标自动发现 |
| winget | 1.30.320 | install、search、upgrade、安装范围 | 软件源名称发现、包 ID |

[项目补全](../docs/MODERN_TERMINAL.md#在项目中补全)由 Rust 固定绑定。JSON 只能提供静态规则。`query --project` 只对选中的内置规则启用项目查询。Git 需要用户显式启用。

## 构建和复验

`cargo build --release --locked` 使用构建依赖 serde_json 读取仓库数据。依赖缓存齐全时可加 `--offline`。生成器不请求网络，不运行 Node、Python 或 Git。索引按名称排序，每项为两个小端 u16 偏移。规则体保留 JSON 标点，字符串由 0xff 和池偏移替代，段内以零字节分隔。按命令二分查找后，仅还原命中记录，复用已有 JSON 解析器。三个段分别限制在 65,535 字节以内。

```powershell
cargo test --locked -j 2 -- --test-threads=1
python tests/completions/packed.py target/release/flash-sh.exe
python tests/completions/catalog.py target/release/flash-sh.exe
python tests/completions/depth.py target/release/flash-sh.exe
python tests/windows/completion_v25.py target/release/flash-sh.exe
python tests/windows/completion_tasks.py target/release/flash-sh.exe
python tests/windows/completion_v24.py target/release/flash-sh.exe
python tests/completions/author.py target/release/flash-sh.exe
python tests/windows/author_v24.py target/release/flash-sh.exe
python tests/completions/project.py target/release/flash-sh.exe
python tests/windows/project_v24.py target/release/flash-sh.exe
```

`packed.py` 独立重建三个段并逐字节比较。Rust 单测核对规则解码和 applet 清单。离线测试比较源数组、单命令文件和内置输出，Windows 测试检查真实 argv、取消、撤销、选项来源和窄屏选择。

### 动态数据边界

[项目补全](../docs/MODERN_TERMINAL.md#在项目中补全) 由引擎按参数位置选择。npm、pnpm、Cargo 仅读清单。Git、SSH、WSL、Docker 分别授权。安装静态包无法修改提供者或运行程序。`query` 需要 `--project` 才能使用动态数据，夹具不支持此开关。`FSH_COMPLETIONS_DISABLE=git@project` 可只关闭 Git 动态项。
