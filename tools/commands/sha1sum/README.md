# sha1sum · 校验旧版 SHA-1 清单

安装时勾选 `sha1sum`。Windows 程序为 `fsh-checks.exe`。共享此程序的入口还有 [base32](../base32/)、[cksum](../cksum/)、[sha512sum](../sha512sum/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S230](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

兼容历史校验清单，验证文本与二进制标记、坏行、找不到文件及混合成功状态。

## 交付范围

复用本仓清单前端和 RustCrypto sha1 0.11.0，仅用于旧清单。`-b -t` 切换标记，均按原始字节校验。清单用 UTF-8。

Windows x64 · `fsh-checks.exe` · 每份 388,096 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/codec.rs + src/applets/sums.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [RustCrypto/hashes](https://github.com/RustCrypto/hashes/tree/894cab35f7864dda21ee60705011c57a9c08b406) · 按具体 crate 核对 · [接入记录](../../integrations/rustcrypto/)
- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
