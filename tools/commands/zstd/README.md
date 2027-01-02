# zstd · Zstandard 压缩

安装时勾选 `zstd`。Windows 程序为 `fsh-zstd.exe`。共享此程序的入口还有 [unzstd](../unzstd/)、[zstdcat](../zstdcat/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S249](../../../docs/ROADMAP-v2.8.md#batch-7)

## 使用与限制

`zstd -3 -T1 -D dict input`。默认等级 3，可选 1–19。单线程，默认写校验和。`--long=N` 只设窗口指数 10–27。 字典上限 8 MiB，解码窗口上限 128 MiB。 默认保留输入。用 `-t` 检查流。

Alexandre Bury 的 zstd-rs 0.14.6（BSD）通过 zstd-safe 8.5.0、zstd-sys 2.2.1 静态链接 Meta 的 Zstandard 1.6.0（BSD）。三个入口共享 fsh-zstd.exe，首次选择增加 750,080 字节。可独立勾选。 上游库未修改。见[本地命令实现](../../src/applets/packed/modern.rs)、[固定来源](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选构建后运行 `python -B tools/tests/optional28.py`。见[回归](../../tests/modern28.py)与 [Windows 双向互读记录](../../../docs/compat/modern-compression-v2.8.md)。
