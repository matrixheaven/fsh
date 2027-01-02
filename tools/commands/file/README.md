# file · 按内容识别类型

安装时勾选 `file`。Windows 程序为 `file.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S240](../../../docs/ROADMAP-v2.8.md#batch-4)

## 使用与限制

`file -b --mime-type data.bin`

本地手写签名与文本检查，前 64 KiB 另读最多 4 字节判边界。支持 ASCII、UTF-8、带 BOM 的 UTF-16、图片、PE、PDF、压缩与归档头。未知二进制返回 data，不承诺文件完整或可打开。infer 和 file 仅作测试，不引入数据库。

由 fsh-tools 维护的 [Rust 实现](../../src/extra/file.rs)，项目 MIT。Windows x64 独立程序 265,728 字节，可在安装器取消或将其他实现放到 PATH 前面。上游库均未修改，详见[锁定来源](../../sources.json)和[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选暂存后运行 `python -B tools/tests/optional28.py`，可追加 Git for Windows 的 usr/bin 目录。见[具体样本](../../tests/text28.py)和[实测、差异及版本](../../../docs/compat/text-v2.8.md)。
