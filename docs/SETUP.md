# Windows 安装与卸载

运行本地构建的 `target\release\setup.exe`。默认目录为 `%LOCALAPPDATA%\Programs\fsh`。请使用支持硬链接的本地 NTFS 卷。安装与卸载需要 Windows .NET Framework 4.x。运行 Shell 无需 Rust、Python 或 Git Bash。

首次安装选中原有 71 个入口。可选「仅 Shell」、按组勾选、单选或全选 111 项。重跑安装器时，选好目录后会恢复该目录上次的选择。星号表示安装环境中已找到同名 EXE。具体优先级以终端内的 `type -a` 为准。安装器把目录追加到当前用户 PATH。完成后完全关闭终端宿主并重新打开。

~~~text
fsh/
  fsh.exe
  uninstall.exe
  .fsh-install
  commands.txt
  SOURCES.txt
  bin/
    fsh-tools.exe
    awk.exe
    sed.exe
    ...
~~~

安装包包含全部离线文件，选择影响最终安装体积。组件页上方分别显示安装包字节数、联网下载量（0）和选中工具的程序字节数。每组第一个入口增加整份程序，组内其他入口只增加硬链接和清单记录。取消最后一个入口会移除该组程序。临时解压和升级备份需要额外空间。实际分配还受文件系统簇和压缩影响。

| 选择 | 入口 | 文件 |
|---|---|---|
| 原有工具 | [71 项](../tools/tools.txt) | fsh-tools.exe |
| 编码与校验 | base32、cksum、sha1sum、sha512sum | fsh-checks.exe |
| 数值、制表与切分 | numfmt、unexpand、csplit | fsh-text.exe |
| 调整文件长度 | truncate | 独立 truncate.exe |
| Windows 进程、磁盘和内存 | ps、df、free | fsh-system.exe |
| 分页阅读器 | less | 独立 less.exe，上游 710 |
| 文本与二进制 | column、xxd、iconv、file | 每项一个独立 EXE，可分别取消 |
| XZ 与旧版 LZMA | xz、unxz、xzcat、lzma、unlzma、lzcat | fsh-xz.exe |
| bzip2 | bzip2、bunzip2、bzcat | fsh-bz.exe |
| 读取 gzip | zcat | 独立 zcat.exe |
| [归档](compat/archive-v2.8.md) | tar、zip、unzip、7z | fsh-archive.exe |
| [Zstandard](compat/modern-compression-v2.8.md) | zstd、unzstd、zstdcat | fsh-zstd.exe |
| LZ4 和 Brotli | lz4、brotli | 各自独立的 EXE |
| 统一补丁 | patch | 独立 patch.exe |
| 文件同步 | rsync | Windows x64 独立选装，GPL 源码单独下载 |
| 搜索与高亮 | rg、fd、bat | Windows x64 上游原版，各自独立 |

