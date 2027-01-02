# xxd · 十六进制查看与还原

安装时勾选 `xxd`。Windows 程序为 `xxd.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S238](../../../docs/ROADMAP-v2.8.md#batch-4)

## 使用与限制

`xxd -r -p data.hex data.bin`

用 data-encoding 2.12.0 处理十六进制。反向模式先在内存验证全部记录，再按地址修补文件，保留未覆盖字节。普通格式双空格后为显示区。拒绝奇数位和坏十六进制。文件写入中断不提供事务回滚。hexyl 0.17.0 只对照显示。

由 fsh-tools 维护的 [Rust 实现](../../src/extra/xxd.rs)，项目 MIT。Windows x64 独立程序 289,280 字节，可在安装器取消或将其他实现放到 PATH 前面。上游库均未修改，详见[锁定来源](../../sources.json)和[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选暂存后运行 `python -B tools/tests/optional28.py`，可追加 Git for Windows 的 usr/bin 目录。见[具体样本](../../tests/text28.py)和[实测、差异及版本](../../../docs/compat/text-v2.8.md)。
