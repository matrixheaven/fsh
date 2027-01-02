# `7z`

[S248](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) · [命令索引](../) · Windows 可选安装

`7z a app.7z src` 新建，`l` 列名，`t` 测试，`x app.7z -oout` 解包。固实读、非固实写。无口令、分卷、更新或 `7zz` 入口。

[本地实现](../../src/applets/archive/)由 fsh-tools 维护。共享 fsh-archive.exe，首次选中增加 1,407,488 字节，后续只增加硬链接。PATH 靠前的同名程序优先。

[sevenz-rust2 0.30.0](https://github.com/hasenbanck/sevenz-rust2/tree/dea0afcc0c9872ef7bf37482325d23fd8f83d2d1) · hasenbanck 与 sevenz-rust 贡献者 · Apache-2.0。Cargo 原样链接，不分发外部参照程序。保留 [NOTICE](../../NOTICE)、[随包许可](../../THIRD_PARTY_LICENSE_TEXTS.txt)和 [来源记录](../../sources.json)。

在全选测试树运行 `python -B tests/optional28.py`。见[跨工具回归](../../tests/archive28.py)及 [Windows 实测、边界和复跑步骤](https://github.com/matrixheaven/fsh/blob/main/docs/compat/archive-v2.8.md)。
