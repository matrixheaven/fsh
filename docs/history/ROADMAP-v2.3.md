# fsh 2.3 · Windows 原生互操作与脚本迁移

> 历史记录 · 命令、仓库布局和数据按当时版本保留。当前入口见[文档索引](../README.md)。

2.3.0 让 Bash 项目脚本能在没有 Git 工具目录的 Windows PATH 下运行。下列记录针对本地 MSVC x64 候选，正式下载入口仍指向已发布的包。

## S58–S62 · 进程、权限和管道

- [x] **S58**　Windows 原生子进程接收分号分隔的 PATH。保留顺序、重复项、空格和中文，支持混合盘符及 UNC 表示。纯原生列表走快速路径，常见混合列表每线程缓存最近一次转换。`MSYS_NO_PATHCONV=1` 或 `MSYS2_ARG_CONV_EXCL='*'` 可禁用转换。
- [x] **S59**　[入口回归](../../tests/interop_v23.rs)覆盖文件、`-c`、standby，各跑默认及 `FLASH_SH_NO_INPROC=1`。检查直接调用、`env`、`exec`、临时 PATH 和转换禁用开关。
- [x] **S60**　`chmod +x`、`u+x`、`a+x` 在 Windows 验证普通非重解析文件后成功，不写 ACL，也不会改变 `test -x` 的判定。`FLASH_SH_CHMOD_COMPAT=1 chmod 755 tool.sh` 和 644 只清除只读属性。默认拒绝 755/644，600、700 和 777 继续拒绝。Unix 实际更新执行位。
- [x] **S61**　Windows 管道上的 sed 与 awk 默认行模式将 CRLF 作为一个换行。`shopt -s strict_line_endings` 可保留 CR。awk 按打开输入时的 RS 判定，读取中途变更 RS 不会重新设置过滤器。`sed -z` 和文件原地编辑沿用字节语义。`mapfile -t` 默认保留 CR，设置 `FLASH_SH_MAPFILE_CRLF=1` 可对 LF 分隔的记录去 CR。grep 与 Git Bash 的 `beta$` 均能匹配，fsh 输出保留 CR，Git Bash 输出 LF。
- [x] **S62**　cat、tee、重定向、NUL 和无效 UTF-8 用逐字节比较验收。需要文本转换时可显式管道到 `dos2unix`。

```bash
PATH="$PWD/local-bin:$PATH"
export PATH
cmd.exe /d /c local-only-probe
python -c "import subprocess; subprocess.run(['local-only-probe'], check=True)"
```

## S63–S66 · 脚本和环境

- [x] **S63**　文件、source、标准输入和检查入口支持 UTF-16LE/BE BOM。畸形 UTF-16 返回 126。UTF-16 标准输入需读到 EOF 再执行，普通输入仍逐行执行。
- [x] **S64**　Windows 下 `./build` 等显式路径可回退到 fsh 子进程。限无扩展名、.sh、.bash、.fsh 的非空文本，试读上限 16 MiB。拒绝 NUL、常见二进制头和无效编码，不扩展裸命令 PATH 搜索。建议对分发脚本保留 shebang。
- [x] **S65**　SystemRoot、ComSpec、ProgramFiles、ProgramData、UserProfile、LocalAppData、AppData、WinDir 提供常用拼法与全大写读取别名。精确命名优先，别名只回退到已导出全局变量，普通变量仍区分大小写。写入时请沿用原名。
- [x] **S66**　`shopt -s posix_path` 将可写标量 PATH 切到冒号表示，`shopt -u posix_path` 恢复原生格式。默认关闭。转换会规范斜杠和盘符，无法还原原始引号。避免在目录名中使用列表分隔符。

## S67–S70 · 工具

