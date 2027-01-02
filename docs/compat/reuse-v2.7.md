# 2.7 第六批 · Rust 实现选型实测

[路线图 S196–S200](../history/ROADMAP-v2.7.md#reuse) · [14 个项目初筛](rust-candidates-v2.7.md) · [原始结果与 SHA-256](reuse-v2.7.json) · [复跑程序](../../tests/reuse/compare.py)

**保留工具仓的 wc、cp 和 diff。** diffy 只参与补丁回归。uu_wc 可独立验证旧 GNU wc 缺少的 `--total=only`。sysinfo 的读数需要按 Windows 语义解释，暂不新增 ps、df 或 free。测试工具单独编译，正式依赖、启动路径、工具选择和安装包均未加入这些候选。

## 比较对象和边界

2027-01-01，Windows x64，Rust 1.100.1 MSVC，Python 3.12。首次基线为主仓 `6ab5c2d` 对应的第四批产物与工具仓 `8f2ed1d`，SHA-256 前缀分别为 `49d80bab33d23aad`、`102b0e952a53b2d4`。固定 Git for Windows 的 GNU coreutils 9.0、diffutils 3.12、patch 2.8.1。直接调用用绝对路径，子进程拿到空 PATH、同一中文空格目录、隔离 HOME 和相同字节夹具。补丁每次恢复原文件，复制每次恢复两端。standby 单独切换 PATH。下表和原始结果均为新候选复跑，核心与工具镜像前缀分别为 `6b0e4960f91b842e`、`1fa09e5999d9e420`。

| 上游提交、提交日期 UTC | 单独构建和直接依赖 | 许可与部署决定 |
|---|---|---|
| [uutils/coreutils 07b76df](https://github.com/uutils/coreutils/tree/07b76df463390fd56856725201ae52df5df0a063/src/uu) · 2026-11-19 | uu_wc、uu_cp 和 uucore 0.13.0，标准 CLI 宏和默认特性。共用 clap、fluent，wc 另用 bytecount、unicode-width，cp 有 filetime、indicatif、walkdir、windows-sys | MIT。保留本地实现。只构建独立参照程序 |
| [diffy 4aa5870](https://github.com/bmwill/diffy/tree/4aa58708a7eef6efd9c1ec04b7af5e53865ec627/src) · 2026-08-31 | 0.5.2，仅 std，hashbrown。关闭 binary 和 color，不解释文件系统操作 | MIT 或 Apache-2.0。仅在测试中用字节接口 |
| [sysinfo e416a0e](https://github.com/GuillaumeGomez/sysinfo/tree/e416a0ee7009dee5d6f67f77c2ae4eda21c0a1b0/src/windows) · 2026-11-30 | 0.40.5，关闭默认集合，仅 system 与 disk。Windows 目标使用 windows、ntapi、libc、memchr | MIT。暂缓进入正式构建 |

以上采用 crates.io 发布版自带的 `.cargo_vcs_info.json` 追溯提交，与初筛时的开发分支分开。独立 [Cargo.lock](../../tests/reuse/Cargo.lock) 锁定传递依赖和校验值。没有修改上游源码，没有把外部二进制或库源码打进发行包。若重新考虑分发，需逐一保留所选许可证及版权声明、核对传递依赖与适用的 NOTICE 和源码义务。

## 哪些差异值得改

### wc 与 cp

wc 的 18 组按状态、stdout 字节、stderr 有无比较。11 组三方相同，6 组本地与 uu_wc 一致，1 组三方均有区别。仅以 GNU 9.0 为目标，换用 uu_wc 修复 0 组、退化 0 组。C 区域的 Unicode 空白分词会从一种差异换成另一种差异。旧版明确拒绝的两个 total 用例单独用已知计数判定。

| 例子 | 工具仓 | GNU 9.0 | uu_wc |
|---|---:|---:|---:|
| `a b 中文\nxyz\n`，C / C.UTF-8 | 4 / 4 | 3 / 4 | 4 / 4 |
| `a \xff b\n`，C / C.UTF-8 | 3 / 3 | 2 / 2 | 3 / 3 |
| `a\u3000b\u00a0c`，C / C.UTF-8 | 2 / 3 | 1 / 3 | 3 / 3 |
| `--files0-from=- -w`，C / C.UTF-8 总计 | 6 / 6，无前导空格 | 5 / 6，无 | 6 / 6，无 |
| `--total=only -w`，C / C.UTF-8 | 6 / 6 | 均拒绝 | 6 / 6 |

其余反例覆盖 CRLF、NUL、65,535 字节后接中文、缺文件。S177 保留中文词数 4。第七批已按流式输入修正 NUL 清单的前导空格问题，C.UTF-8 的该例三方一致。生产代码仍走 PATH，内存管道仅指各工具自身读入和传递数据的实现。单个 CLI 的结果不能证明可嵌入 Shell。

cp 的拒绝、EOF、确认、缺源、禁止覆盖、同文件 6 组三方核对源和目标字节。4 组状态和输出一致，拒绝和 EOF 保持本地与 uu_cp 返回 1、GNU 9.0 返回 0。替换带来 0 项修复和 0 项已测退化。三方另在 `-i` 等待确认时终止单个已知子进程，均保留原文件。未覆盖传输中断电、跨卷复制和特权链接。无新收益，继续用现有 cp。

### diff 与补丁

7 份输入覆盖 CRLF、缺尾换行、中文、NUL、非 UTF-8、空文件和跨多个修改块。每份用本地 diff、GNU diff、diffy 各出一份统一格式补丁，分送 GNU patch 和 diffy 回读，42 次还原成功。另用本地与 GNU 的 `-c`、`-C1` 交给 GNU patch，28 次成功。GNU patch 以 `--binary --batch --fuzz=0` 写临时副本，逐字节比对目标。无可修复的内容差异或已测退化，保留上下文头部格式差异。故意损坏的补丁被 diffy 拒绝，原文件未改写。

[测试适配器](../../tests/reuse/src/bin/patch_bytes.rs) 只把补丁应用于调用方给出的字节，忽略头路径。diffy 解析和应用各自返回错误，匹配逻辑允许偏移，因此以输出字节为准。审阅的源码目录未见 unsafe，范围和解析已有专项测试。库没有注入式取消回调，输入和结果需要驻留内存，测试由进程超时保护。仅保留为统一格式的第二校验器。上下文格式仍依赖独立 patch，不新增 patch 或 diff3 applet。

### 系统读数

空 PATH 下 ps、df、free 分别返回 127。[最小样例](../../tests/reuse/src/bin/read_system.rs) 连续刷新三轮，分别与调用进程 PID、Win32 物理内存和固定卷读数核对。sysinfo 的进程、内存、磁盘入口分明。Windows 分支经 unsafe 访问系统 API，Process32 快照拥有独立句柄，磁盘枚举可能扫描多个本地卷。缺失字段与查询失败不能统一解释为 0。未测非 Windows、磁盘配额或管理员状态。三项分别暂缓。

| 工具 | Windows 实测与限制 | PowerShell 可用命令 |
|---|---|---|
| ps | 三次读到调用者 PID 和映像，PID 4 可见但无映像路径。指定 PID 仍有快照成本，刷新中位 14.494 ms | `Get-Process -Id $PID` |
| df | 卷总量一致，邻近卷余量最大差 20,480 字节。源码 [GetDiskFreeSpaceExW](https://github.com/GuillaumeGomez/sysinfo/blob/e416a0ee7009dee5d6f67f77c2ae4eda21c0a1b0/src/windows/disk.rs#L283-L301) 使用第四参数的卷空闲量，忽略第二参数的调用者可用量。本机两者相同。枚举中位 904 µs | `[IO.DriveInfo]::new('C:\') \| Select-Object TotalSize,TotalFreeSpace,AvailableFreeSpace` |
| free | 物理内存总量一致，可用量与前后较近的 Win32 读数相差至多 8,130,560 字节。Windows [free_memory 与 available_memory](https://github.com/GuillaumeGomez/sysinfo/blob/e416a0ee7009dee5d6f67f77c2ae4eda21c0a1b0/src/windows/system.rs#L352-L365) 共用同一读数。刷新中位 327 µs | `Get-CimInstance Win32_OperatingSystem \| Select-Object TotalVisibleMemorySize,FreePhysicalMemory`，单位 KiB |

## 长驻、取消和回退

- [uucore 入口](https://github.com/uutils/coreutils/blob/07b76df463390fd56856725201ae52df5df0a063/src/uucore/src/lib/lib.rs#L228-L255) 设置 SIGPIPE、panic 和本地化，进程级退出。[编码识别](https://github.com/uutils/coreutils/blob/07b76df463390fd56856725201ae52df5df0a063/src/uucore/src/lib/features/i18n/charmap.rs#L41-L60) 用 OnceLock 读取首次环境。wc 的内部 Reader 分层清楚，但设置和计数路径未提供完整公开注入接口，实际锁定标准输入输出。UTF-8 Reader 在校验后有 `from_utf8_unchecked`，跨缓冲和异常序列必须留测。cp 有错误类型和独立平台模块，Windows 有短写与中断测试，交互确认仍用进程 I/O。两者都不适合直接嵌入，需要绕开全局配置、标准流和退出路径。保留外部进程边界，无长期私有补丁。
- [standby](../../src/main.rs) 规定每个 worker 只接一帧。一个客户端连续发送 1,000 帧，先等 FSHR，再交替 C 与 C.UTF-8、切换两个隔离 PATH。996 条管道核实 `command -v wc`、帧号、区域和结果。4 次超时均返回 124，子进程在 1 秒内清零，未写出后续文件，下一帧正常。第 100 至 1,000 帧客户端句柄 164、线程 4，私有字节增量 28,672。抽样的四个就绪 worker 各 64 个句柄、3–4 个线程，私有字节 708,608–749,568。分别采样，未把不同 worker 当成长驻的同一进程。
- 同一测试进程调用 diffy，重复 1,000 轮非法补丁解析和合法补丁应用。第 100 至 1,000 轮句柄 45、线程 1，私有字节增量 8,192。回归阈值分别允许多 4 个句柄、3 条线程和 4 MiB 私有字节，防止持续累积。没有将此结果外推至 uu_wc 或 uu_cp 的进程内调用。
- wc 参照只在指定目录内存在，切回工具仓路径后核实命中恢复。移除测试构建目录即可撤掉候选。diffy 不可用时保留原 GNU patch 复核路径。生产端无选择开关、后台采样、额外 DLL 或首屏初始化，首屏数据由第五批独立测量。

## 成本与复跑

静态 CRT、`opt-level=z`、fat LTO、单代码生成单元、strip、panic abort。独立空目标目录离线编译四个程序用时 38.71 秒。wc 762,368、cp 904,704、patch_bytes 269,824、read_system 259,072 字节。上游未改动。测试 workspace 内 Cargo 会合并公共依赖的特性。独立 CLI 大小不能推算嵌入后的体积增量。

本轮与其他测试同机并行，绝对耗时受主机负载影响。九轮交错 `wc -w`，统计从启动到收完输出和退出的墙钟中位，含管道传输。空输入本地 10.120、GNU 23.723、uu_wc 9.576 ms。4 MiB ASCII 本地 15.826、GNU 47.423、uu_wc 27.012 ms。uu_wc 空输入有优势，但本次大输入耗时约为本地 1.71 倍。无依据更换常用路径。测试程序不上线，首屏不额外归因。

```powershell
$manifest = 'tests/reuse/Cargo.toml'
$target = 'target/verify27/reuse'
# 仅首次准备固定依赖需要联网，已有缓存可跳过
cargo fetch --locked --manifest-path $manifest --target x86_64-pc-windows-msvc
cargo build --manifest-path $manifest --locked --offline --target-dir $target --release -j 2
python -B -X utf8 tests/reuse/compare.py target/release/fsh.exe ../fsh-tools/target/test-install/bin --json "$target/candidate.json"
```

需本地预备完整工具 bin。参照目录默认 `C:\Program Files\Git\usr\bin`，可通过 `--gnu` 指定。`--rust` 可选另一份锁定构建。程序记录全部摘要、时间样本、字段和计数器。只比较同版本结果，测试程序的 PE 时间戳可能改变摘要。
