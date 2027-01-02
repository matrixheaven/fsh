# zlib-rs

[S244](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) · [库索引](../) · [trifectatechfoundation/zlib-rs](https://github.com/trifectatechfoundation/zlib-rs/tree/ead6f425b038de4a274cc51efafa9a968c5cc6cd) · Zlib

只在隔离副本将 flate2 1.1.11 的 rust_backend 替换成 zlib-rs 0.6.10。接近同等输出大小时，16 MiB 日志更快，重复中文较慢。--rsyncable、时间戳、原名、拼接和截断已检查。保留 miniz_oxide，不随包分发实验依赖。[实测及复跑](https://github.com/matrixheaven/fsh/blob/main/docs/compat/compression-v2.8.md)。

相关入口　[gzip](../../src/applets/gzip.rs) · [zcat](../../tools/zcat/)
