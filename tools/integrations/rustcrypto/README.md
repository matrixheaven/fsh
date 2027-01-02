# rustcrypto

[S230](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) · [库索引](../) · [RustCrypto/hashes](https://github.com/RustCrypto/hashes/tree/894cab35f7864dda21ee60705011c57a9c08b406) · 按具体 crate 核对

已有 md-5、sha2。分别核对 SHA-1 和 SHA-512 的 crate、测试向量、许可与复用成本。

相关入口　[sha1sum](../../tools/sha1sum/) · [sha512sum](../../tools/sha512sum/)

## S230 已采用

RustCrypto 项目的 sha1 0.11.0、sha2 0.11.1 使用原 crate，关闭默认特性，选择 MIT。原始目录、提交及使用方见 [sources.json](../../sources.json)，版权与许可见[正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。只改本仓 [sums.rs](../../src/applets/sums.rs) 的算法分派，未改上游。两个入口共用检查清单、转义与状态处理。[回归](../../tests/optional28.py) 对照 Git for Windows GNU 9.0，各 12 组，另测含空格的中文路径和 CRLF 清单。
