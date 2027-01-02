# column · 对齐文本列

安装时勾选 `column`。Windows 程序为 `column.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S237](../../../docs/ROADMAP-v2.8.md#batch-4)

## 使用与限制

`column -t -s , data.csv`

用 unicode-width 0.2.3 计算屏幕列，忽略 SGR 颜色宽度。`-s` 按字符拆分，保留空列，不解析 CSV 引号。列内 Tab 展开到 8 列制表位。表格读取全量输入，不截断宽字段。

由 fsh-tools 维护的 [Rust 实现](../../src/extra/column.rs)，项目 MIT。Windows x64 独立程序 278,016 字节，可在安装器取消或将其他实现放到 PATH 前面。上游库均未修改，详见[锁定来源](../../sources.json)和[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选暂存后运行 `python -B tools/tests/optional28.py`，可追加 Git for Windows 的 usr/bin 目录。见[具体样本](../../tests/text28.py)和[实测、差异及版本](../../../docs/compat/text-v2.8.md)。
