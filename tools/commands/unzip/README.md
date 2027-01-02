# `unzip`

[S247](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) · [命令索引](../) · Windows 可选安装

`unzip -l app.zip` 列名，`-t` 测试，`-d out` 解包。支持 Store/Deflate 和预算内 Zip64。交互覆盖询问，脚本显式用 `-o` 覆盖或 `-n` 跳过。

[本地实现](../../src/applets/archive/)由 fsh-tools 维护。共享 fsh-archive.exe，首次选中增加 1,407,488 字节，后续只增加硬链接。PATH 靠前的同名程序优先。

[zip 9.10.1](https://github.com/zip-rs/zip2/tree/2751e6df15df32d56d545951ce9a8333bbe2510c) · Mathijs van de Nes 与 zip-rs 贡献者 · MIT。Cargo 原样链接，不分发外部参照程序。保留 [NOTICE](../../NOTICE)、[随包许可](../../THIRD_PARTY_LICENSE_TEXTS.txt)和 [来源记录](../../sources.json)。

在全选测试树运行 `python -B tests/optional28.py`。见[跨工具回归](../../tests/archive28.py)及 [Windows 实测、边界和复跑步骤](https://github.com/matrixheaven/fsh/blob/main/docs/compat/archive-v2.8.md)。
