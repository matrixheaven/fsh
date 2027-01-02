# free · 查看内存

安装时勾选 `free`。Windows 程序为 `fsh-system.exe`。共享此程序的入口还有 [ps](../ps/)、[df](../df/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S235](../../../docs/ROADMAP-v2.8.md#batch-3)

## 使用与限制

`free -h -s 0.5 -c 3` 每半秒显示一次，共三次。`-b` 使用字节。Used 等于 Total 减 Available，Free 只含空闲页和清零页。Windows 原生页列表布局不符时显示 N/A。Commit 和 Limit 是提交量与上限。不推算 Linux 的 shared、buff/cache 或 Swap。

运行 `free --help` 查看中英文参数。由 fsh-tools 维护 [Rust 实现](../../src/extra/system.rs)，使用 Microsoft windows-sys 0.61.2。三个命令共享一份 fsh-system.exe。按 [Windows 验收记录](../../../docs/compat/system-v2.8.md) 复跑，含包体、平台、原始读数与限制。

## 候选与参考

- [GuillaumeGomez/sysinfo](https://github.com/GuillaumeGomez/sysinfo/tree/734e349ae13f1dd7772e1dafb1f600b80b078a74) · MIT · [接入记录](../../integrations/sysinfo/)
- [microsoft/windows-rs](https://github.com/microsoft/windows-rs/tree/32c3144490c016fe496a0aed769bce60987a2e9d) · MIT OR Apache-2.0 · [接入记录](../../integrations/windows-rs/)
