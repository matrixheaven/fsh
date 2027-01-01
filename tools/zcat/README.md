# `zcat`

[S244](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) · [命令索引](../) · 便捷别名，尚未在 fsh 安装器开放。

优先复用已有 gzip 解压路径，验证多成员、坏 CRC、重定向与断管，说明对其他格式的限制。复用 [gzip](../../src/applets/gzip.rs)，允许只安装此入口。

## 候选与参考

- [rust-lang/flate2-rs](https://github.com/rust-lang/flate2-rs/tree/cd06529164c5447958f309e649ffe6c9d6329865) · MIT OR Apache-2.0
