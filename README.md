# fsh

[English](README.en.md) · [安装与卸载](docs/SETUP.md) · [工具清单](tools/README.md) · [补全](completions/README.md) · [开发文档](docs/README.md)

fsh 是面向 Windows 的原生 Shell，支持交互输入、Bash 风格脚本和供自动化调用的单帧 standby。只复制一个可执行文件就能运行 Shell。需要 awk、jq 或压缩工具时，再通过安装器选择。

**当前源码为 2.8.1。** [验收记录](docs/compat/final-v2.8.md)还缺远端同步与第二台 Windows 实机测试。系统 ConPTY 的交互延迟仍超预算。历史下载包的行为请以对应版本说明为准。

## 第一次使用

已有本地构建的 `setup.exe` 时，运行安装器，选好工具后重新打开终端。在 PowerShell 中试一下：

```powershell
fsh --version
fsh -c 'for name in Alice Bob; do printf "Hello, %s\n" "$name"; done'
fsh --doctor
fsh
```

在 fsh 中输入 `cargo ` 后按 Tab 查看候选。要确认脚本实际调用哪个工具，运行 `type -a awk`。如果希望使用自己安装的 awk，把它所在的目录排在 fsh 的 `bin` 之前。

| 想做什么 | 从这里开始 |
| --- | --- |
| 只运行脚本或作为自动化后端 | 选择「仅 Shell」。脚本使用的外部程序需在 PATH 中可见。参阅[执行边界](SECURITY.md) |
| 使用常见文本、文件和 JSON 工具 | 默认选中 [71 个入口](tools/tools.txt)。通过 `jq --help` 等命令查看实际支持范围 |
| 增加归档、搜索、进程或同步工具 | 重跑安装器，按需增选 [40 个命令](tools/commands/README.md)。全选共 111 个入口 |
| 扩充 Tab 提示 | `fsh --completions recommend` 查看建议。可写[本地规则](completions/README.md)，也可选装[签名目录里的规则](catalog/README.md) |
| 排查脚本迁移差异 | 查阅 [Shell 选项](docs/SHELL-OPTIONS.md)、[Windows 互操作](docs/history/WINDOWS-INTEROP-v2.7.md)和[兼容记录](docs/compat/README.md) |

## 修复和增选工具

打开安装目录中的 `uninstall.exe`。选择“修复”可补回缺失文件，选择“修改工具”可增删命令。需要新版本提供的工具时，选择可信的新版 `setup.exe`。详见[维护说明](docs/SETUP.md#maintenance)。

## 从源码构建

使用 stable Rust、MSVC 和 Windows SDK。在仓库根目录运行：

```powershell
cargo build --locked --release -j 2
./target/release/flash-sh.exe -c 'echo hello'
```

这是单独的 Shell。需要完整安装器时按[构建指南](CONTRIBUTING.md)准备 Python、PowerShell 7 和 NSIS，再运行 `pwsh -File packaging/build-setup.ps1`。一次克隆即可取得 Shell、工具和补全源码。

[变更记录](CHANGELOG.md) · [路线图](docs/ROADMAP.md) · [MIT](LICENSE) · [作者与来源](NOTICE) · [第三方许可](THIRD_PARTY_LICENSES.md) · [rsync 的 GPL 条款](tools/commands/rsync/COPYING)
