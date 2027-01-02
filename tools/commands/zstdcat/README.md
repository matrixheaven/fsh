# `zstdcat`

[S249](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) · [命令索引](../) · Windows 可选安装

`zstdcat a.zst b.zst > joined`。按顺序解码到标准输出。后续输入失败会返回非零，已输出的数据无法撤回。 字典上限 8 MiB，解码窗口上限 128 MiB。 默认保留输入。用 `-t` 检查流。

Alexandre Bury 的 zstd-rs 0.14.6（BSD）通过 zstd-safe 8.5.0、zstd-sys 2.2.1 静态链接 Meta 的 Zstandard 1.6.0（BSD）。三个入口共享 fsh-zstd.exe，首次选择增加 750,080 字节。可独立勾选。 上游库未修改。见[本地命令实现](../../src/applets/packed/modern.rs)、[固定来源](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选构建后运行 `python -B tests/optional28.py`。见[回归](../../tests/modern28.py)与 [Windows 双向互读记录](https://github.com/matrixheaven/fsh/blob/main/docs/compat/modern-compression-v2.8.md)。