- [x] **S67**　`envsubst` 支持简单变量替换、格式白名单与 `-v`。`nohup` 等待命令并传回状态，后台运行需显式 `&`。终端输入改用空设备，终端输出追加到 nohup.out。Unix 忽略 SIGHUP。Windows 创建独立进程组并禁用新控制台窗口，仍遵守 Job Object 生命周期和超时清理，不保证跨终端退出存活。
- [x] **S68**　gzip/gunzip 支持流式输入、拼接成员解压、`-c/-d/-k/-t/-n` 和 1–9 级压缩。文件模式成功后默认删除源文件，保留源文件请用 `-k`。拒绝覆盖已有输出，不恢复原始时间和所有权。使用 flate2 的 Rust 后端，不需要安装 zlib。
- [x] **S69**　`fsh --doctor --tools` 列出内置工具、外部可执行路径和缺失项。`--doctor --json` 格式不变。
- [x] **S70**　可选工具以外部目录提供。启动前设置 `FLASH_SH_TOOLS` 为受信任的现有绝对目录列表，Windows 用分号分隔，Unix 用冒号。fsh 仅追加到本次会话 PATH，不编辑系统配置，不自动下载。openssl、perl、bzip2、xz、patch 仍由用户提供。

## S71–S72 · 2026-12-30 验证

- [x] **S71**　[Windows 工作流](../../tests/windows/interop_v23.py)已接入 CI。直接执行、cmd.exe、Python、Node、npm 离线脚本共 30 次调用通过。另验证 gzip 双向互操作、扩展目录、编码、混合 PATH 及禁用转换。
- [x] **S72**　Windows 11 本地 Release 为 4,518,912 字节，SHA-256 `51b3e472a8f02e9d03e97e1a398e9c1b8bbb7ac4e51d12e7552f93e38aea4394`。Rust 串行测试 84 + 134 + 4 + 3 通过。Git Bash 5.3.20 新增 5 组一致，grep 输出差异单列，v2.2 配对 29 组通过。历史固定集 490 项中原样匹配 481，路径归一后另 4，已知权限差异 3，read 换行差异 1，参考缺 jq 1，无新增差异及超时。安装器沙盒通过真实 2.2.0 升级、校验失败、锁定、中断恢复、回退与卸载测试。

以下性能和三宿主记录对应上面的首轮构建。非交互对照使用 2.2.0，每组预热 5 次、采样 51 次，三轮交换顺序。正数表示耗时增加。

| 轮次 | -c | -lc | 管道 | 外部程序 | standby |
|---|---:|---:|---:|---:|---:|
| 1 | +1.16% | -1.98% | -2.42% | -0.95% | +3.40% |
| 2 | -2.14% | -0.37% | -2.74% | +0.13% | +2.61% |
| 3 | -2.48% | -5.26% | -1.42% | -1.33% | -0.40% |

系统 ConPTY 和两个微软签名独立版（DLL 哈希前缀 39fba271、e971856f）各 80 次缩放与 Unicode 编辑通过。交互基准每组首屏 21 次、按键 1000 次、空闲 60 秒，测量至输出管道。

| 宿主 | 首屏中位 ms | 按键 P95 ms | 空闲工作集 MiB | 空闲 CPU ms |
|---|---:|---:|---:|---:|
| 独立 39fba271 | 16.12 | 0.17 | 4.67 | 0 |
| 系统 | 38.45 | 16.05 | 4.66 | 0 |

最终构建修复了下游提前关闭管道时 `--doctor --tools` 的 panic，并添加断管测试。SHA-256 为 `afcebb0717b8ece2c409b053f4e8bfde649fa770c934f4907701681fb80a1193`，体积不变。已复跑 225 项 Rust 测试、Windows 工作流、安装器、系统与 39fba271 两个宿主的 160 次缩放及 Unicode 测试。

系统宿主首屏及按键仍超过 30 ms、5 ms 的预算。本机未提供真实 UNC 共享和符号链接创建权限。GitHub Actions 因账户计费限制未能启动，本机无 Linux 环境，Linux 尚待验证。沿用 [正式发布验收](ROADMAP-v2.1.md#verify)，本次自动回归不替代三宿主真实输入和长时间耐久验收。

```powershell
cargo test --locked -j 2 -- --test-threads=1
cargo build --release --locked
$exe = "target/release/flash-sh.exe"
python tests/windows/interop_v23.py $exe
python tests/conformance/run.py $exe --ref (Get-Command bash).Source --strict
python tests/windows/resize_stress.py $exe
python tests/windows/unicode_console.py $exe
python bench/interactive_windows.py $exe --json target/v23-system.json
```
