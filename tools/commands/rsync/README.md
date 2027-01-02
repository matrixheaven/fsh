# rsync · Windows 本地同步

安装时勾选 `rsync`。Windows 程序为 `rsync.exe`。从安装目录的 `SOURCES.txt` 获取对应的 `rsync-source.tar.xz` 下载地址和 SHA-256，核对后再解包。先用 `rsync -rtni src/ dst/` 预演。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S255](../../../docs/ROADMAP-v2.8.md#batch-8)

## 使用与限制

[oc-rsync 0.6.4](https://github.com/oferchen/rsync/tree/94226093b02650dde1e6f264dbfdf9f00716a078) 来自 Ofer Chen 和上游贡献者。fsh 维护者于 2027-01-02 修改本地复制、写入选择与提交逻辑。[补丁](windows-local.patch)及其中的上游代码遵循 [GPL-3.0-or-later](COPYING)，独立构建，不链接进 fsh。

原版在创建新文件时直接写入目标。补丁在 Windows 默认本地同步时使用同目录临时文件，传输期间由 Windows 在最后一个句柄关闭时自动删除。写完后清除删除标记，再改名。创建新文件时若已有其他程序抢先创建，返回错误并保留其内容。替换已有文件时不预先删除旧文件。若无法建立受保护的临时文件，则报错退出。

保护范围是单个普通文件的数据写入。解除删除标记到改名之间强杀仍可能留下完整临时文件。元数据在提交后应用。不要将其视作整个目录的事务或断电保证。显式原地、追加、部分保留、延迟更新及指定临时目录等模式沿用各自语义。远端、守护及 ACL 尚待验收。

## 构建与复测

在仓库根目录运行 `python -B tools/commands/rsync/build.py`。需要 Python 3.11+、Git、Windows SDK、MSVC 和 stable Rust。脚本锁定上游提交，核对源码包与许可，应用 Windows 补丁，禁用 compress 与 protocol 默认的 zlib-ng，使用 flate2 的 miniz_oxide 后端。上游原始源码归档 [rsync-064.zip](rsync-064.zip) 与补丁、许可和构建脚本由 fsh-tools 统一维护。构建按 SHA-256 校验归档，解压后从 crates/branding 的相对位置定位工作区，无需另建或克隆仓库。离线模式还需要 Cargo 缓存。构建结果位于 `tools/target/release/rsync.exe`，包版本由 fsh-tools 的 sources.json 决定。

## Rebuild from corresponding source

Extract `rsync-source.tar.xz` with an XZ-capable tar. The `oc-rsync` tree already includes the Windows patch and compression configuration. `dependencies` contains the original Cargo dependency sources and notices as individual tar files. `fsh` contains the packaging scripts, patch and GPL. In the extracted oc-rsync directory run the following in an x64 MSVC developer PowerShell with Git, Windows SDK and Rust stable. Cargo resolves the locked packages from its cache or crates.io. Do not reapply the patch.

```powershell
$env:OC_RSYNC_BUILD_OVERRIDE = 'fsh-2.8.1' # Match the version in rsync.rc
$env:CARGO_PROFILE_RELEASE_LTO = 'false'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '8'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = 's'
rc /nologo rsync.rc
cargo +stable rustc --locked --release --bin oc-rsync -- -C "link-arg=$PWD/rsync.res"
Copy-Item target/release/oc-rsync.exe target/release/rsync.exe
```

在 fsh 主仓运行 `python -B -X utf8 tests/windows/sync28.py tools/target/release/rsync.exe`。仅使用隔离临时目录。远端同步、守护模式及 ACL 尚未验收。
