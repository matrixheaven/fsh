# lzma · 传统 LZMA 格式

安装时勾选 `lzma`。Windows 程序为 `fsh-xz.exe`。共享此程序的入口还有 [xz](../xz/)、[unxz](../unxz/)、[xzcat](../xzcat/)、[unlzma](../unlzma/)、[lzcat](../lzcat/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S242](../../../docs/ROADMAP-v2.8.md#batch-5)

## 使用与限制

`lzma -k data`

共享 fsh-xz.exe（420,352 字节）。lzma-rust2 0.27.0，默认编解码预算 128 MiB，可用 `-M` 调整，最高 1 GiB。仅旧版 .lzma 单流，拒绝尾随字节。格式无校验和，不能发现所有内容篡改。

文件模式成功后删除输入。`-k` 保留，`-t` 检查，`-c` 输出到管道，`-f` 允许覆盖普通文件。管道出错时返回非零，已输出的字节无法撤回。

fsh-tools 维护 [Rust 入口](../../src/applets/packed.rs)，未修改上游 crate。见[锁定版本与原仓库](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。在全选暂存后运行 `python -B tools/tests/optional28.py`，参见[回归样本](../../tests/compress28.py)与[Windows 实测](../../../docs/compat/compression-v2.8.md)。
