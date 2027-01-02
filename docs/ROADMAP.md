# fsh 路线图与验收进度

当前工作以 [2.8](ROADMAP-v2.8.md) 的勾选状态为准。2.7 及更早版本保留在 [history](history/) 供追溯。构建路径以[开发指南](../CONTRIBUTING.md)为准。

| 文档 | 用途 |
|---|---|
| **[路线图 v2.8 · 可选工具、压缩归档与开源复用](ROADMAP-v2.8.md)** | S225–S264 共十批，38/40。Windows 默认 71 项，另有 40 项可选。S256 等待远端，S263 等待独立 Windows 实机。[实测和交付边界](compat/final-v2.8.md) |
| **[路线图 v2.7 · 核心收敛、架构治理与开放工具生态](history/ROADMAP-v2.7.md)** | S168–S173 已完成[Windows 互操作与迁移验证](history/WINDOWS-INTEROP-v2.7.md)。S174–S179 已完成[164 条复核](compat/option-review-v2.7.md)，其中 4 条 ln 参数的原始审计只覆盖权限拒绝。S180–S185 已完成[工具拆分和安装卸载](history/ROADMAP-v2.7.md#resolver)。S186–S191 已完成[独立构建、模块拆分与成本测量](history/ARCHITECTURE-v2.7.md)。第五至十批及共同验收已完成 32/33 项。[S206](history/ROADMAP-v2.7.md#tools) 已用 2.7.0 补验真实符号链接，S217 等待第二台机器。见[验收与发布判定](history/VERIFICATION-v2.7.md)和[迁移说明](history/PRODUCT-v2.7.md)。交互预算未全过，暂缓发布 |
| **[路线图 v2.6 · 内置工具兼容性与完整性](history/ROADMAP-v2.6.md)** | S128–S143 已完成首轮 Windows 验证，见[实测报告](compat/applets-v2.6.md)。S144–S167 的去向见 [2.7 承接表](history/ROADMAP-v2.7.md#carry) |
| **[路线图 v2.5 · 补全生态与智能交互](history/ROADMAP-v2.5.md)** | S100–S122 已完成开发与离线演练，见[体验与回归记录](history/COMPLETION-v2.5.md#extensions)。catalog-2 已签发 200 包，S123 贡献者验收和 S124–S127 待完成 |
| **[路线图 v2.4 · 命令补全与按需扩展](history/ROADMAP-v2.4.md)** | 前五批 S73–S93 已完成，[官方补全包](../completions/PACKAGES.md)已上线。下一项 S94。[体验与范围](history/ROADMAP-v2.4.md#experience)、[用户自定义](history/ROADMAP-v2.4.md#local)、[GitHub 选装](history/ROADMAP-v2.4.md#packages)和[验收预算](history/ROADMAP-v2.4.md#verify) |
| **[路线图 v2.3 · Windows 原生互操作与脚本迁移](history/ROADMAP-v2.3.md)** | S58–S72 功能、使用限制和本机验证记录 |
| **[路线图 v2.2 · 选项行为与完善计划](history/ROADMAP-v2.2.md)** | [第五批实测](history/ROADMAP-v2.2.md#results5)已记录。S56 待 Linux 复跑，Windows 首屏和按键超预算，暂不发布 |
| [路线图 v2.1 · 脚本回退与日常会话](history/ROADMAP-v2.1.md) | [S23–S29 已完成](history/ROADMAP-v2.1.md#results)。下一项是[同一构建验收](history/ROADMAP-v2.1.md#verify) |
| [路线图 v2.0 · Shell 核心与日常交互](history/ROADMAP-v2.0.md) | S01–S22 已完成。查看[第一批任务](history/ROADMAP-v2.0.md#first)、[复现与验证](history/ROADMAP-v2.0.md#verify)和[候选验收](history/ROADMAP-v2.0.md#release) |
| [路线图 v1.0 · Windows 原生交互式 Shell](history/ROADMAP-v1.0.md) | 历史归档。查看[交互验收](history/ROADMAP-v1.0.md#v13-acceptance)、[兼容矩阵](history/ROADMAP-v1.0.md#v14)、[Windows 支持范围](history/ROADMAP-v1.0.md#v15)和[性能记录](history/ROADMAP-v1.0.md#performance) |

表中的版本号表示路线图的修订版。程序版本见 [Cargo.toml](../Cargo.toml)，已安装的程序可用 `fsh --version` 核对。
