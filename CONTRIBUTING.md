# 开发与本地验证

从 `matrixheaven/fsh` 的同一次检出构建。下面的 PowerShell 7 命令均从仓库根目录运行。需要 Git、stable Rust、Python 3.12+、Visual Studio x64 C++ 工具和 Windows SDK。为暂存目录选择支持硬链接的文件系统。

## 按改动选择验证范围

| 位置 | 用途 | 至少检查 |
| --- | --- | --- |
| [src](src/) 和 [completions](completions/) | Shell、交互编辑和内置规则 | Shell 构建、相关回归与命令实际输出 |
| [runtime](runtime/) | 两个 Rust 包共用的运行时代码 | 两边都要构建和测试 |
| [tools](tools/README.md) | 外部程序、构建材料及来源 | 命令行为、选装清单、上游许可和覆盖安装 |
| [catalog](catalog/README.md) | 可选补全包与核验数据 | 脱机检查、独立复核，签发另行进行 |
| [packaging](packaging/) | Windows 安装器 | 组件选择、升级、卸载与用户文件保护 |

## Shell 与默认工具

```powershell
cargo build --release --locked -j 2
python -B tools/build.py --stage-shell target/release/flash-sh.exe
$env:FSH_TEST_BIN = (Resolve-Path tools/target/test-install/bin).Path
$env:PATH = "$env:FSH_TEST_BIN;$env:PATH"
./tools/target/test-install/fsh.exe -c 'type -a awk; echo hello | awk "{print}"'
cargo test --locked -j 2 -- --test-threads=1
python -B tools/build.py --test
```

Linux 使用 `target/release/flash-sh`，将暂存的 bin 以冒号分隔加入 PATH。仅开发 Shell 时可单独执行第一步。两个 Cargo 包各有锁文件和产物目录。修改共享依赖后，分别检查根目录和 tools 的 Cargo.lock。不要让本机已有的同名程序代替待测程序。

## 全选与安装器

```powershell
python -B tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python -B -X utf8 packaging/licenses.py --check
pwsh -File packaging/build-setup.ps1
```

全选暂存在 `tools/target/test-all`。安装器额外需要 NSIS 3 和 .NET Framework 4.x 编译器。首次下载、缓存和签名步骤见[安装指南](docs/SETUP.md)。新增或升级依赖时核对许可证后运行 `python -B -X utf8 packaging/licenses.py`，审阅两套生成清单的差异。新增外部程序须写明作者、版本、摘要、修改、分发许可和源码获取方式。

## 提交前

为行为变更留下最小复现、预期输出和平台限制。文档使用相对链接，历史数据保留测量时的版本与提交。运行 `python -B -X utf8 tests/repository.py` 检查文档和组件引用。补全包另按[贡献流程](catalog/CONTRIBUTING.md)提交，避免混入签名材料或可执行脚本。安全问题见[私下报告流程](SECURITY.md)。
