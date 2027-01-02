# iconv · 文字编码转换

安装时勾选 `iconv`。Windows 程序为 `iconv.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S239](../../../docs/ROADMAP-v2.8.md#batch-4)

## 使用与限制

`iconv -f GBK -t UTF-8 data.txt`

[encoding_rs 0.8.44](../../integrations/encoding_rs/) 负责 GBK 映射。`-l` 列 UTF-8、UTF-16LE/BE 和 GBK 的别名。按源文件从 0 计字节偏移，遇错退出 1，保留已输出前缀。显式端序，不自动增删 BOM。

由 fsh-tools 维护的 [Rust 实现](../../src/extra/iconv.rs)，项目 MIT。Windows x64 独立程序 464,896 字节，可在安装器取消或将其他实现放到 PATH 前面。上游库均未修改，详见[锁定来源](../../sources.json)和[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选暂存后运行 `python -B tools/tests/optional28.py`，可追加 Git for Windows 的 usr/bin 目录。见[具体样本](../../tests/text28.py)和[实测、差异及版本](../../../docs/compat/text-v2.8.md)。
