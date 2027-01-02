# 2.8 第六批 · 归档命令与解包边界

[路线图](../ROADMAP-v2.8.md#batch-6) · [安装](../SETUP.md) · [工具源码](https://github.com/matrixheaven/fsh/tree/d8c1c1a0aa3757b590a69a4a8e5981688835bba9/src/applets/archive) · [来源](https://github.com/matrixheaven/fsh/blob/d8c1c1a0aa3757b590a69a4a8e5981688835bba9/sources.json) · [再分发声明](../../THIRD_PARTY_LICENSE_TEXTS.txt)

四个入口默认关闭，单选任一项会安装 965,120 字节的 `fsh-archive.exe`，其余选中项只增加硬链接。删除组内最后一个入口时移除共享文件。Shell 不链接归档库。安装器追加用户 PATH，系统目录排在前面时直接运行 `tar` 会执行系统版本。用 `type -a tar` 和 `fsh --doctor --find 7z` 确认来源。静态补全保留外部程序的选项，交互及 `--live` 按命中的提供者筛选。

## 常用操作

```bash
tar -cf project.tar.xz -C src .
tar -tf project.tar.xz
tar -xf project.tar.xz -C restored
tar -czf - src | tar -xf - -C copy
zip -r project.zip src
unzip -l project.zip
unzip -t project.zip
unzip -n project.zip -d restored-zip
7z a project.7z src
7z l project.7z
7z t project.7z
7z x project.7z -orestored-7z
```

创建时传相对路径，输出必须为新文件。`-` 表示标准流，读取标准输入时先限量落到临时文件，完成校验后才发布。返回 0 表示成功，普通失败为 1，已处理的取消为 130，断管为 141。请不要在参数中提供真实口令，操作系统和 Shell 历史可能保留命令行。

| 能力 | 本次采用的实现与已验行为 | 边界与选型 |
|---|---|---|
| tar 创建、列表、解包 | tar-rs 0.4.47，PAX path、长中文名、空目录、普通文件修改时间、包内硬链接。`z/J/j` 或创建时按后缀选择 gzip/xz/bzip2，读取自动识别 | 与 Windows bsdtar 3.8.9 双向互读。独立 PATH 程序便于空 PATH 和统一回滚，无需分发另一份 bsdtar 或勾选压缩命令。符号链接只列举，不恢复。没有 ACL、属主、目录时间或全部 PAX 字段还原 |
| ZIP 创建、列表、测试、解包 | zip-rs 9.10.1，Store/Deflate，中文路径、DOS 时间按 UTC 字段往返，2 秒精度。Python 强制 Zip64 本地头和 Zip64 尾记录分别回读 | 仅选 unzip 可用。默认交互询问，非终端冲突失败，`-n` 跳过，`-o` 覆盖。拒绝重复名、重叠条目、加密、分卷及其他算法。未验超过 4 GiB 的文件 |
| 7z 列表、测试、解包、新建 | sevenz-rust2 0.30.0，四项均通过。上游 7-Zip 26.01 生成固实包，本地读出。反向验证本地非固实新包 | 以 LZMA/LZMA2 为主。不开 AES，拒绝口令、加密头、加密数据、分卷、原包更新。`7z` 是本项目入口，`7zz` 不注册。外部 7-Zip 仅作参照，完整能力可通过 PATH 优先选择 |

所有库以 Cargo.lock 原样链接。CLI、暂存、路径检查与回滚由 fsh-tools 维护。tar-rs 选 MIT，zip-rs 采用 MIT，sevenz-rust2 采用 Apache-2.0。再分发保留 LICENSE、NOTICE、SOURCES.txt 和许可全文。

## 解包事务

- 按 Windows 语义同时检查两种分隔符。拒绝绝对路径、盘符、UNC、`..`、设备名、备用数据流、尾点空格、大小写冲突、重复路径、文件与目录冲突。既有目标从根逐层检查，拒绝重解析点和目录联接。tar 硬链接只认本次暂存表内较早的普通成员，不在磁盘上查找链接目标。
- 限 10,000 项、48 层、每个名字 2,048 UTF-8 字节、单段 255 个 UTF-16 单元。归档输入和最终输出最多 128 MiB，tar 解码后含头与填充也限 128 MiB。常规文件展开总量最多 512 MiB。ZIP 中央目录限 24 MiB。XZ 与 7z 解码配置上限 128 MiB，不代表进程总工作集。
- 临时目录建在目标或最近已有父目录。先写数字命名的文件，全部解码和冲突决策完成后才创建目标项。发布使用同卷硬链接，覆盖先备份，失败逆序撤销。恢复失败会保留备份并报告目录。需支持硬链接的卷。测试覆盖正常 Ctrl+C 和文件占用，不保证断电、强制杀进程或其他进程同时调换目录时的原子性。源和目标应使用受信任的本地工作目录。

## Windows 记录 · 2027-01-02

Windows 11 x64，MSVC 优化构建。工具仓 63 次归档命令检查（tar 28、zip 2、unzip 27、7z 6），另验伪口令不回显。Windows 加测外部哨兵、联接、发布中第二个旧文件被锁时回滚、覆盖 y/n、ConPTY Ctrl+C、损坏和加密样本、分卷、固实包与双向互读。六种 Shell 工作流比较解包文件内容，忽略包内动态时间。单选 unzip 用 PowerShell Compress-Archive 制包后核对哈希。Linux 仅交叉检查。

两个 8 KiB 文件内容相同，含中文空格路径。每项五次独立进程，计入启动。表内为耗时中位与最大峰值工作集，适用于小包开销，不能外推大文件吞吐。

| 操作 | 本地 ms / 字节 | 参照 ms / 字节 |
|---|---:|---:|
| tar 列表 | 10.28 / 5,050,368 | bsdtar 11.20 / 6,963,200 |
| ZIP 测试 | 9.64 / 5,165,056 | 7-Zip 17.55 / 8,880,128 |
| 固实 7z 测试 | 10.40 / 5,148,672 | 7-Zip 18.43 / 8,900,608 |

从主仓复跑，最后一个参数应为独立上游 7z.exe 的绝对路径。省略时标记跳过上游测试。安装器验收另见 [setup.ps1](../../tests/windows/setup.ps1)。

```powershell
cargo build --locked --release -j 2
python ../fsh-tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python -B -X utf8 ../fsh-tools/tests/optional28.py
python -B -X utf8 tests/windows/components28.py
python -B -X utf8 tests/windows/archive28.py 'C:\Program Files\7-Zip\7z.exe'
```
