# fsh 文档

| 我想… | 入口 |
| --- | --- |
| 安装、改变工具选择、迁移或卸载 | [Windows 安装指南](SETUP.md) · [选装命令](../tools/commands/README.md) |
| 使用终端和快捷键 | [交互编辑](MODERN_TERMINAL.md) · [宿主测试](TERMINAL-MATRIX.md) |
| 迁移脚本、确认支持程度 | [Shell 选项](SHELL-OPTIONS.md) · [兼容性和实测报告](compat/README.md) |
| 为命令增加提示 | [内置和本地规则](../completions/README.md) · [包格式](../completions/PACKAGES.md) · [可选目录](../catalog/README.md) |
| 编译、测试或参与开发 | [开发指南](../CONTRIBUTING.md) · [工具构建](../tools/README.md) · [上游选型](../tools/integrations/README.md) |
| 查看进度和限制 | [2.8 路线图](ROADMAP-v2.8.md) · [历史路线图](ROADMAP.md) · [变更记录](../CHANGELOG.md) |

## 源码布局

根目录的 Cargo 包编译 Shell，工具包在 tools/ 独立构建。两者共享 [runtime](../runtime/)，各自保留锁文件。执行外部命令仍按 PATH 查找。安装器从 [components.json](../tools/components.json) 读取入口和共享程序的对应关系。

[completions](../completions/) 在 Shell 构建时参与校验。[catalog](../catalog/) 存放按需安装的静态规则和审核记录，签发流程独立。一个工具和它的补全规则可以分别安装。

## 追溯旧版本

[历史设计与路线图](history/)保留当时的路径和测量条件。[2.7 架构](history/ARCHITECTURE-v2.7.md)记录拆分背景。合并前的工具主线止于 `93f90ba`，补全主线导入自 `5565473`。可以用 `git show 93f90ba:Cargo.toml` 查看旧树。两期签名目录与包已迁至主仓 [catalog-1](https://github.com/matrixheaven/fsh/releases/tag/catalog-1) 和 [catalog-2](https://github.com/matrixheaven/fsh/releases/tag/catalog-2)。
