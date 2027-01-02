# S221 · Windows 工具固定集复跑

[共同验收](../history/ROADMAP-v2.7.md#release) · [分项结果与文件摘要](history-v2.7.json) · [参数差异原表](option-review-v2.7.csv) · [Rust 候选实验](reuse-v2.7.md)

2027-01-01，Windows x64 MSVC，Rust 1.100.1，Python 3.12。冻结的核心 `6b0e4960f91b842e`，工具镜像 `1fa09e5999d9e420`。名称用 SHA-256 前缀标识。对照组为第四批 `49d80bab33d23aad` 和 `102b0e952a53b2d4`。两组分别运行。参照为[原始 PortableGit 与 jq 哈希清单](applet-v2.6-refs.json)。未运行 Linux 实机。

## 各组独立计数

| 套件 | 活跃用例 | 比较字段相同 | 仍有差异 | 无同版参照 |
|---|---:|---:|---:|---:|
| A 历史 | 106 | 92 | 12 | 2 |
| B 边界和错误 | 71 | 14 | 55 | 2 |
| C 正常和组合 | 12 | 11 | 1 | 0 |
| 707 个逐参数样例 | 707 | 560 | 124 | 23 |

- A/B 缺失的固定参照为 envsubst 和 rev。额外环境验证单独使用 ucrt64 下固定的 envsubst。原有 A005、A098、B005、C001 随 chmod 退役。B 包含对错误的不同处理，不能把字段相等的比例当作功能覆盖率。
- awk 与固定 GNU Awk 5.4.2 对跑，61/61 例的状态、stdout 和 stderr 字节相同。两侧使用分开的临时工作目录，三份 `/tmp/awkg*.txt` 夹具改为各目录内的相对文件名，避免主机残留文件影响对照。另测 CSV 5/5，比较状态、stdout 字节和 stderr 是否为空，覆盖多行记录、引号、CRLF、末行、跨文件、FS/RS 和 split。
- 原 543 个一致项逐项与旧快照相同。另 164 项中，163 项与第二批逐字段相同，1 项 `ls --color` 按下表重新断言。707 例中只有 stderr 不同的 84 项，只有 stdout 不同的 28 项，含状态不同的 10 项，含文件不同的 2 项。未合并这组与 A/B/C 的重叠样例。
- 补测 8 组全部通过，含 37 组选项对照、96 组确认或拒绝后的脚本分支、文件保护、诊断、数值与字节、主机读数、ConPTY 和进程清理。四种 tail 跟随模式均按约定读取。两种 timeout KILL 拼写均返回 137，分别确认两级 PID 清零。4 个 ln 符号链接项仍只验证 WinError 1314 和拒绝后无残留，成功分支需有权限的 Windows 环境。

## 相对第四批的变化

| 编号 | 对照与解释 |
|---|---|
| A014、A066 | 两个 `-n` 新文件用例均成功且内容与参照一致，GNU 向 stderr 额外输出转换提示 |
| A034 | `ls -i` 已输出文件编号。不同临时目录的两个文件具有不同编号，原始字节比较继续计差异。独立对照同一文件的 `st_ino` 通过 |
| A086 | `ls --color=always -d sub` 给目录加上 ANSI 蓝色，固定 MSYS 参照无颜色。双方返回 0 |
| A095 | `du --time sub` 的退出码、时间与内容本轮一致，A 组比第四批多 1 例一致 |
| 707 中的 `ls --color` | 从状态 2 的拒绝变成状态 0。以精确字节检查目录 `deep` 的蓝色及复位符、普通文件 `x` 无颜色、stderr 为空。GNU 无颜色，差异缩至 stdout |
| 37 组开关对照 | 同步检查新文件转换、目录时间、文件编号、普通文件颜色。`timeout --foreground` 现在明确拒绝并返回 125，去掉开关的对照正常运行。tee 忽略中断和排序资源使用另见第七批 |

冻结前一版的首轮并发对跑中，GNU `timeout --kill-after 0.05 0.05 sleep 3` 一次返回 Windows 观察值 2304，工具仓为 124。对 GNU 的长短拼写分别单独重复 8 次均为 124。该版复跑及本次冻结候选的完整 707 例两侧均返回 124。保留原严格状态断言，未增加 2304 的例外。计时相关测试受主机负载影响。

## 复跑

使用带完整历史的主仓、相邻工具仓、完整的临时安装和上述已固定参照。系统 PATH 中 `bash.exe` 须来自该 PortableGit 的 bin 目录。保留 [ee2f4ae 的审计代码](https://github.com/matrixheaven/fsh/tree/ee2f4ae900d5b0c95159acf011cd30072536a01c/tests/compat-edge) 在 Git 历史中。[适配程序](../../tests/reuse/history.py) 仅提取到 target。它锁定旧用例、选项索引和参照，在临时副本中切换安装入口、候选 PATH 和上表列出的新行为断言。原始快照不改动。

```powershell
python -B -X utf8 tests/reuse/history.py target/release/fsh.exe ../fsh-tools/target/test-install/bin --out target/verify27/candidate-history
```

如核对第四批，使用对应旧版 fsh.exe 和 71 个同版工具入口，另给 `--previous` 与独立的 `--out`。候选 PATH 只含指定 bin。测试原生 Python 子进程时额外加入其所在目录。脚本检查 71 个入口与镜像摘要相同，bin 上级的 fsh.exe 与指定核心摘要相同。各次运行的完整文件树、诊断和系统路径只存于输出目录的 `target/audit26` 和 `target/review27`。公开结果省略用户名和本机路径。
