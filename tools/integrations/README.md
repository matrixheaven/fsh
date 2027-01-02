# 第三方库的采用与评估

确定实际分发范围时查 [Cargo.lock](../Cargo.lock)、[来源清单](../sources.json)和[许可表](../THIRD_PARTY_LICENSES.md)。本页同时列出只参与性能比较的方案。各记录保留上游快照、采用理由和实测边界。

- [uutils](uutils/) · [S229](../../docs/ROADMAP-v2.8.md#batch-2)　按命令评估 uu_* 接口、uucore、CLI 依赖和体积。与当前实现及 GNU 同机对照，结论不能跨命令外推。
- [rustcrypto](rustcrypto/) · [S230](../../docs/ROADMAP-v2.8.md#batch-2)　已有 md-5、sha2。分别核对 SHA-1 和 SHA-512 的 crate、测试向量、许可与复用成本。
- [windows-rs](windows-rs/) · [S233](../../docs/ROADMAP-v2.8.md#batch-3)　已使用 windows-sys。按需要选择 Win32 API，核对错误码、资源释放、受限进程和各平台构建。
- [sysinfo](sysinfo/) · [S233](../../docs/ROADMAP-v2.8.md#batch-3)　对照直接系统调用与单次快照的成本、精度和字段语义，覆盖 ps、df、free，不启动常驻采集。
- [encoding_rs](encoding_rs/) · [S239](../../docs/ROADMAP-v2.8.md#batch-4)　已接入 iconv，0.8.44，MIT 与 WHATWG BSD-3-Clause。
- [zlib-rs](zlib-rs/) · [S244](../../docs/ROADMAP-v2.8.md#batch-5)　三方复测完成，保留 miniz_oxide。zlib-rs 仅作隔离实验。
