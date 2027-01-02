# windows-rs

[S233](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) · [库索引](../) · [microsoft/windows-rs](https://github.com/microsoft/windows-rs/tree/32c3144490c016fe496a0aed769bce60987a2e9d) · MIT OR Apache-2.0

已使用 windows-sys。按需要选择 Win32 API，核对错误码、资源释放、受限进程和各平台构建。

相关入口　[ps](../../tools/ps/) · [df](../../tools/df/) · [free](../../tools/free/)

已采用 Cargo.lock 内的 Microsoft windows-sys 0.61.2，未修改。进程使用 ToolHelp 与受限查询句柄，磁盘使用 GetVolumePathNameW 和 GetDiskFreeSpaceExW，内存使用 K32GetPerformanceInfo 和原生页列表。原生查询不可用时保留未知值。[代码](../../src/extra/system.rs) · [实测](https://github.com/matrixheaven/fsh/blob/main/docs/compat/system-v2.8.md)
