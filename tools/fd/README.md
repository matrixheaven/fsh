# `fd`

[S259](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-9) · [命令索引](../) · Windows x64 可选安装

`fd -H pattern` 包含隐藏项，`fd -0 pattern | xargs -0 ...` 传递文件名。保留 find。默认跳过联接。

[上游 v10.5.2](https://github.com/sharkdp/fd/releases/download/v10.5.2/fd-v10.5.2-x86_64-pc-windows-msvc.zip) · The fd developers · [MIT](LICENSE-MIT)。原始 fd.exe 未修改，4,163,584 字节，见[归档及程序摘要](../../upstream.json)。组件维护者更新版本时需重新核对许可和摘要。保留原帮助，安装和取消均通过 setup.exe。

[实测、差异和复跑](https://github.com/matrixheaven/fsh/blob/main/docs/compat/final-v2.8.md)

Select **fd** in Windows setup. Use `fd --help` for the original manual. Deselect it to remove the managed copy. An earlier PATH entry takes precedence.
