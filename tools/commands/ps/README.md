# ps · 查看进程

安装时勾选 `ps`。Windows 程序为 `fsh-system.exe`。共享此程序的入口还有 [df](../df/)、[free](../free/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S233](../../../docs/ROADMAP-v2.8.md#batch-3)

## 使用与限制

`ps -p 1234 -o pid,ppid,start,comm,args` 显示 Windows 进程。`--ppid` 可叠加，`--no-headers` 适合脚本。当前 Shell 的作业用 `jobs`。默认只显示 PID、PPID 和程序名，`-f` 才显示命令行和 UTC 启动时间。受限或消失的进程显示 `?`，无匹配返回 1。不要把带凭据的命令行写入日志。

运行 `ps --help` 查看中英文参数。由 fsh-tools 维护 [Rust 实现](../../src/extra/system.rs)，使用 Microsoft windows-sys 0.61.2。三个命令共享一份 fsh-system.exe。按 [Windows 验收记录](../../../docs/compat/system-v2.8.md) 复跑，含包体、平台、原始读数与限制。

## 候选与参考

- [GuillaumeGomez/sysinfo](https://github.com/GuillaumeGomez/sysinfo/tree/734e349ae13f1dd7772e1dafb1f600b80b078a74) · MIT · [接入记录](../../integrations/sysinfo/)
- [microsoft/windows-rs](https://github.com/microsoft/windows-rs/tree/32c3144490c016fe496a0aed769bce60987a2e9d) · MIT OR Apache-2.0 · [接入记录](../../integrations/windows-rs/)
