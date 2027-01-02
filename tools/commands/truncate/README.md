# truncate · 调整文件长度

安装时勾选 `truncate`。Windows 程序为 `truncate.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S232](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

覆盖扩展、缩短、相对长度与不创建模式。遇无效长度时原文件不变。

## 交付范围

独立程序调用 Rust 标准库 File::set_len。支持 `-c -s`、绝对和相对大小、上下限与倍数取整。扩展处读取为零，物理稀疏分配取决于文件系统。缩短不可撤销。不支持 `-r`。

Windows x64 · `truncate.exe` · 每份 238,592 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/split.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
