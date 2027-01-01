# 第七批 · Windows 工具回归与适用边界

[Roadmap 2.7](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.7.md#tools) · [离线脚本](../tests/workflows27.py) · [独立参照](https://github.com/matrixheaven/fsh/blob/main/docs/compat/reuse-v2.7.md)

2027-01-01 在 Windows x64 10.0.26300.10251、NTFS、Ryzen 7 9850X3D（16 个逻辑处理器）、Python 3.12.10 上，**22 项中 21 项通过，1 项跳过**。当时以普通权限运行，已复核符号链接被拒绝时的提示和旧目标。[S206 后续复测](#s206-复测)使用单独的 2.7.0 安装构建。工具仓另有 33 项 Rust 单测通过。Linux 仅做 x86_64-unknown-linux-gnu 交叉检查。

| 输入文件 | SHA-256 |
|---|---|
| fsh.exe | `6b0e4960f91b842e66a8d7a538607a50d49e3c0869c9b843f800c462cabd7725` |
| fsh-tools.exe | `1fa09e5999d9e4209af8b856e4080ced5bc8c959b110b48c350a3041e3c85100` |

## 在自己的机器复跑

假设主仓在相邻的 `../fsh`，已生成 release 核心，Cargo 依赖已缓存。在工具仓的 PowerShell 执行以下步骤。独立 wc 只在测试目录构建，未加入生产依赖。

~~~powershell
cargo test --offline --locked -j 2 -- --test-threads=1
cargo build --release --offline --locked -j 2
cargo build --release --offline --locked -j 2 --manifest-path ../fsh/tests/reuse/Cargo.toml --bin wc --target-dir target/reference
$checks = @(
  '../fsh/target/release/flash-sh.exe', 'target/release/fsh-tools.exe',
  '--jobs', '../fsh/tests/windows', '--wc', 'target/reference/release/wc.exe'
)
python -B -X utf8 tests/workflows27.py @checks -v
# 只跑其中一组
python -B -X utf8 tests/workflows27.py @checks -v -k s201
~~~

将 `s201` 换为 `s202` 至 `s208` 可单独复跑各节。脚本在临时目录复制镜像，按 [tools.txt](../tools.txt) 建立独立入口。每项工具测试使用带中文和空格的独立工作目录、HOME 和限定到临时 bin 的 PATH。主仓交互脚本需要 Python 等宿主程序，运行时将临时 bin 放在原 PATH 首位。

`--unc` 只接受用户指定的可信共享目录，仅读取该目录自身的元数据。未传时跳过，不会扫描网络。本次显式指定已有 SMB 回环共享上的测试目录。缺少 `--wc` 或 `--jobs` 时脚本会标出相应跳过项。要使用其他工具，可直接指定其绝对路径，也可把所在目录放到 fsh 的 bin 前，再用 `hash -r` 和 `type -a sort` 等命令核对来源。

## S201 · sort 的资源选项

以 500,000 条共 3,500,000 字节的清单核对 Python 排序结果，观察指定目录的临时文件。下表是两次运行中采样到的进程总线程数和第二次的峰值工作集。线程计数来自 Toolhelp 快照，包含系统线程，短时工作的线程可能漏采。内存由 GetProcessMemoryInfo 读取。

| 选项 | 线程峰值，第一轮 / 第二轮 | 工作集峰值，字节 | 指定目录有临时文件 |
|---|---:|---:|---|
| `--parallel=1` | 4 / 3 | 22,908,928 | 否 |
| `--parallel=2` | 4 / 5 | 24,670,208 | 否 |
| `--parallel=8` | 9 / 11 | 24,817,664 | 否 |
| `-S1M -Truns` | 4 / 3 | 7,471,104 | 是 |

`--parallel` 限制内存排序工作线程，实际数受输入规模和可用处理器限制。显式 `-S` 或 `-T` 启用单线程分块排序和成对归并。默认目标 8 MiB，裸数字按 KiB，支持 b、K、k、M、G。保留最后指定的临时目录。超长记录、索引、排序和缓冲区会额外占内存。归并时旧块和新块会同时占盘。

另用 9,000 条带重复键的记录校验稳定性、数字键、去重、NUL 和无末尾换行，覆盖德语小数逗号、预排序归并和乱序检查。杀掉正在写临时块的进程后，目录恢复为空。[短写与盘满单测](../src/applets/text/sort/spill.rs) 用一次只写一个字节的限额写入器触发 StorageFull，未填满真实卷。

反例为 `--parallel=0`、`-S0` 和 `--buffer-size=100%`，均返回 2。临时目录无效导致写块失败时，旧输出保留。最终 `-o` 仍是直接覆盖，写目标期间失败可能留下部分内容。需保护原文件时先写同卷新文件，成功后再替换。要按物理内存百分比分配或轮换多个目录，可选 GNU sort。

## S202 · 字节、字符和屏幕列

`中文\té\r\n中a` 中的重音为组合字符。C 与 C.UTF-8 下都得到 16 字节、3 词、最大行宽 9，字符数分别为 16 和 9。cut 的 `-b` 总按字节，`-c` 在 UTF-8 下保留完整的中。tr 的 ASCII 映射和 uniq 的首列比较保持其他原始字节。UTF-8 下 fold 保留组合字素并按列换行，`-b` 和 C 仍按字节。expand 的 128 KiB 边界不拆坏中文。rev 按字素反转并保持 CRLF，遇非法字节返回 1。

S177 的中文样例 `a b 中文\nxyz` 在两个区域都计 4 词。GNU wc 9.0 在 C 下计 3，C.UTF-8 计 4。非法字节的词数也可能不同。stdin 的 NUL 清单按流式输入输出，无前导填充，文件清单仍按预估宽度对齐。A101 两份文件共 4 行 10 词 38 字节，`wc --total=only` 输出 `4 10 38`，再加 `-w` 仅输出 `10`。独立 uu_wc 0.13.0 的两项输出逐字节一致，GNU 9.0 拒绝该选项。依赖 GNU 特定版本的非法字节或区域语义时请固定其版本和 LC_ALL。

## S203 · 大记录和慢消费者

输入含 1 MiB 长行、NUL 和第二条记录。消费者延迟开始，每次只取 4,093 字节。逐字节验证 cat、head、tail、tac、paste、nl 和 `split -b 100K` 拼回结果。下游提前关闭时 tee 返回 141，`tee -p` 仍写完整副本并返回 0。短读和阻塞由真实管道覆盖，底层单次写入长度无保证，强制短写注入只在 Rust 单测中进行。

| 命令 | cat | head | tail | tac | paste | nl | split | tee -p | tee |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 峰值工作集，字节 | 5,685,248 | 5,279,744 | 5,341,184 | 8,318,976 | 7,299,072 | 8,564,736 | 5,603,328 | 5,185,536 | 5,185,536 |

ConPTY 中普通 tee 遇 Ctrl+C 退出，`-i` 和长名继续接收第二行，两行均写入文件。截短后 `tail -f` 与 `-F` 都重新读，重命名后前者继续旧句柄，后者改读新名称并等待删除后的重建。

tac 对可定位的普通文件按 256 KiB 倒读并拼接跨块记录。正则分隔或不可定位输入可能整份驻留内存。paste、nl 等按行处理仍受最长记录影响。拆分结果需留出全部输出的磁盘空间。面对超大管道，可先落到受控临时文件再倒读，或改用具备磁盘暂存的 GNU tac。

## S204 · 比较、校验和生成

cmp、diff 的相同、不同、缺文件分别返回 0、1、2。脚本从统一补丁的上下文和变更行分别还原两端。主仓[独立补丁回读](https://github.com/matrixheaven/fsh/blob/main/docs/compat/reuse-v2.7.md)另用 GNU patch 和 diffy 实际应用补丁。comm、join 核对公共列和输出列，`--check-order` 遇乱序返回 1。

对 0 到 255 的字节序列验证 base64 双向转换、md5sum 与 sha256sum 生成和清单复读。坏摘要返回 1 并报告 FAILED，严格模式拒绝坏行。od 验大小端。seq 验补零与零步长错误，expr 除零返回 2，shuf 抽查数量、范围和不重复，yes 遇提前断管返回 141。需要应用补丁可选独立 GNU patch。需要符合其他实现特定格式时可显式调用对应 coreutils。

## S205 · Windows 文件属性

同一个 7 字节文件的两个硬链接有相同的 `ls -i`、`stat %i` 和 Python 文件号，`test -ef` 为真。du 默认去重，`-l` 计 14 字节，`--time` 取子树最近修改时间。稀疏文件逻辑大小为 8,388,609 字节，实际分配更少。超过 260 字符的路径可读。SMB 回环共享目录的 ls 和 stat 文件号均与 Python 一致，未跨机器测网络故障。

`ls --color=auto` 在 ConPTY 标出目录颜色，重定向不着色。`ls -l` 的用户和组显示 `?`，`stat -c '%U %G'` 单独查询。普通可写文件的 666 是映射值，`test -x` 对夹具普通文件为假、对真实 ls.exe 为真。临时目录拒绝读取时，ls 返回 2、du 返回 1，测试结束还原 ACL。要核实 Windows 实际权限，请使用 `Get-Acl` 或系统 icacls.exe。

## S206 · 换行和链接

dos2unix、unix2dos 的 `-n INPUT NEW_OUTPUT` 每次接受一对文件，保留 UTF-8 BOM、中文和末行换行状态。先写同目录临时文件，再用硬链接发布新文件，要求卷支持硬链接。`--stdout` 可用于只读转换。输入输出相同、目标已存在、含 NUL 或非法 UTF-8 都返回 1，不覆盖目标。需要其他编码时可显式选用上游 dos2unix，并先确认覆盖策略。

basename、dirname、realpath、readlink 覆盖 NUL 和缺失组件，cygpath、winpath、unixpath 覆盖盘符列表及 UNC 往返。目录联接回指父级时 `du -L` 返回 1。对有效和断开的目录联接分别用 `touch -h` 更新联接自身，原目录时间未改变，断开后也未重建目标。

硬链接共享同卷文件内容，目录联接针对目录，复制会产生独立副本。`ln -s` 不会自动改用其中任何一种。

### S206 复测

2027-01-02（UTC+8），Windows x64、NTFS、Python 3.12.10，使用同一套本地安装的 2.7.0 文件。以下结果仅覆盖 [S206 的四项测试](../tests/workflows27.py)，保留上方旧构建的整套工作流计数。

| 输入 | SHA-256 |
|---|---|
| fsh.exe | `b22ddcfd5f003e15ba5356a3774c43f5ea672842a98c390009608a416c8f9a5f` |
| fsh-tools.exe | `bf23b11e8d794b113f59817d795df7ad5cb15baca3bef64508c698025da72a86` |

在工具仓运行。第一条用普通权限。第二条只在具备创建符号链接权限时运行，两个命令使用相同的程序路径。

~~~powershell
$root = "$env:LOCALAPPDATA\Programs\fsh"
python -I -S -B -X utf8 tests/workflows27.py "$root\fsh.exe" "$root\bin\fsh-tools.exe" -v -k s206
python -I -S -B -X utf8 tests/workflows27.py "$root\fsh.exe" "$root\bin\fsh-tools.exe" -v Workflows.test_s206_symlink
~~~

- 普通权限下换行转换、路径和目录联接三项通过。系统探针返回 WinError 1314。`ln -sf missing link` 返回 1 并提示开发者模式或所需权限，原普通文件仍含 `keep`。此时成功分支标记为跳过。
- 仅为 `test_s206_symlink` 临时提权，结果为 `ok`，无跳过。`ln -sf` 将旧文件替换为指向缺失目标的真实符号链接。`readlink -z` 返回目标和 NUL。`touch -h` 更新断链自身的修改时间，未创建缺失目标。
- 对指向现有文件的 `ln -s` 链接，核对链接类型及文件身份。`touch -h` 将链接修改时间设为 1600000000，源文件仍为 1500000000，内容仍为 `keep`。删除测试目标后再次将链接修改时间设为 1700000000，目标保持缺失。
- 对断链和自指链接，`realpath -e`、`readlink -e` 均返回 1。`readlink -z` 可以读出自指链接保存的目标 `cycle`。

## S207 · 系统和环境

纽约夏令时切换点从 01:59:59 -0500 跳到 03:00:00 -0400。sleep 覆盖正常等待、非法时长和 ConPTY 中断。清空环境后 `env -i` 只能直接找到指定绝对路径的夹具，按名称启动 printenv 返回 127。envsubst 只替换白名单中的名称。

SystemRoot 与 SYSTEMROOT 启动时均可读，分别赋值后 Shell 保留两份值，按该顺序导出后 Windows 子进程的两种拼写都读到第二个值。配套 printenv 接收 Shell 风格 PATH，原生 Python 实测收到 Windows 分号列表。hostname 和 uname 对照主机读数。whoami 优先从 USERNAME、USER、LOGNAME 取值，可被环境覆盖，身份核实请使用系统 whoami.exe 的完整路径。

`nproc --all` 与 Python 的 CPU 数一致，OMP_NUM_THREADS=4、OMP_THREAD_LIMIT=2 得到 2，忽略过多时至少返回 1。未验证容器或 Job Object 的 CPU 限额。mktemp 的文件和目录均实际存在，父目录缺失时返回 1。

## S208 · 作业寿命和键盘

`timeout --foreground` 明确拒绝并返回 125，后面的命令不启动。缺命令返回 127，普通超时返回 124，保留 TERM 状态时返回 143，KILL 或超时升级返回 137。忽略 TERM 的夹具只收到各一次 TERM 和 KILL 诊断。

nohup 的输出已重定向时保持管道和原退出码。直接在 ConPTY 运行时，关闭宿主后仍成功向 nohup.out 追加第二行。父命令结束后检查两级子进程句柄均已结束，独立哨兵仍在运行。Windows Job 继续约束后代，不承诺跨宿主策略常驻。

主仓 interactive_v14、interactive_v21 jobs、partial_v22 jobs 覆盖协作 read、原生后台进程、已退出未读取作业、两次 exit、Ctrl+D、wait 和输入归属。原生作业的 fg 仍只能等待，无法重新接管键盘。要使用 POSIX 前台进程组与完整终端控制，可选 WSL 中的 Bash 和 GNU timeout。需跨登录会话常驻的 Windows 任务可用计划任务。
