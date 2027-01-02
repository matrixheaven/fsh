# Windows 互操作 · Roadmap 2.7 第一批

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

适用于[第一批 S168–S173](ROADMAP-v2.7.md#windows) 的源码构建。路线图编号不代表已安装版本。修改前，Windows 上的 `grep | cut` 输出会留下 CR，原生 Python 读到 POSIX 格式的 PWD，只有 Windows PowerShell 5.1 时直接执行普通脚本返回 126。

## 直接执行 PowerShell 脚本

当前命令的 PATH 决定候选顺序。先找所有 pwsh.exe，再考虑 powershell.exe。空 PATH 和清空环境不会补搜系统目录。`fsh --doctor` 只列出路径。WindowsApps 别名可以正常使用时保留，只有进程创建失败且错误为 2、3、193、216 或 1920 才继续尝试。拒绝访问、策略限制、等待失败或脚本已启动都不会重试。脚本缺失返回 127，存在但没有可用解释器返回 126，启动成功后透传退出码。

```bash
# 在 fsh 里为这一次调用固定解释器，路径错误时直接失败
FLASH_SH_PWSH='C:\Program Files\PowerShell\7\pwsh.exe' ./build.ps1
# 若在会话中导出了此变量，恢复自动选择
unset FLASH_SH_PWSH
```

自动回退 5.1 只考虑可读、至多 1 MiB、无 NUL 的 UTF-8 脚本。带 shebang、要求 Core、要求 7 或无法判定的 #requires 都阻止回退。只接受明确的 -Version 2、3、4、5（含 .0）或 5.1。这个检查不能推断所有语法与模块依赖。需要 7 的脚本请写明 `#requires -Version 7`，兼容 5.1 的中文脚本建议保存为 UTF-8 BOM。安装器仍要求 7。显式运行 pwsh 时沿用普通命令查找。

## 文本管道迁移

优先级从高到低依次为严格、旧兼容、默认文本。在 fsh 中可用子 Shell 把设置限制在一段脚本内。

```bash
printf 'a,b\r\n' | grep 'b$' | cut -d, -f2                          # 62 0a
(export FLASH_SH_PIPE_TEXT=legacy; printf 'a,b\r\n' | grep 'b$' | cut -d, -f2)  # 62 0d 0a
(shopt -s strict_line_endings; printf 'a,b\r\n' | cut -d, -f2)     # 62 0d 0a
```

- 严格模式保留 CR。命令替换仍按 Shell 规则删除末尾 LF。
- 旧兼容模式沿用各工具原规则。sed、awk 消费 CRLF，grep、cut 保留，mapfile 可用 `export FLASH_SH_MAPFILE_CRLF=1` 开启转换。
- 默认文本模式统一 sed、awk/gawk、grep/egrep/fgrep、cut 字段模式、read、mapfile 和命令替换。恢复默认用 `unset FLASH_SH_PIPE_TEXT; shopt -u strict_line_endings`。

处理发生在读取 LF 记录的一侧。直接读文件、文件重定向、`sed -i`、`$(< file)`、字节模式、NUL 记录和外部程序沿用各自规则。流式过滤器保留 LF 前的多个连续 CR，防止每经过一段就再丢一个。最终 read、mapfile 或命令替换可消费一次终止符。若上游给末尾孤立 CR 补上 LF，普通管道无法区分新形成的 CRLF 与原始 CRLF。需要保留时对下游开启严格模式，逐字节复制用 cat。

## 传路径给原生程序

Shell 内保留逻辑路径。启动 Windows 原生程序时转换完整路径参数和导出的 PWD、OLDPWD、HOME、TMPDIR 等路径值。PATH 使用有序分号列表，保留空项与重复项。未导出的变量保持不可见。识别到 MSYS 或当前 fsh 时避免重复转换。

```bash
python -c 'import sys; print(open(sys.argv[1], encoding="utf-8").read())' "$PWD/文件"
MY_TMP="$PWD" python -c 'import os; print(os.environ["MY_TMP"])'
MSYS_NO_PATHCONV=1 python -c 'import os; print(os.environ["PWD"])'
```

最后一例让依赖旧 PWD 的程序收到 Shell 表示，也会关闭其他路径转换。`MSYS2_ARG_CONV_EXCL='*'` 同样可关闭。不要把路径直接拼进 Python 源码，fsh 不会解析内联程序。

## 本地验证

以 `4d569a2` 为修改起点。Windows Release 为 5,136,896 字节，较 2.6 记录增加 12,288 字节。SHA-256 为 `B7C8A5F8412D655CB933B7752FE9308E2264628FA5ABA2A13CF2E5154B33BEA9`。

Rust 测试 251 项通过。文件、`-c`、单帧 standby 分别跑默认与禁用进程内执行两种模式。验证 30 次嵌套调用、PowerShell 7 和 5.1 写入次数与退出码、Python 目录与文件、4 组 Git Bash 对照。另跑原生工具、I/O 合约及 29 组语义对照。

本机 WindowsApps 别名可用，1920 用模拟创建错误覆盖，真实坏 EXE 用于验证跳过与回退。无符号链接创建权限，硬链接和目录联接已测。未提供隔离共享目录，UNC 仅验证转换。未跑 Linux 和 CI。

```powershell
cargo test --locked -j 2 -- --test-threads=1
cargo build --release --locked -j 2
$exe = 'target/release/flash-sh.exe'
python -B tests/windows/interop_v23.py $exe
python -B tests/windows/native_v15.py $exe --pwsh (Get-Command pwsh.exe).Source
python -B tests/compat-edge/io_contracts.py $exe
python -B tests/conformance/semantics_v22.py $exe (Get-Command bash.exe).Source
```
