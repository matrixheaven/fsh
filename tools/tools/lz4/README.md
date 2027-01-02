# `lz4`

[S250](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) · [命令索引](../) · Windows 可选安装

`lz4 -dc input.lz4 > output`。读写标准帧，可拼接。写入块大小 256 KiB，默认内容校验。拒绝原始块、旧帧、字典和压缩等级。 默认保留输入。用 `-t` 检查流。

Pascal Seitz 的 lz4_flex 1.0.1 和 Jake Goulding 的 twox-hash 2.1.5（MIT）。独立 lz4.exe，335,360 字节。 上游库未修改。见[本地命令实现](../../src/applets/packed/modern.rs)、[固定来源](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选构建后运行 `python -B tests/optional28.py`。见[回归](../../tests/modern28.py)与 [Windows 双向互读记录](https://github.com/matrixheaven/fsh/blob/main/docs/compat/modern-compression-v2.8.md)。
