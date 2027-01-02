# zcat · 读取 gzip 流

安装时勾选 `zcat`。Windows 程序为 `zcat.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S244](../../../docs/ROADMAP-v2.8.md#batch-5)

## 使用与限制

`zcat first.gz second.gz > data`

依次将 gzip 的全部成员输出到 stdout。使用 flate2 1.1.11 的 MultiGzDecoder 与 miniz_oxide，沿用 gzip 的 Rust 后端。仅解 gzip，拒绝无效尾部。独立 298,496 字节，无需 gzip.exe。管道出错时返回非零，已输出的字节无法撤回。

fsh-tools 维护 [Rust 入口](../../src/applets/packed.rs)，未修改上游 crate。见[锁定版本与原仓库](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。在全选暂存后运行 `python -B tools/tests/optional28.py`，参见[回归样本](../../tests/compress28.py)与[Windows 实测](../../../docs/compat/compression-v2.8.md)。
