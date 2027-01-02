# brotli · Brotli 流压缩

安装时勾选 `brotli`。Windows 程序为 `brotli.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S251](../../../docs/ROADMAP-v2.8.md#batch-7)

## 使用与限制

`brotli -q 5 -w 22 page.html`。等级 0–11，窗口指数 10–24。只读一个标准流，拒绝截断和尾随数据。格式无校验和。 默认保留输入。用 `-t` 检查流。

Dropbox、Daniel Reiter Horn 等维护的 brotli 9.1.6、brotli-decompressor 6.4.3 及分配器，保留 BSD-3-Clause 与 MIT 条款。独立 brotli.exe，1,414,144 字节。 上游库未修改。见[本地命令实现](../../src/applets/packed/modern.rs)、[固定来源](../../sources.json)、[署名](../../NOTICE)和[许可全文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

全选构建后运行 `python -B tools/tests/optional28.py`。见[回归](../../tests/modern28.py)与 [Windows 双向互读记录](../../../docs/compat/modern-compression-v2.8.md)。
