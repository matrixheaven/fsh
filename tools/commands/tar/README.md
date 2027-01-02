# `tar`

[S246](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) · [命令索引](../) · Windows 可选安装

`tar -cf app.tar.xz -C src .`、`tar -tf app.tar.xz`、`tar -xf app.tar.xz -C out`。支持 PAX 路径、普通文件修改时间和包内向后引用的硬链接。拒绝恢复符号链接。也支持 `tar -cf app.tar.zst -C src .` 和 `--zstd`。内含 gzip/xz/bzip2/Zstandard，不调用其他命令。

[本地实现](../../src/applets/archive/)由 fsh-tools 维护。共享 fsh-archive.exe，首次选中增加 1,407,488 字节，后续只增加硬链接。PATH 靠前的同名程序优先。

[tar 0.4.47](https://github.com/composefs/tar-rs/tree/345f692523563e3c57f204b936aa97c75320b610) · The tar-rs Project Contributors · MIT。Cargo 原样链接，不分发外部参照程序。保留 [NOTICE](../../NOTICE)、[随包许可](../../THIRD_PARTY_LICENSE_TEXTS.txt)和 [来源记录](../../sources.json)。

在全选测试树运行 `python -B tests/optional28.py`。见[跨工具回归](../../tests/archive28.py)及 [Windows 实测、边界和复跑步骤](https://github.com/matrixheaven/fsh/blob/main/docs/compat/archive-v2.8.md)。
