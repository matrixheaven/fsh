# `patch`

[S253](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-8) · [命令索引](../) · Windows x64 可选安装

`patch --dry-run -p1 -i change.diff` 预演，去掉 `--dry-run` 应用。`-R` 反向，`-b` 留 .orig，`-r rejected.diff` 保存整份冲突补丁。只接受 UTF-8 统一差异。多文件先整体检查，实际按文件提交，失败需核对 applied 记录。使用 [自有解析器](../../src/applets/patch.rs) 和 tempfile 3.27.0（MIT），315,904 字节。diffy 与 GNU patch 只用于验证。

[实测、差异和复跑](https://github.com/matrixheaven/fsh/blob/main/docs/compat/final-v2.8.md)
