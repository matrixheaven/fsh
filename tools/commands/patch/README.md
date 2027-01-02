# patch · 应用统一差异补丁

安装时勾选 `patch`。Windows 程序为 `patch.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S253](../../../docs/ROADMAP-v2.8.md#batch-8)

## 使用与限制

`patch --dry-run -p1 -i change.diff` 预演，去掉 `--dry-run` 应用。`-R` 反向，`-b` 留 .orig，`-r rejected.diff` 保存整份冲突补丁。只接受 UTF-8 统一差异。多文件先整体检查，实际按文件提交，失败需核对 applied 记录。使用 [自有解析器](../../src/applets/patch.rs) 和 tempfile 3.27.0（MIT），315,904 字节。diffy 与 GNU patch 只用于验证。

[实测、差异和复跑](../../../docs/compat/final-v2.8.md)
