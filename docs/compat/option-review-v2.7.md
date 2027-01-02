# Windows 工具差异复核 · S174–S179

> 拆分前的历史报告。旧审计脚本已归档。如需复现，请使用 `git worktree add --detach ../fsh-audit ee2f4ae` 后在该目录构建并运行。

[逐项表](option-review-v2.7.csv) · [实际字段](option-evidence-v2.7.json) · [复跑脚本](https://github.com/matrixheaven/fsh/blob/ee2f4ae/tests/compat-edge/review27.py) · [返回路线图](../history/ROADMAP-v2.7.md#audit)

2027-01-01，Windows 11 x64，NTFS。先用 `ec66c31` 对照 2.6 留存的 707 组观察和各自差异字段，全部复现。再用源码提交 `917fc2a` 的 Release 同机复跑。大小 5,137,920 字节，SHA-256 见实际字段文件。未更改产品版本、发布包或本机安装。

## 如何查一条记录

以 `cp -b` 为例，在 CSV 查同名 ID，原用例表行号对应提交 `405b347`。对照[原始快照](option-effects-v2.6.json)、[原差异](option-diffs-v2.6.json)与 JSON 的 `records["cp -b"]`。后者给出命令、十六进制 stdin、当前差异字段、fsh 与参照。普通记录数组依次为状态、stdout、stderr、文件变化。文件项含内容、链接数以及适用时的修改和访问时间。此例新目标时间为 new，旧目标的字节与旧时间保留在 b~。失败保护见 files 与 Rust 测试 `cp_short_and_interrupted_writes`。

沿用[2.6 固定参照](applet-v2.6-refs.json)和[隔离夹具](https://github.com/matrixheaven/fsh/blob/ee2f4ae/tests/compat-edge/option_effects.py)。长输出用摘要，压缩流记头字段、解压校验与长度。隐藏临时路径和外部 ls 账户名，版本号的实际值另存 measurements。host 的 ref 为空，独立证据见 host、lifetime。额外验证组仅存本次观测，复跑时对时钟、PID 等动态量检查关系。CSV 只作核对，不提供可执行命令。

## 计数与结论

| 原始分组 | 条数 | 修复后字段一致 | 保留差异 | 受阻 |
|---|---:|---:|---:|---:|
| S175 退出码 | 11 | 0 | 11 | 0 |
| S176 文件 | 14 | 12 | 2 | 0 |
| S177 输出 | 28 | 1 | 27 | 0 |
| S178 诊断 | 88 | 4 | 84 | 0 |
| S179 本机 | 23 | — | 19 项另有验证 | 4 |

- 原 684 个外部样例中，543 个原有一致项全部保持，新增 17 个一致项，合计 560 个。余下 124 个有解释的差异。字段一致包含双方拒绝的情况。
- 164 条的处理状态为已修复 17、确认保留 143、受阻 4。结论为 compatible 23、equivalent 86、platform-specific 26、partial 13、recognized 2、unsupported 10、unverified 4。状态按原差异是否消除划分，部分改善仍有差异的项目保留在表中。
- [933 项能力索引](applet-v2.6-options.csv)维持历史分级。controls 对 13 项仅识别参数比较有无开关的输出、状态及文件，对 24 项不支持参数检查失败诊断和无意外写入。单个样例结果不升级整项能力。普通 tee 写入相同无法证明中断处理生效，仍交 S203。
- Rust 本地 252 项通过。另跑历史固定集 A 106 项中一致 91、缺参照 2，B 71 项中一致 14、缺参照 2，C 12 项中一致 11、缺参照 0。固定集无新增超出允许范围的差异。独立新样例不回填这些分母。

## 影响脚本的决定

**分支与进程。** branches 的 0 表示 fsh，1 表示 PortableGit。四种交互拼写分别输入 y、n、EOF，并运行普通命令、set -e、if、&&，共 96 组。另用 ConPTY 输入 n。拒绝与 EOF 仅提示一次，保留源和目标，fsh 返回 1，coreutils 9.0 返回 0。保留项目既有 cp 9.7 回归约定，未安装 9.7 另测。使用 if 处理失败并检查目标，不应把所有错误当作主动取消。timeout 的 KILL 使 Python 进程与子进程退出，两种 Shell 的 $? 均为 137，MSYS 最后直接启动程序时 Windows 观察值为 2304。

**权限与扩展。** mkdir 的有效模式会创建目录，Windows 沿用 DACL，无法保证 0700。9.0 本机创建后报告无权改模式。无效模式在创建前拒绝。ls 裸 --color 和 always 返回 2，auto 与 never 无色，终端及重定向分别验证。dos2unix、unix2dos 的 --stdout 为内置扩展，外部 7.5.7 返回 1，内置保持源文件且不重复插入 CR。

**文件与时间。** Windows 普通 cp 现在写入新修改时间，依赖旧时间戳的构建改用 `cp -p`、`cp -a` 或 `--preserve=timestamps`。分别验证备份、硬链接、只读、同一文件、深层失败与目录联接环。裸 reflink 和 always 在创建或截断前拒绝，9.0 的失败样例留下空目标。touch 先读元数据，目标两种时间达到 100 ns 精度，fsh 保持参照源原时间，MSYS 样例源 atime 改变。

**词数。** 对 `a b 中文` 加换行和 `xyz`，C 区域下 fsh 按非空白字节串计 4，9.0 计 3。保留 fsh 的字节计词规则，避免中文整词消失。有效中文建议 `LC_ALL=C.UTF-8 wc -w`，双方均为 4。独立非法字节 0xff 在两种区域仍有差异，依赖计数前需校验编码。NUL 清单多列改为按总字节宽度对齐。

**大小与属性。** du 读取 Windows FileStandardInfo，按卷号和文件 ID 去重，含隐藏子树。实测稀疏文件逻辑 8,388,609 B、分配 65,536 B。小文件先累计分配字节再换算，MSYS 按每个文件取整，本例目录为 1 对 3 KiB。分配信息不可读时回退逻辑长度，文件 ID 不可读时可能重复计数。ls 长格式使用真实链接数，账户与组未知时显示 ?，避免逐项域查询。需要账户名用 `stat -c '%U %G' FILE`。普通数据文件按只读属性映射 444 或 666，不能用于判断实际 ACL 或可执行性。

**格式与压缩。** 两个上下文 diff 头日期格式不同，独立按行号应用样例补丁后均还原目标。七个版本输出核对内置身份和 Cargo 版本。36,864 B 输入经 gzip --fast、-2、-3 得到 317、119、119 B，GNU 1.15 均为 229 B。头、CRC、ISIZE、双向解压与截断拒绝通过。behavior26 复测 rsyncable 尾部重对齐和 synchronous 文件写入，未模拟物理断电。

**诊断。** 80 个别名样例逐条比较包装器、外部显式 grep 方言、内置显式方言和内置别名。仅包装器多一行弃用警告，含冲突时状态 2、无匹配 1、缺文件、-q 与 -s。校验和 -w 补回汇总，mktemp -q 保留参数错误且抑制创建失败。ln -T 与 gzip -v 保留措辞差异。gunzip -v 缺比率，sort -c 缺文件与内容但报告首个乱序行号。

**独立证据。** uname 的机器字段核对 GetNativeSystemInfo，其余按 Windows_NT、受控 COMPUTERNAME、10.0、Windows、Msys 的兼容映射逐项检查。10.0 不是实际构建号。stat 创建时间核对 Python 与外部 stat 的 UTC 读数，无法提供出生时间时的 - 和 0 仅核对源码。tail 按句柄跟随原文件，按名称重试时跟随新文件，等待每一阶段可观察后再推进，五行各一次，结束后回收进程。快速截断又写回原长度的情形未覆盖。

**权限缺口与新增差异。** ln 四种符号链接拼写均由独立操作复现 WinError 1314，拒绝无残留。有权限时的链接创建、相对目标和 cp -d 符号链接复制尚未实测，需在允许创建符号链接的 NTFS 环境复跑。PortableGit 的 ucrt64/bin/envsubst.exe（GNU gettext-runtime 1.0，哈希见 JSON）补齐两种变量列表对照。重复、转义、缺参、空白名单均有样例。额外正文样例发现 GNU Windows 版输出 CRLF，fsh 保持 LF，已分别留存原始输出，未改动变量列表的比较口径。

## 本机复跑

使用 Python 3.12、与清单哈希相同的 PortableGit、target/s56-jq-ref/jq.exe，以及可使用 ConPTY、硬链接、稀疏文件和目录联接的 Windows 环境。运行器写入 target/review27，不改文档。

```powershell
cargo test --locked -j 2 -- --test-threads=1
cargo build --release --locked -j 2
$exe = 'target/release/flash-sh.exe'
python -B -X utf8 tests/compat-edge/review27.py $exe
python -B -X utf8 tests/compat-edge/option_effects.py $exe --reviewed --compare --id 'cp -b'
python -B -X utf8 tests/compat-edge/behavior26.py $exe --jq target/s56-jq-ref/jq.exe
python -B -X utf8 tests/compat-edge/applets26.py $exe --jq target/s56-jq-ref/jq.exe --pinned --out target/review27/historical
```

review27 可单独指定 matrix、extra 或 ledger。option_effects 不加 --reviewed 时仍与 2.6 原始快照比较。新差异须单独核对，禁止用本机输出覆盖旧基线。
