# fsh-tools · 独立命令

[默认命令](tools.txt) · [选装命令](commands/README.md) · [上游评估](integrations/README.md) · [安装与卸载](../docs/SETUP.md)

Shell 通过 PATH 启动这些程序。可以只装 Shell，也可以把自己的工具目录放在 fsh 的 bin 前。用 `type -a tar` 确认实际命中的版本，尤其是 Windows 已提供同名命令时。

## Optional commands

Windows 的 [components.json](components.json) 定义 22 个程序和 111 个命令名。默认的 71 个入口共享 fsh-tools.exe，另有 40 个入口可以单选。同一个程序的多个名字使用硬链接。安装盘占用随选中的程序变化，离线安装包包含全部组件。

| 实现 | 去哪里修改 | 分发注意事项 |
| --- | --- | --- |
| Rust 命令 | [默认工具及编解码](src/applets/) · [新增命令](src/extra/) | 更新分派、清单、帮助、对应测试和[来源](sources.json) |
| less | [源码与说明](commands/less/) | 用 MSVC 构建，保留作者和正则引擎声明 |
| rg、fd、bat | [固定下载及摘要](upstream.json) | 校验压缩包、程序与授权文件，保留上游程序原始字节 |
| rsync | [源码、补丁与重建步骤](commands/rsync/) | 独立 GPL 程序，连同匹配的源码包交付。远端与 ACL 仍待验证 |

## 构建与验证

从 **fsh 仓库根目录** 执行。环境准备见[开发指南](../CONTRIBUTING.md)。

```powershell
cargo build --release --locked -j 2
python -B tools/build.py --stage-shell target/release/flash-sh.exe
python -B tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python -B tools/tests/optional28.py
```

第二步生成默认树 `tools/target/test-install`。第三步另建全选树 `tools/target/test-all`。Windows 全选首次联网下载三个固定 ZIP。离线时将相同文件放在 `tools/target/upstream/`，设置 `$env:FSH_BUILD_OFFLINE=1`，并预热 Cargo 缓存。Linux 跳过 Windows 专用组件。

[实测报告](../docs/compat/README.md) · [历史工作流](docs/WORKFLOWS-v2.7.md) · [NOTICE](NOTICE) · [Rust 依赖与授权](THIRD_PARTY_LICENSES.md)
