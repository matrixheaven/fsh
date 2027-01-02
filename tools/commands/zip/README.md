# zip · 创建 ZIP

安装时勾选 `zip`。Windows 程序为 `fsh-archive.exe`。共享此程序的入口还有 [tar](../tar/)、[unzip](../unzip/)、[7z](../7z/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S247](../../../docs/ROADMAP-v2.8.md#batch-6)

## 使用与限制

`zip -r app.zip src` 新建 Deflate ZIP，拒绝更新已有包。

[本地实现](../../src/applets/archive/)由 fsh-tools 维护。共享 fsh-archive.exe，首次选中增加 1,407,488 字节，后续只增加硬链接。PATH 靠前的同名程序优先。

[zip 9.10.1](https://github.com/zip-rs/zip2/tree/2751e6df15df32d56d545951ce9a8333bbe2510c) · Mathijs van de Nes 与 zip-rs 贡献者 · MIT。Cargo 原样链接，不分发外部参照程序。保留 [NOTICE](../../NOTICE)、[随包许可](../../THIRD_PARTY_LICENSE_TEXTS.txt)和 [来源记录](../../sources.json)。

在全选测试树运行 `python -B tools/tests/optional28.py`。见[跨工具回归](../../tests/archive28.py)及 [Windows 实测、边界和复跑步骤](../../../docs/compat/archive-v2.8.md)。
