# fsh-tools 2.7.0 · Windows 性能和可选工具

[原始样本与输入摘要](tools-windows-v2.7.json) · [已有实现的选型记录](reuse-v2.7.md) · [当前组件来源](../../THIRD_PARTY_LICENSES.md)

2027-01-02（UTC+8），本机安装的 fsh-tools 2.7.0 与 PortableGit 2.56.1.windows.2 对比。**常用文本命令继续保留现有实现。** 同机 19 项基础负载中，fsh-tools 在 8 KiB 样本上 19 项耗时更低，16 MiB 样本上 17 项耗时更低。压缩和解压两项由 GNU 胜出。大规模 awk 数组也有反例，见下文。

## 哪些命令值得增加

本机 `PortableGit/usr/bin` 有 241 个 `.exe` 文件名，其中 63 个与 [fsh-tools 的 71 个入口](https://github.com/matrixheaven/fsh/blob/b7ae6020b797fd06e3606a4adef3242643c50eb5/tools.txt)同名，10 个是 Shell 内建命令。其余 168 个含开发辅助程序和别名。没有计入无扩展名的脚本，同名也不代表选项兼容。

另取 [uutils/coreutils 的 src/uu](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c/src/uu)，去掉共享模块 `checksum_common`、已有命令及内建命令，还有 50 个不同名的目录。这个数包含 Unix 特有工具以及项目已决定移除的 `chmod`。其中 48 个和上述 168 个同名，两个数量不能相加。完整差集如下。

~~~text
arch b2sum base32 basenc chcon chgrp chmod chown chroot cksum csplit dd df dir dircolors factor fmt groups hostid id link logname mkfifo mknod more nice numfmt pathchk pinky pr ptx runcon sha1sum sha224sum sha384sum sha512sum shred stdbuf stty sum sync truncate tsort tty unexpand unlink uptime users vdir who
~~~

先评估以下 12 个入口，全部通过才会从 71 增至 83。优先级依据 Windows 脚本迁移、是否复用已有能力、行为是否可验证。它们尚未列入安装清单。

| 顺序 | 候选 | 上游与验收重点 |
|---|---|---|
| 1 | `base32`、`cksum`、`sha1sum`、`sha512sum` | [uutils](https://github.com/uutils/coreutils/blob/9a1338a5bae587299c856549a15ac6baa52f504c/Cargo.toml)（MIT）和 [RustCrypto](https://github.com/RustCrypto/hashes/tree/894cab35f7864dda21ee60705011c57a9c08b406) 各 crate。先比较已有依赖的增量和独立实现。检查换行、错误码、校验清单及二进制输入 |
| 2 | `csplit`、`numfmt`、`truncate`、`unexpand` | 逐个评估 uutils，同机测试区域规则、制表位、偏移、覆盖保护与失败清理 |
| 3 | `column`、`xxd`、`iconv`、`file` | 先核对中文显示宽度、反向还原、无效字节、类型识别数据库的维护与许可。[encoding_rs](https://github.com/hsivonen/encoding_rs/blob/e89b7c3371bffe0c260c76a11f32b8a7b6adad4a/Cargo.toml) 只作为部分编码候选，其清单列出 `(Apache-2.0 OR MIT) AND BSD-3-Clause`。其余三个尚未选定实现 |

### 保留上游命令名的独立软件

优先发现用户现有的 PATH 程序，选装时保持原命令名，不覆盖同名程序。当前仅核查上游，未打包这些项目。

| 入口 | 上游与声明 | 判断 |
|---|---|---|
| `edit` | [Microsoft Edit](https://github.com/microsoft/edit/tree/c1c3a5437206fd9a929274532968cfd31455386f) · [MIT](https://github.com/microsoft/edit/blob/c1c3a5437206fd9a929274532968cfd31455386f/LICENSE) | 本机 System32 已有 Microsoft Edit 1.2.1，直接使用即可 |
| `rg` | [BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/Cargo.toml) · Unlicense OR MIT | 项目搜索，保留原 `grep` 语义 |
| `fd` | [sharkdp/fd](https://github.com/sharkdp/fd/blob/5affead914165b146cfc7d2e0a8a571906e6c892/Cargo.toml) · MIT OR Apache-2.0 | 文件查找，保留原 `find` 表达式 |
| `bat` | [sharkdp/bat](https://github.com/sharkdp/bat/blob/9546d4e190e35b6932b3f2db9e4a0c96cb8b4fb1/Cargo.toml) · MIT OR Apache-2.0 | 交互查看，保留原 `cat` 字节流 |

## 来源记录与署名

已用的 [Microsoft windows-rs](https://github.com/microsoft/windows-rs/tree/bca9ad284f2de00ae9b11dd39e01580cc6aa9195/crates/libs/sys) 提供 `windows-sys`。压缩使用 flate2 和 miniz_oxide，正则使用 regex，校验使用 RustCrypto。实际依赖版本及许可见[源码清单](../../THIRD_PARTY_LICENSES.md)，Windows 安装目录的 `THIRD_PARTY_LICENSE_TEXTS.txt` 随新包提供逐项版本、使用方、上游地址与许可正文。

- 对直接依赖，更新 Cargo.lock 后运行 `python packaging/licenses.py` 和 `python packaging/licenses.py --check`。清单包含构建及其他平台依赖。只支持当前已经核对的许可组合，新组合先检查原文。
- 对移植或修改的代码，在对应源码和项目声明中写明原项目、作者或版权人、仓库、版本或提交、原文件、修改范围及日期。保留上游版权和许可声明。Cargo 自动清单不会识别这些来源。
- 对独立程序，核对具体发行包、版本、来源、哈希、附带依赖和再分发条件，再决定是否选装。保留上游署名和随附声明，按相应许可处理源码、变更说明等要求。只在测试中对照的项目单独列入评估报告。

## 对照条件

Windows 11 x64 10.0.26300，Python 3.12.10。直接启动两边的绝对路径，空 PATH，`LC_ALL=C`。参考程序来自 Git for Windows 的 `usr/bin`，包括 GNU coreutils 9.0、grep 3.12、sed 4.10、gawk 5.4.2 和 gzip 1.15。记录的是这个 Windows 环境下工具启动、处理、管道读回和退出的总耗时，包含各自运行时成本。未测 Linux 原生 GNU、冷磁盘、峰值内存或所有参数的兼容性。

标准输入接普通文件，输出由 Python 的 `subprocess.run` 用管道收集。每边预热一次，随后交替先后顺序，分别取 9 次中位数。先检查退出码 0、stderr 为空，再比对 stdout 字节。压缩结果比较解压后的字节。每轮另核对与预热输出的一致性。`head` 和 `tail` 可以只读部分输入，不能将文件大小直接除以它们的耗时来计算吞吐量。

### 生成输入

每行 64 个 ASCII 字节，`n` 取 128 或 262144，行尾 LF。解压输入统一用 `gzip.compress(data, compresslevel=6, mtime=0)` 制作，表头使用解压后大小。

~~~python
data = b''.join(f"{i*1013%100003:06d}\t{'ERROR' if i%43==0 else 'TRACE'}\tserver-{i%128:03d}\t{i%5000:04d}\t{(i*104729)%10000019:08d}\t/api/checkout/order/{i%37:02d}\tOK\n".encode() for i in range(n))
~~~

### 基础对照

共 15 个不同的可执行入口。每格为 fsh-tools / GNU 的中位耗时，单位 ms。最后一列为 GNU 耗时除以 fsh-tools 耗时，大于 1 表示 fsh-tools 较快。各参数按原始 JSON 的 argv 传入。

| 命令与参数 | 8 KiB | 16 MiB | 16 MiB 耗时比 |
|---|---:|---:|---:|
| `wc -l` | 5.09 / 12.36 | 6.72 / 14.73 | 2.19× |
| `wc -w` | 5.11 / 12.30 | 12.00 / 117.80 | 9.81× |
| `grep -Fc ERROR` | 5.57 / 33.35 | 7.05 / 39.92 | 5.66× |
| `grep -Ec ERROR.*server-0[1-5][0-9]` | 5.73 / 31.02 | 8.75 / 40.03 | 4.57× |
| `cut -f2,4` | 5.07 / 12.41 | 15.48 / 211.30 | 13.65× |
| `tr a-z A-Z` | 5.09 / 12.14 | 29.82 / 74.02 | 2.48× |
| `cat` | 5.15 / 12.44 | 25.93 / 54.73 | 2.11× |
| `uniq` | 5.24 / 12.53 | 31.22 / 268.99 | 8.62× |
| `base64` | 5.08 / 12.49 | 36.94 / 90.90 | 2.46× |
| `sha256sum` | 5.33 / 12.51 | 12.84 / 38.21 | 2.98× |
| `md5sum` | 5.15 / 12.53 | 25.75 / 30.12 | 1.17× |
| `sed s/ERROR/WARN/g` | 5.43 / 12.40 | 27.67 / 107.67 | 3.89× |
| `gawk {s+=$4} END{print s}` | 5.27 / 13.57 | 13.86 / 52.54 | 3.79× |
| `sort` | 5.09 / 12.63 | 41.87 / 105.36 | 2.52× |
| `sort -u` | 5.22 / 12.60 | 40.15 / 99.48 | 2.48× |
| `gzip -n -6 -c` | 5.36 / 12.22 | 325.79 / 257.63 | 0.79× |
| `gzip -d -c` | 5.01 / 12.23 | 88.42 / 82.26 | 0.93× |
| `tail -n 20` | 5.21 / 12.55 | 5.23 / 12.37 | 2.36× |
| `head -n 20` | 5.03 / 11.94 | 5.25 / 12.40 | 2.36× |

### 补充用例

同一 16 MiB 日志上，按 128 个服务器名分组的 gawk 用时 15.78 / 94.65 ms。改成拼接第 1、3 列并累计大量不同键后，变成 143.09 / 130.63 ms，前一次重复测试为 143.57 / 133.32 ms。大数组上的结果值得单独分析。

直接传入含反斜杠的 sed 表达式时，GNU sed 的 `--debug` 显示反斜杠丢失。另有一个 Python 夹具误把 awk 格式串里的转义写成字面换行。这两次未计入性能。将相同脚本写到文件，两边都用 `-f` 后重新核对输出与时间，脚本见 JSON 的 `supplement_scripts`。补充用例不计入上方 19 项。

## 压缩后端复测

从 [fsh-tools 源码](https://github.com/matrixheaven/fsh/tree/b7ae6020b797fd06e3606a4adef3242643c50eb5)导出隔离副本。仅把 flate2 1.1.11 的 `rust_backend` 换成 `zlib-rs`，离线编译 release。实验依赖为 Trifecta Tech Foundation 的 [zlib-rs 0.6.10](https://github.com/trifectatechfoundation/zlib-rs/tree/ead6f425b038de4a274cc51efafa9a968c5cc6cd/zlib-rs)，上游许可为 Zlib。实验镜像 3,635,200 字节，对照未签名镜像 3,605,504 字节。此次未将实验依赖加入正式构建。

三方每轮轮换顺序，各 9 次。每项输入原文 16 MiB。压缩使用 `gzip -n -6 -c`，计时前另用三个实现分别解压各方产物，核对原文。解压计时均读同一份 Python 生成的压缩数据。三列依次为 **现有实现 / GNU / zlib-rs 实验版**。

| 输入 | 压缩 ms | 输出字节 | 解压 ms |
|---|---:|---:|---:|
| 上述日志 | 327.34 / 254.10 / 183.77 | 3,572,533 / 3,625,276 / 3,719,149 | 87.99 / 82.21 / 90.73 |
| 重复中文行 | 32.91 / 28.61 / 36.94 | 40,753 / 40,727 / 97,709 | 62.06 / 60.08 / 75.64 |
| 随机字节 | 334.60 / 291.96 / 332.44 | 16,779,879 / 16,779,794 / 16,782,359 | 63.83 / 69.12 / 67.95 |

重复输入取 `("测试中文压缩 你好\n".encode() * 1048576)[:16777216]`，随机输入用 `random.Random(27).randbytes(16777216)`。实验版压缩日志耗时减少约 44%，但文件增大约 4.1%，重复中文输出约为现有实现的 2.40 倍，三种输入的解压也都慢于现有实现。保留当前后端。后续可另测同等压缩率下的不同等级、损坏流、拼接成员与 `--rsyncable`。
