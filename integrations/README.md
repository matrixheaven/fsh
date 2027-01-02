# 2.8 · 库与上游项目

[路线图](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md) · [命令索引](../tools/) · [实际锁定的依赖](../THIRD_PARTY_LICENSES.md)

六个目录记录复用或替换方案，不产生可执行入口。链接固定在调研时的上游快照。最终采用前核对具体包版本、作者、原文件、功能开关、传递依赖与随附许可，记录本地改动和回退方案。

- [uutils](uutils/) · [S229](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2)　按命令评估 uu_* 接口、uucore、CLI 依赖和体积。与当前实现及 GNU 同机对照，结论不能跨命令外推。
- [rustcrypto](rustcrypto/) · [S230](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2)　已有 md-5、sha2。分别核对 SHA-1 和 SHA-512 的 crate、测试向量、许可与复用成本。
- [windows-rs](windows-rs/) · [S233](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3)　已使用 windows-sys。按需要选择 Win32 API，核对错误码、资源释放、受限进程和各平台构建。
- [sysinfo](sysinfo/) · [S233](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3)　对照直接系统调用与单次快照的成本、精度和字段语义，覆盖 ps、df、free，不启动常驻采集。
- [encoding_rs](encoding_rs/) · [S239](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4)　已接入 iconv，0.8.44，MIT 与 WHATWG BSD-3-Clause。
- [zlib-rs](zlib-rs/) · [S244](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5)　复测 flate2 可选后端的耗时、压缩率、内存和损坏流。保留现有默认后端，直到回归和取舍有证据。
