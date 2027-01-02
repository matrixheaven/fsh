# rg · 搜索文本

安装时勾选 `rg`。Windows 程序为 `rg.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S258](../../../docs/ROADMAP-v2.8.md#batch-9)

## 使用与限制

`rg -n needle src` 递归搜索，`-0 -l` 输出 NUL 分隔路径。保留 grep。退出 0 匹配、1 无匹配、2 错误。

[上游 16.0.0](https://github.com/BurntSushi/ripgrep/releases/download/16.0.0/ripgrep-16.0.0-x86_64-pc-windows-msvc.zip) · Andrew Gallant · [MIT](LICENSE-MIT)。原始 rg.exe 未修改，4,074,496 字节，见[归档及程序摘要](../../upstream.json)。组件维护者更新版本时需重新核对许可和摘要。保留原帮助，安装和取消均通过 setup.exe。

[实测、差异和复跑](../../../docs/compat/final-v2.8.md)

Select **rg** in Windows setup. Use `rg --help` for the original manual. Deselect it to remove the managed copy. An earlier PATH entry takes precedence. Includes [PCRE2 10.45](LICENCE-PCRE2.md), BSD-3-Clause WITH PCRE2-exception.
