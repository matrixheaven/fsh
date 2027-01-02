# bat · 带高亮的文件查看

安装时勾选 `bat`。Windows 程序为 `bat.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S260](../../../docs/ROADMAP-v2.8.md#batch-9)

## 使用与限制

`bat --paging=never file` 禁用分页。用 `--list-themes` 列主题，`--acknowledgements` 查看随附资源声明。保留 cat。

[上游 v0.27.0](https://github.com/sharkdp/bat/releases/download/v0.27.0/bat-v0.27.0-x86_64-pc-windows-msvc.zip) · bat-developers · [MIT](LICENSE-MIT)。原始 bat.exe 未修改，8,411,136 字节，见[归档及程序摘要](../../upstream.json)。组件维护者更新版本时需重新核对许可和摘要。保留原帮助，安装和取消均通过 setup.exe。

[实测、差异和复跑](../../../docs/compat/final-v2.8.md)

Select **bat** in Windows setup. Use `bat --help` for the original manual. Deselect it to remove the managed copy. An earlier PATH entry takes precedence.
