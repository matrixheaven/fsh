# rsync · Windows 本地同步补丁

2027-01-02 · [S255](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-8) · 仅外部验证，不随安装器分发。

[oc-rsync 0.6.4](https://github.com/oferchen/rsync/tree/94226093b02650dde1e6f264dbfdf9f00716a078) 来自 Ofer Chen 和上游贡献者。fsh 维护者于 2027-01-02 修改本地复制、写入选择与提交逻辑。[补丁](windows-local.patch)及其中的上游代码遵循 [GPL-3.0-or-later](COPYING)，独立构建，不链接进 fsh。

原版在创建新文件时直接写入目标。补丁在 Windows 默认本地同步时使用同目录临时文件，传输期间由 Windows 在最后一个句柄关闭时自动删除。写完后清除删除标记，再改名。创建新文件时若已有其他程序抢先创建，返回错误并保留其内容。替换已有文件时不预先删除旧文件。若无法建立受保护的临时文件，则报错退出。

保护范围是单个普通文件的数据写入。解除删除标记到改名之间强杀仍可能留下完整临时文件。元数据在提交后应用。不要将其视作整个目录的事务或断电保证。显式原地、追加、部分保留、延迟更新及指定临时目录等模式沿用各自语义。远端、守护及 ACL 尚待验收。

## 本地复测

从 fsh-tools 仓库根目录运行，假定旁边已有 fsh 主仓。使用新的源码目录。Git 标签必须指向以下提交。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$patch = (Resolve-Path tools/rsync/windows-local.patch).Path
git clone --depth 1 --branch v0.6.4 https://github.com/oferchen/rsync.git ../fsh-rsync
Push-Location ../fsh-rsync
try {
    if ((git rev-parse HEAD) -ne '94226093b02650dde1e6f264dbfdf9f00716a078') { throw 'Unexpected upstream revision' }
    git apply --check $patch
    git apply $patch
    cargo +stable build --release --locked --bin oc-rsync
} finally {
    Pop-Location
}
```

在主仓运行 `python -B -X utf8 tests/windows/sync28.py ../fsh-rsync/target/release/oc-rsync.exe`。测试使用隔离临时目录，不连接远程端点。详见[实测记录](https://github.com/matrixheaven/fsh/blob/main/docs/compat/final-v2.8.md#rsync-选型)。
