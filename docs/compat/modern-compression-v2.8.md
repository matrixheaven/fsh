# 第七批 · 压缩格式与组合工作流

[回到 S249–S252](../ROADMAP-v2.8.md#batch-7) · [安装与改选](../SETUP.md) · [工具仓固定版本](https://github.com/matrixheaven/fsh/tree/f77b7ab83f6f31c1cfcde0593281aa42257da0d2)

只处理 `.tar.zst` 时勾选 tar 即可。只向标准输出解码 `.zst` 时选 zstdcat。以下命令在 fsh 中运行，先用 `type -a tar` 核对 PATH 中优先命中的程序。

```bash
tar -cf app.tar.zst -C src .
tar -tf app.tar.zst
tar -xf app.tar.zst -C restored
zstdcat data.zst > data
tar -cf - src | lz4 -c > app.tar.lz4
lz4 -dc app.tar.lz4 | tar -xf - -C restored-lz4
tar -cf - src | brotli -q 5 -c > app.tar.br
brotli -dc app.tar.br | tar -xf - -C restored-br
```

## Windows x64 双向互读

[互读脚本](../../tests/windows/modern28.py)在空 PATH 下用绝对路径启动子进程。分别由参照和本地工具创建，再交给另一方读取。七种组合都通过中文空格路径、空目录、HTML、中文 JSON、含 NUL 的重复文本和伪随机文件的相对路径与字节比对。目录快照不比较 ACL 和时间戳。

| 格式 | 本地创建 | 参照 |
|---|---|---|
| gzip | tar -czf | Windows bsdtar |
| XZ | tar -cJf | Windows bsdtar |
| bzip2 | tar -cjf | Windows bsdtar |
| Zstandard | tar --zstd -cf 或文件后缀 .tar.zst、.tzst | Windows bsdtar --zstd，独立流另测 zstd 1.6.0 |
| LZMA Alone | tar -cf - 再经 lzma -c | Windows bsdtar 与 Python lzma.FORMAT_ALONE |
| LZ4 | tar -cf - 再经 lz4 -c | Windows bsdtar 与 lz4 1.12.0 |
| Brotli | tar -cf - 再经 brotli -c | Windows bsdtar 与 Brotli 1.2.1 |

前四种由 tar 自带，读取按文件头识别。后三种要另选对应命令。Windows bsdtar 写管道时可能补零。tar 对 gzip、bzip2 和 Zstandard 逐成员解码，完整成员结束后允许全零填充。拼接成员、截断、填充后出现非零字节均有回归。XZ 由原解码器处理。归档解包限制沿用[第六批](archive-v2.8.md)。

## 行为边界和来源

三组新命令默认保留输入。`-c` 写标准输出，`-d` 解压，`-t` 校验，`-f` 允许替换普通文件。文件写入沿用临时文件和校验流程。管道中途失败可能已有部分输出，使用 `set -o pipefail` 检查上游退出状态。

- **Zstandard**　zstd 0.14.6、zstd-safe 8.5.0、zstd-sys 2.2.1 静态链接 Zstandard 1.6.0。等级 1–19，默认 3。只支持单线程 `-T1`。`--long=N` 仅设窗口指数 10–27，`-M` 限制解码窗口，最大 128 MiB，不能当作进程内存上限。`-D` 字典最大 8 MiB，32 KiB 外部字典双向通过，缺少必需字典时报错。支持拼接帧，默认写校验和。unzstd 等价于默认解压，zstdcat 默认解压到标准输出。
- **LZ4**　lz4_flex 1.0.1 和 twox-hash 2.1.5。写标准帧，块大小 256 KiB，默认内容校验。读拼接帧，验证上游关联块及块校验。拒绝原始块、旧帧、字典和压缩等级。
- **Brotli**　brotli 9.1.6 和 brotli-decompressor 6.4.3。等级 0–11，默认 5。标准窗口指数 10–24，默认 22。只读单流，拒绝截断、非法流和多余尾部。格式没有校验和，不能保证发现所有位翻转。

上游库未修改。[来源与版本](https://github.com/matrixheaven/fsh/blob/f77b7ab83f6f31c1cfcde0593281aa42257da0d2/sources.json)、[作者署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)包含 Zstandard 的 BSD 声明、LZ4 相关 MIT 声明及 Brotli 的 BSD 和 MIT 条款。构建禁止通过 pkg-config 借用系统 zstd。检查静态库产物和四份 EXE 导入表，未发现额外非系统 DLL。上游参照程序不随包交付。

## 成本

隔离安装器 3,873,904 字节。下表按已安装文件长度计，硬链接去重，包含许可与清单，不含升级临时空间。

| 选择 | 字节 |
|---|---:|
| 仅 Shell | 3,109,082 |
| 仅 tar | 4,516,818 |
| 仅 unzstd | 3,859,413 |
| 仅 zstdcat | 3,859,415 |
| 全选 106 项 | 15,571,747 |

五项默认关闭。Zstandard 三入口共享 750,080 字节，LZ4 独立 335,360 字节，Brotli 独立 1,414,144 字节。归档组由 965,120 增至 1,407,488 字节，选 zip、unzip 或 7z 也承担增量。重跑安装器可取消，最后一个共享入口取消时移除对应程序。

32 MiB 伪随机数据，独立进程管道单次，含启动和传输。两行各使用另一方压出的帧解码。结果反映本机样本，不能直接推断其他数据的吞吐。

| LZ4 | 压缩 ms / 峰值工作集字节 | 解码 ms / 峰值工作集字节 |
|---|---:|---:|
| 本地 | 66.58 / 5,550,080 | 140.21 / 5,398,528 |
| 上游 | 63.72 / 20,606,976 | 56.00 / 34,435,072 |

本地解码耗时约为上游的 2.5 倍，工作集更小。吞吐优先时可把上游目录排在 PATH 前面。

Brotli 压缩 155,648 字节中文 JSON。默认行记录三次中位耗时和最大峰值，两个边界组合各一次，均与上游互读。

| 等级 / 窗口指数 | 输出字节 | ms | 峰值工作集字节 |
|---|---:|---:|---:|
| 0 / 10 | 15,481 | 11.83 | 5,062,656 |
| 5 / 22 | 51 | 10.58 | 6,672,384 |
| 11 / 24 | 54 | 17.25 | 14,348,288 |

## 复跑

[工具回归](https://github.com/matrixheaven/fsh/blob/f77b7ab83f6f31c1cfcde0593281aa42257da0d2/tests/modern28.py)新增 80 次新命令调用、13 次 tar 调用。另验 8 MiB 文件、联接、Ctrl+C、断管、六种 Shell 运行组合、470 个编码用例及[改选与卸载](../../tests/windows/setup.ps1)。Windows 当前令牌创建真实文件符号链接返回 1314，旧压缩组的这部分测试跳过。Linux 只交叉检查编译。

从主仓执行，最后三个路径替换为独立参照程序的绝对路径。

```powershell
cargo build --locked --release -j 2
python ../fsh-tools/build.py --all-tools --stage-shell target/release/flash-sh.exe
python -B packaging/licenses.py --check
python -B -X utf8 ../fsh-tools/tests/optional28.py
python -B -X utf8 tests/windows/components28.py
python -B -X utf8 tests/windows/compress28.py
python -B -X utf8 tests/windows/modern28.py C:\ref\zstd.exe C:\ref\lz4.exe C:\ref\brotli.exe
```
