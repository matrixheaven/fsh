# df · 查询卷空间

安装时勾选 `df`。Windows 程序为 `fsh-system.exe`。共享此程序的入口还有 [ps](../ps/)、[free](../free/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S234](../../../docs/ROADMAP-v2.8.md#batch-3)

## 使用与限制

`df -h C: .` 查看盘符、目录或文件所在的卷。`-b` 输出字节。默认只列本地固定盘符，移动盘、目录挂载点和 UNC 请显式传入。每批最多 26 项共用 3 秒期限。Size 和 Avail 来自调用者视角，Used 为两者之差。VolumeFree 为整卷剩余量。配额差异有固定用例，尚未改变真实 NTFS 用户配额。

运行 `df --help` 查看中英文参数。由 fsh-tools 维护 [Rust 实现](../../src/extra/system.rs)，使用 Microsoft windows-sys 0.61.2。三个命令共享一份 fsh-system.exe。按 [Windows 验收记录](../../../docs/compat/system-v2.8.md) 复跑，含包体、平台、原始读数与限制。

## 候选与参考

- [GuillaumeGomez/sysinfo](https://github.com/GuillaumeGomez/sysinfo/tree/734e349ae13f1dd7772e1dafb1f600b80b078a74) · MIT · [接入记录](../../integrations/sysinfo/)
- [microsoft/windows-rs](https://github.com/microsoft/windows-rs/tree/32c3144490c016fe496a0aed769bce60987a2e9d) · MIT OR Apache-2.0 · [接入记录](../../integrations/windows-rs/)
