# 换到分离版 fsh

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

[安装与卸载](../SETUP.md) · [Windows 互操作细节](WINDOWS-INTEROP-v2.7.md) · [工具工作流](../../tools/docs/WORKFLOWS-v2.7.md) · [验收进度](ROADMAP-v2.7.md#release)

## 我运行的是哪一份

fsh 和 fsh-tools 的当前源码版本均为 `2.7.0`，可在本机生成安装包。GitHub 上的正式压缩包 v2.0.0 沿用旧布局。[Roadmap 2.7 验收报告](VERIFICATION-v2.7.md)记录的是升级版本号之前冻结的 `2.3.0` 构建。

在 PowerShell 中运行下列命令。`Get-Command` 第一项可能是别名或函数，因此还要定位第一个应用程序，用绝对路径核对版本和文件摘要。若仍显示旧版本，检查 PATH 中各安装目录的顺序并重新打开终端。

~~~powershell
Get-Command fsh -All | Select-Object CommandType, Source, Version
$app = (Get-Command fsh -CommandType Application | Select-Object -First 1).Source
(Get-Item -LiteralPath $app).VersionInfo | Select-Object ProductName,FileDescription,ProductVersion,FileVersion
Get-FileHash -LiteralPath $app -Algorithm SHA256
& $app --version
& $app -c 'type -a gzip awk jq chmod'
& $app --doctor --find gzip awk jq
~~~

旧安装可能仍自带 chmod。当前核心只提供 Shell 内建，工具仓的 71 个入口也不含 chmod。真正空 PATH 时，找不到外部命令返回 127。需要 Unix 权限的脚本请在相应的文件系统和环境中运行。Windows 用 `Get-Acl` 核实访问权限，`stat` 显示的 Unix 模式是映射值。

## 我只想换一个工具

在 fsh 里先用绝对路径试跑，再决定是否调整搜索顺序。假如需要长期只替换一个名字，把只提供这个命令的目录放在最前。把 Git 的整个 usr/bin 放在最前会同时替换其他同名程序。保留其原安装目录及相邻 DLL。

~~~bash
fsh --doctor --find gawk gzip less patch --dir 'C:\Program Files\Git\usr\bin'
'/c/Program Files/Git/usr/bin/gawk.exe' --version
( PATH="/c/my-tools:$PATH"; export PATH; hash -r; type -a jq; jq --help )
type -a jq
~~~

括号内的改动只影响这次子 Shell。持久改动由用户管理，可放进 `~/.fshrc`。撤销时恢复原 PATH，执行 `hash -r` 并检查 `type -a`。`command -v` 沿用解析器返回的路径，`command -V`、`type -a` 和诊断尽量显示磁盘实际拼写。`FLASH_SH_TOOLS`、`FLASH_SH_JQ` 和 `FLASH_SH_NO_APPLETS` 不再决定核心的命令选择。部分旧工具诊断仍提到 `FLASH_SH_JQ`，请以实际路径为准。

`--doctor --find` 只查指定名字、本地 PATH、显式目录和已知 Git、MSYS2 位置。默认不执行命中的文件，不联网、不安装、不修改配置。全部找到返回 0，有缺项返回 1，用法错误返回 2。`--json` 中 `builtin` 和 `self_shell` 表示内建与当前 Shell 的自调用。`first` 是检查过的 PATH 中首项，`other` 包括已知位置。`unknown` 不保证版本、依赖或可运行性。`missing-adjacent-msys` 是邻近运行库缺失线索。网络位置、重解析点和无法访问的目录会跳过，实际执行仍按原规则查找。

| 需要 | 可行做法 |
|---|---|
| GNU 工具、less、patch、diff3、rsync、column、perl、openssl、bzip2、xz | 用 `--find` 核对已有安装。缺失时通过自己信任的发行渠道安装包含依赖的完整包。可用 `--dir` 指定安装路径，先核实绝对路径再运行帮助。不同发行渠道提供的程序不同 |
| 完整 jq 模块 | 指定独立 jq。实测 Windows jq 1.7.1 在中文工作目录使用 `-L .` 也会返回 3。将模块放到 ASCII 路径，调用 `jq -bn -L C:/jq-lib 'include "util"; 21 \| twice'`，其中 util.jq 定义 `def twice: . * 2;` |
| 进程、磁盘、内存 | PowerShell 使用 `Get-Process`、`Get-PSDrive -PSProvider FileSystem`、`Get-CimInstance Win32_OperatingSystem`。进程详情受权限限制，卷容量以字节计，FreePhysicalMemory 和 TotalVisibleMemorySize 以 KiB 计 |

## 参数和 Tab

Shell 内建使用 `help cd`、`help --support shopt execfail`。外部程序先看 `type -a gzip`，再运行 `gzip --help`。中文区域使用中文，其他区域默认英文。第三方程序使用自己的语言。`du ls sort grep egrep fgrep touch nl od` 的 `-h` 保留原功能。其他配套工具单独使用 `-h` 或 `--help` 均可查看帮助。

[历史参数清单](../compat/applet-v2.6-options.csv)加上[变更表](../compat/options-v2.7.csv)，按入口和参数拼写覆盖旧记录。`partial` 表示已有行为且存在适用边界，`recognized` 仅识别，`unsupported` 拒绝。后两类不推荐。941 条索引记录与 707 条逐参数对照是不同口径。

~~~bash
fsh --completions query --live --line 'gzip -S ' --json
fsh --completions explain grep --live
fsh --completions recommend
fsh --completions recommend --select
fsh --completions recommend --details
~~~

省去 `--live` 可预览离线规则。Windows 交互 Tab 会核对配套工具硬链接和产品版本，元数据只用于选择提示。未知同名实现回退文件补全，保留手写规则。推荐列表默认简短，选择器先预览，再确认。提示「跳过」表示部分目录未检查。补全目录 catalog-2 含 200 个可选规则包，与程序版本独立。只关规则用 `FSH_COMPLETIONS=off`，恢复旧式交互用 `FSH_MODERN=off`，在启动前设置。要撤销单包可用 `fsh --completions disable NAME` 或 `fsh --completions rollback NAME`。

## 升级前检查脚本

| 习惯 | 当前行为与回退 |
|---|---|
| gzip 覆盖输入 | 文件压缩默认保存名称和时间，成功后移除源文件。用 `-k` 保留，`-n` 省略头中名称和时间。`-f` 会覆盖。稳妥做法为写入新的文件名，再用 `gzip -t` 检查 |
| 换行和替换 | 文本管道默认统一处理行末 CRLF。`FLASH_SH_PIPE_TEXT=legacy` 恢复旧处理，`shopt -s strict_line_endings` 优先保留 CR。二进制仍用字节管道。`dos2unix -n in out` 拒绝覆盖已有目标 |
| 调用 PowerShell | .ps1 优先 pwsh，只有特定创建失败才尝试下一候选。兼容脚本才允许 5.1。`FLASH_SH_PWSH` 可固定受信解释器。已启动的脚本不重试 |
| 原生程序中的路径 | 导出的 PWD、HOME 和 PATH 在原生边界转换。用独立参数传路径，避免直接拼进内联源码。`MSYS_NO_PATHCONV=1` 或 `MSYS2_ARG_CONV_EXCL='*'` 可按命令关闭 |
| 链接和后台作业 | `ln -s` 需要相应权限，失败不改成复制。Windows 原生后台作业的 fg 只能等待，不能承诺重新获取键盘。`timeout --foreground` 返回 125 |
| 旧版安装 | `install.ps1` 面向旧式核心布局。新安装用 setup.exe，卸载用 uninstall.exe。升级前保存原版安装器、工具名清单、rc 和补全锁。按[回退演练](../compat/upgrade-v2.7.md)恢复 |

## 历史数据的适用范围

| 时间和构建 | 运行环境与方法 | 记录 |
|---|---|---|
| 2027-01-01，第四批 `6ab5c2d` | Windows x64 MSVC，release 文件字节，匿名管道，预热后 11 次中位 | [核心 2,860,544 字节](ARCHITECTURE-v2.7.md) |
| 2027-01-01，2.3.0 核心 `6b0e4960` | Windows x64，系统和独立 ConPTY 计到输出管道，另测 WT 和 VS Code 可见帧 | [五宿主记录](TERMINAL-v2.7.md) · [非交互数据](../compat/noninteractive-v2.7.md) |

历史基线有自己的提交、口径和适用范围。缺少完整构建信息的早期数字仅保留在[归档](../compat/README.md)，不用于承诺当前性能。
