# bunzip2 · 解开 bzip2 文件

安装时勾选 `bunzip2`。Windows 程序为 `fsh-bz.exe`。共享此程序的入口还有 [bzip2](../bzip2/)、[bzcat](../bzcat/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S243](../../../docs/ROADMAP-v2.8.md#batch-5)

## 使用与限制

`bunzip2 -k data.bz2`

共享 fsh-bz.exe（373,248 字节）。bzip2 0.6.1 使用 libbz2-rs-sys 0.2.8 的 rust-allocator，按 -1 到 -9 选择 100–900 kB 块。支持拼接，CRC 错误返回 2。

文件模式成功后删除输入。`-k` 保留，`-t` 检查，`-c` 输出到管道，`-f` 允许覆盖普通文件。管道出错时返回非零，已输出的字节无法撤回。

fsh-tools 维护 [Rust 入口](../../src/applets/packed.rs)，未修改上游 crate。见[锁定版本与原仓库](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。在全选暂存后运行 `python -B tools/tests/optional28.py`，参见[回归样本](../../tests/compress28.py)与[Windows 实测](../../../docs/compat/compression-v2.8.md)。