**搜索与补丁**　`/S /TOOLS=patch,rg,fd,bat` 只选这四项。`patch --dry-run -p1 -i change.diff` 预演后再应用。用 `rg needle src` 搜索、`fd pattern` 找文件、`bat --paging=never file` 高亮查看。上游程序保留原帮助。Microsoft Edit 优先使用系统版本，缺少时可从 [Microsoft Edit](https://github.com/microsoft/edit/releases) 安装。

**本地同步**　单选 `/S /TOOLS=rsync`，或在当前安装中加勾 rsync。命令行显式列表会替换原选择。先执行 `rsync -rtni src/ dst/` 预演，再用 `rsync -rti src/ dst/` 同步。默认本地写入使用临时文件，显式 `--inplace` 等选项保留上游行为。远端、守护模式和 ACL 待验。安装目录的 `SOURCES.txt` 提供 GPL 全文、修改说明、对应源码下载地址及 SHA-256。安装和修复均离线完成。升级时只清理旧清单中摘要仍匹配的源码包，用户修改过的副本会保留。详见[验证记录](compat/final-v2.8.md#rsync-选型)。

**Search and patches**　Select patch, rg, fd and bat individually. Run `patch --dry-run -p1 -i change.diff` first. The upstream commands keep their original help. Existing programs earlier on PATH take precedence. Deselect a component to remove the managed copy. Edit remains external. For patched oc-rsync 0.6.4, see `SOURCES.txt` for the GPL, source download and SHA-256. Preview with `rsync -rtni src/ dst/`. Remote and daemon operation remain unverified.

`/S /TOOLS=zstdcat` 只安装流式解码入口。只用 `.tar.zst` 可选 `/S /TOOLS=tar`。归档组共享 1,407,488 字节的程序，较第六批增加 442,368 字节，单选 zip、unzip 或 7z 同样承担这份成本。

仅解压 ZIP 可用 `/S /TOOLS=unzip`，无需选择 zip。tar 自带 gzip、xz、bzip2 和 Zstandard 编解码。安装器不会修改系统 tar 或注册 7zz。若系统目录排在前面，`tar` 仍指向 Windows 版本。用 `type -a tar` 或 `fsh --doctor --find tar` 核实。

[第五批压缩与解压](compat/compression-v2.8.md)支持只选别名。例如 `/S /TOOLS=xzcat,bzcat,zcat` 安装三个读取命令，压缩和解压到文件时用 `-k` 保留输入。

[第四批选项和差异](compat/text-v2.8.md)涵盖表格排版、十六进制修补、严格转码及文件识别。静默安装只选这四项可使用 `/S /TOOLS=column,xxd,iconv,file`。

`ps -f` 查看 Windows 进程及命令行，当前 Shell 作业用 `jobs`。`df -h .` 查看当前卷，`free -h` 查看内存。两者用 `--help` 查看帮助。

**分页阅读器 / Pager**　选中 less 后用 `less 日志.txt` 打开文件，空格下翻，`b` 上翻，`/文字` 搜索，`q` 退出。上游保留原帮助和终端处理。参见[范围与复跑记录](compat/system-v2.8.md)。

Select **Pager** in setup to install upstream less 710. Run `less file.txt` or pipe text into `less`. Press Space to advance, `b` to go back, `/text` to search and `q` to quit. Run `less --help` for the full manual.

不要原地覆盖某个工具。将自己的程序放在单独目录并调整 PATH。awk system()、sed e、find -exec、xargs 等操作需要上一级的配套 fsh.exe。

~~~powershell
Get-Command fsh -All
fsh -c 'type -a awk find sort timeout'
~~~

旧版 fl-bash 若排在前面，输入 fsh 仍会启动旧版本。确认新程序可用后，调整两项顺序或按原方式卸载旧版本。安装器不会自动接管旧安装。Windows 系统目录通常在用户 PATH 前面。如需优先使用工具仓的 expand、find、hostname、sort、timeout 和 whoami，可在 ~/.fshrc 中按实际位置设置顺序。

~~~bash
export PATH="/c/my-tools:$HOME/AppData/Local/Programs/fsh/bin:$PATH"
hash -r
type -a awk
awk --help
~~~

非交互脚本和 standby 需由调用方传入有效 PATH。找不到命令时返回 127。旧的 FLASH_SH_TOOLS、FLASH_SH_JQ、FLASH_SH_NO_APPLETS 不再影响选择。诊断入口为 `fsh --doctor` 和 `fsh --doctor --json`。

## 工具来源和许可

`commands.txt` 每行列一个已选入口。`SOURCES.txt` 记录整个安装包的提供者、源码提交、许可、入口与程序文件、SHA-256 和使用的库。可用 `Select-String -Path .\SOURCES.txt -Pattern "^base32 "` 查询。安装目录中的 `NOTICE` 列出 fsh、fsh-tools 和原项目。新版 `THIRD_PARTY_LICENSE_TEXTS.txt` 可按 crate 名查看版本、使用方、上游地址、版权和许可正文，包含构建和其他平台依赖。旧安装包可对照相应源码版本的 [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md)。[候选项目和性能复测](compat/tools-windows-v2.7.md)另列，候选不随安装包分发。

## 中文显示

fsh 和配套工具向 Windows 控制台输出中文时使用 Unicode，无需运行 `chcp 65001`。工具会拼接跨缓冲区的 UTF-8 字符。遇到无效的 UTF-8 字节时，工具在控制台显示替换字符 `�`。管道和重定向文件保留原始输出字节。

若某条命令仍显示乱码，在 fsh 里用 `type -a jq diff` 这类命令核对实际路径。PATH 中排在前面的其他程序按自身规则输出。更新后重新启动 fsh 即可加载新核心。

<a id="maintenance"></a>

## 修复、改选和卸载

从 2.8.1 起，双击安装目录的 `uninstall.exe` 会先显示维护窗口。关闭正在使用的 fsh 和工具，再选择操作。

| 操作 | 结果 |
| --- | --- |
| 修复 | 从安装包重装清单内的组件，补回缺失的 Shell、工具、链接和随附文件。保留原选择。遇到手动修改的受管文件会停止，请先备份并移开冲突文件 |
| 修改工具 | 打开安装器的组件页，原有选择已勾选。取消勾选会移除对应工具，新增勾选会保留其他工具 |
| 选择其他安装包 | 选择可信的同版或新版 setup.exe，默认进入修改工具。使用新版时会一并升级 Shell 和所选工具。仓库中新加入的工具须先打进安装包 |
| 卸载 | 进入原有卸载确认页。取消维护不会改变安装 |

普通安装在当前用户注册表中保存原安装包路径和 SHA-256，不额外复制整个安装包。原包被移动、替换或是便携安装时，请手动定位可信安装包。维护过程不自动联网。若卸载器本身丢失，用 setup.exe 在原目录重装，保持原安装模式。若 `.fsh-install` 丢失，先备份旧目录，在空目录重新安装，避免误认文件归属。

~~~powershell
$maint = "$env:LOCALAPPDATA\Programs\fsh\uninstall.exe"
Start-Process $maint -Wait -ArgumentList '/REPAIR'
Start-Process $maint -Wait -ArgumentList '/MODIFY'
Start-Process $maint -Wait -ArgumentList '/S /REPAIR /ADD=tar,rg'
Start-Process $maint -Wait -ArgumentList '/S /REPAIR /ADD=all /SETUP="D:\Downloads\fsh new\setup.exe"'
~~~

`/ADD=` 只增选。静默修复必须带 `/REPAIR` 或 `/ADD=`，单独的 `/S` 表示卸载。NSIS 会从临时目录重启卸载器，自动化调用需等待子进程并核对目标文件。

关闭运行中的 Shell 和工具，从 Windows 设置 → 应用 → 已安装的应用 → fsh → 卸载，或直接运行安装目录中的 `uninstall.exe`。保留 `.fsh-install` 直到卸载完成。卸载会核对文件摘要，保留用户编辑或新增的文件及已有 PATH 项。历史、启动配置和补全包独立保留。文件占用时请关闭相关进程再重试。

省略 `/TOOLS=` 时沿用已有选择。`all` 全选，`none` 只装 Shell，逗号列表是完整替换，最多 950 个字符。图形选择页通过临时文件传递，避免把每个名称拼进 NSIS 字符串。静默安装用大写 `/S`，目录参数放在最后。便携模式不写应用注册项和用户 PATH，直接运行目录中的卸载器即可。两种模式请使用不同目录。

~~~powershell
Start-Process .\setup.exe -Wait -ArgumentList '/S /TOOLS=awk,sed,jq,base32,truncate'
Start-Process .\setup.exe -Wait -ArgumentList '/S /TOOLS=all'
Start-Process .\setup.exe -Wait -ArgumentList '/S /PORTABLE /TOOLS=none /D=C:\Sandbox\fsh'
Start-Process C:\Sandbox\fsh\uninstall.exe -Wait -ArgumentList '/S'
~~~

## 保存选择并在另一目录复装

安装前备份原版安装器并核对摘要。失败时事务会尝试还原原状。安装成功后如需降级，使用保存的旧安装器和旧选择。保留两个版本的发行说明与校验值。`.fsh-install` 是本机卸载依据，不要复制到别处充当安装清单。

在源码根目录运行以下 PowerShell 命令。将 `commands.txt` 带去目标电脑，核对内容后在安装器所在目录执行第二段。仅核心写成 `none`。不保存 PATH、环境变量、用户名、凭据或补全包。

~~~powershell
./packaging/Get-Selection.ps1 "$env:LOCALAPPDATA\Programs\fsh" |
  Set-Content -LiteralPath commands.txt -Encoding ascii
~~~

~~~powershell
$choice = (Get-Content -LiteralPath commands.txt -Raw).Trim()
if ($choice -cnotmatch '^[a-z0-9]+(,[a-z0-9]+)*$') { throw 'Invalid selection' }
$setup = Start-Process .\setup.exe -ArgumentList "/S /PORTABLE /TOOLS=$choice /D=C:\Sandbox\fsh" -WindowStyle Hidden -PassThru -Wait
if ($setup.ExitCode) { throw "Setup failed ($($setup.ExitCode))" }
~~~

便携模式由调用方设置当前进程的 PATH。普通安装去掉 `/PORTABLE` 并使用独立目录。升级和降级须保持原来的模式。降至旧版前先导出选择并备份用户文件。旧安装器不认识新清单，请先用当前目录的 `uninstall.exe` 卸载，再用已备份的旧安装器复装，只传旧版支持的名称。如果原来仅选择新增工具，旧版用 `/TOOLS=none`。请勿用旧安装器覆盖新清单。工具名和补全包是两份独立清单，后者见[离线恢复](../completions/PACKAGES.md)。若卸载器受损，保留清单和用户文件，先在备份目录用同构建安装器验证修复。不要直接删除整个 bin。

## 开发与复跑

Windows x64 完整打包首次从上游 GitHub 下载 rg、fd 和 bat 的固定 ZIP。离线构建可预先按 [upstream.json](../tools/upstream.json) 中的原名放入 `tools/target/upstream/` 并设置 `$env:FSH_BUILD_OFFLINE=1`。缺包、归档或程序摘要不匹配、许可不匹配均会停止打包。完整构建另需 Python 3.11+、Git、stable Rust、MSVC 和 Windows SDK。[fsh-tools 中的 rsync](../tools/commands/rsync)使用随仓库提交的 `tools/commands/rsync/rsync-064.zip` 和同目录补丁，构建时不再克隆上游或初始化仓库。离线构建仍需预热 Cargo 缓存。安装时无需网络。上游三份 EXE 保留原始字节，不用本地证书重签。

分发安装包前，将 `tools/target/rsync-source.tar.xz` 免费提供在安装包下载处，注明直接链接。主仓源码附件使用 `rsync-source-<fsh版本>-<源码SHA256前16位小写>` 标签。按 `target/setup/SOURCES.txt` 的链接匿名下载并核对完整摘要，验证通过后再分发程序。保留历史版本，切勿覆盖旧附件。离线再分发时一并提供匹配的源码。

需要 PowerShell 7、Rust、Windows SDK 的 rc.exe、Git、Python 3.12+、Visual Studio x64 C++ 工具（含 nmake 和 vswhere）、NSIS 3 和 .NET Framework 4.x 编译器。根目录和 tools/ 共享 runtime/，独立锁定依赖。请在完整的 Git 检出中从根目录执行下列命令。仅构建 Shell 时见[开发指南](../CONTRIBUTING.md)。

~~~powershell
python -B -X utf8 packaging/licenses.py --check
pwsh -File packaging/build-setup.ps1
pwsh -File tests/windows/setup.ps1
python tools/build.py --stage-shell target/release/flash-sh.exe
$env:FSH_TEST_BIN = (Resolve-Path tools/target/test-install/bin).Path
$env:PATH = "$env:FSH_TEST_BIN;$env:PATH"
cargo test --locked -j 2 --bin flash-sh --test compat_regressions --test applets_v26 --test workflow_v15 -- --test-threads=1
python tools/build.py --test
python tests/jq/run.py target/release/flash-sh.exe --expected-only
python tests/windows/interop_v23.py target/release/flash-sh.exe
# 含可选工具的独立测试目录，不影响上面的 71 项基线
python tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python tools/tests/optional28.py "C:/Program Files/Git/usr/bin"
python -B tests/windows/components28.py
python -B -X utf8 tests/windows/system28.py
python -B tests/windows/tool_encoding.py tools/target/test-all/fsh.exe --bin tools/target/test-all/bin --all-tools
# 独立 ConPTY 中分别使用 CP936 和 CP65001，核对中英文帮助、交互输出、错误及重定向
python -B -X utf8 tests/windows/tool_encoding.py tools/target/test-install/fsh.exe --all-tools
~~~

若 makensis.exe 不在 PATH，向两个 PowerShell 脚本传入 `-MakeNSIS` 和完整路径。测试版安装器将注册表操作重定向到随机测试子键。默认构建不签名。NSIS 3.13 对 setup.exe 文件名报告 Windows 兼容性加载警告。发布前需复核签名和加载行为。见 [2.7 验收记录](history/ROADMAP-v2.7.md#resolver)。

## 本地 Authenticode 签名

在 PowerShell 7 中显式指定当前用户个人证书库里已有的代码签名证书和 Windows SDK 的 `signtool.exe`。用证书指纹选择签名身份，文件摘要使用 SHA-256。请核对 SDK 及构建输入的来源。私钥由 Windows 证书提供程序管理，脚本不读取密码或导出密钥。

~~~powershell
Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
  Select-Object Subject, Thumbprint, NotAfter, HasPrivateKey
# $thumb 为核对过的指纹，$sdkSign 和 $makeNSIS 为工具的绝对路径
./packaging/build-setup.ps1 -MakeNSIS $makeNSIS -SignTool $sdkSign -SigningThumbprint $thumb
Get-AuthenticodeSignature ./target/release/setup.exe |
  Format-List Status, StatusMessage, SignerCertificate
Get-FileHash ./target/release/setup.exe -Algorithm SHA256
~~~

构建脚本先签暂存目录里的 fsh、共享工具镜像及安装辅助程序。NSIS 生成卸载器时完成其签名，最后签安装包。`target/release/fsh.exe` 与安装目录的 fsh.exe 一致。Cargo 原始输出 `flash-sh.exe` 和工具仓的原始构建文件保持不变。注册表沙箱测试不使用签名密钥。

本地签名未请求时间戳。使用自签名证书时，Windows 可能报告证书根不受信任或未知发布者。核对签名与已知证书的一致性只适用于本机测试，不代表公开发行所需的发布者身份验证。构建和安装均不修改受信任根。不应将个人密钥、证书口令或签名服务凭据提交到仓库。
