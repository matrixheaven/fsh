# 2.8 第三批 · Windows 进程、磁盘、内存和分页

[路线图](../ROADMAP-v2.8.md#batch-3) · [安装与回退](../SETUP.md) · [命令清单](https://github.com/matrixheaven/fsh/blob/46e7f62d80abc755066dbe288d7d206163b536e2/components.json) · [系统回归](../../tests/windows/system28.py)

Windows x64，系统构建 26300，Rust MSVC，Python 3.12，系统 ConPTY。新命令均由 PATH 查找。安装时勾选需要的命令，取消最后一个共享入口即移除对应程序。要用其他实现，把自己的目录放在前面，执行 `hash -r`，再用 `type -a ps df free less` 或 `fsh --doctor --find ps df free less` 核对。PowerShell 内的同名别名优先级可能更高，可直接写 `ps.exe`。

~~~bash
ps -p $$ -o pid,ppid,start,comm,args
df -h .
free -s 0.5 -c 3 -m
cat '中文日志.txt' | less
~~~

## S233 · ps

[Windows 实现](https://github.com/matrixheaven/fsh/blob/46e7f62d80abc755066dbe288d7d206163b536e2/src/extra/system.rs)由 fsh-tools 维护。使用已有 Microsoft windows-sys 0.61.2 绑定。ToolHelp 枚举 Windows 进程，优先按 `-p` 和 `--ppid` 取交集。默认只输出 PID、PPID 和程序名。`-f` 或 `-o start,args` 才读取启动时间和命令行。`jobs` 查看当前 Shell 中的后台任务和管道，一个作业可以对应多个进程。脚本收集命令行前需注意其中可能包含敏感参数。

受控 Python 子进程核对 PID、父进程、UTC 秒、带中文空格的命令行以及退出后空结果。另测 8 次进程退出竞态和 PID 0 的不可读字段。没有匹配项时状态 1。以有限查询权限打开句柄，读取失败或创建时间晚于快照前的时间戳时显示 `?`，不提权。只支持帮助列出的参数，未实现 Unix 用户、TTY、CPU 和 `aux` 格式。

## S234 · df

`df` 只列本机固定盘符。显式路径支持文件、目录、盘符、卷 GUID、移动盘和 UNC。用 GetVolumePathNameW 定位卷，按 GetDiskFreeSpaceExW 返回值分别显示当前用户的 Size、Avail 和卷级 VolumeFree，Used 为 Size 减 Avail。字节模式 `-b` 便于比较，默认 KiB。按参数顺序打印结果，每 26 个路径并发查询，共用 3 秒期限，失败保留其他成功行并返回 1。

实测 C、E 固定卷、F 和 G 移动卷、中文空格文件、跨卷目录联接、卷 GUID、`\\localhost\C$` 及不存在的本机共享。移动卷总量分别为 30,106,075,136 和 311,664,640 字节。配额固定用例中 Size 为 100、Avail 为 20、VolumeFree 为 500，结果 Used 为 80、使用率为 80%。没有修改 NTFS 配额或网络映射。实际限额用户、真正的文件夹卷挂载点和断线网络映射仍需相应环境复验。

## S235 · free

K32GetPerformanceInfo 返回的物理和提交页计数乘以页大小。Used = Total − Available。Free 使用原生 SystemMemoryListInformation 的清零页和空闲页合计。该接口依赖系统布局，读取失败或长度不符显示 N/A。Commit 和 Limit 对应系统提交量及上限，未映射 Linux shared、buff/cache 或 Swap。`-h` 为自动单位，帮助用 `--help`。

本机物理总量 25,283,457,024 字节。通过 ctypes 在同一命令前后直接采样，总量精确比较，其余读数允许超出前后区间 128 MiB 以容纳并发活动。核对字节、KiB、MiB、GiB、自动单位，50 ms 间隔三次采样、非法次数与间隔、断管、Ctrl+C。每次采样立即刷新。

## S236 · less

使用 [Mark Nudelman 的 less 710 发行源码与许可](https://github.com/matrixheaven/fsh/tree/46e7f62d80abc755066dbe288d7d206163b536e2/tools/less)，安装时不联网。MSVC 原生独立程序，保留上游帮助与选项。`-h` 是回滚行数参数。原生帮助包含退格加粗格式，输出到已关闭的管道时上游帮助返回 0，三个 Rust 命令返回 141。普通数据重定向按字节比对，保留 CRLF、NUL、0x1A、0xFF，没有额外终端序列。使用上游 Less License，随包保留 Henry Spencer 正则实现声明。安装目录 SOURCES.txt 列出来源、摘要、修改和许可。

Rust 库 [minus 6.0.0](https://github.com/AMythicDev/minus/tree/e959fd132feee1bee110ab515b397e290e71baa0) 在隔离工程启用 static_output、search，搭配 rustyline 19.0.0。Windows MSVC 编译在 src/search.rs 第 452 行报 E0599，ReadlineError 缺少 Errno。无法进行等价运行对照，未随包分发。

ConPTY 读取一万行 UTF-8 文件，分别使用直接打开、stdin 管道与 fsh 的 `cat | less`。验证空格前翻、b 回翻、搜索定位、40×9 → 14×10 → 50×12 缩放、中文折行、q 退出和父进程输入输出模式及代码页恢复。使用 `LESSHISTFILE=-` 隔离历史。默认交互所用终端为系统 ConPTY，其他终端宿主待独立验证。

## 安装和成本

本轮隔离安装包 2,591,444 字节，未签名。默认仍为 71 个入口，全选 83 个。下表按文件长度记录新增程序，不含文件系统分配与清单。PE 分发版本保持 2.7.0，`less --version` 显示 710。NSIS 仍提示 9000 文件名兼容性警告。

| 载荷 | 字节 | 本轮未签名文件 SHA-256 |
|---|---:|---|
| fsh-system.exe，ps、df、free 共享硬链接 | 331,776 | `c97232ad3fb2ffef71f1d25a944b6a3bfb44c28f82ceeadf5652853d116404b3` |
| less.exe | 488,960 | `59ed02e1d8b35a489be4aa5302e0327f8c887926cc0c6705df254f7b3ead3cd8` |

同机每项启动 11 次，标准输出指向 NUL。计时包含创建、运行、等待退出。表中为耗时和每次进程峰值工作集的中位数。less 测的是版本查询。进程数与系统负载会变化，不据此推断其他机器的速度。

| 命令 | 毫秒 | 峰值工作集，字节 |
|---|---:|---:|
| ps -f -p 父进程 | 7.73 | 4,734,976 |
| ps -f | 12.06 | 4,739,072 |
| sysinfo 单 PID | 12.69 | 8,695,808 |
| sysinfo 全量 | 18.34 | 8,863,744 |
| df | 3.93 | 4,042,752 |
| free | 3.55 | 3,850,240 |
| less --version | 8.38 | 8,306,688 |

[sysinfo 0.40.5](https://github.com/GuillaumeGomez/sysinfo/tree/e416a0ee7009dee5d6f67f77c2ae4eda21c0a1b0) 只作对照。试验程序 246,784 字节，仅含进程查询。关闭默认特性并启用 system，使用 `ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always)` 和 `ProcessesToUpdate::Some` 或 `All`，打印 PID、父进程、启动时间与参数数组。两者格式和错误处理不同。试验与交付均用 opt-level z、fat LTO、单 codegen unit、strip、panic abort。保留 Win32 实现可直接读取原始命令行和独立配额字段，无需引入新 Rust 库。

## 复跑

按[开发步骤](../SETUP.md#开发与复跑)构建两仓和 `target/test-all`。`tests/windows/system28.py` 默认使用相邻 fsh-tools 仓。可通过 `FSH_TEST_MOUNT`、`FSH_TEST_REMOVABLE`、`FSH_TEST_UNC` 指定可信测试路径，通过 `FSH_TEST_SYSINFO` 指向自建对照程序。缺少这些环境变量时仅运行基础用例。

- Windows 主程序 86 项和工具库 36 项单元测试通过。原 71 项产品回归、第二批 100 组 GNU 对照和补全目录检查通过。
- 83 个入口通过清单检查，验证空 PATH、外部优先、来源以及文件、`-c`、单帧 standby 各两种执行方式。CP936、CP65001 下中文各 106 例、英文各 83 例，均为零差异。less 用版本页验证编码，原帮助在安装测试中单独检查。
- 隔离安装器覆盖选择、改选、回滚、卸载、旧版便携升级和卸载后降级。未改用户的安装与 PATH。
- 两仓 `cargo check --locked -j 2 --target x86_64-unknown-linux-gnu` 通过。Linux 未实跑，本批四项仅在 Windows 构建并选装。
