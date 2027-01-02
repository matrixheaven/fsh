# cksum · 计算 CRC 和字节数

安装时勾选 `cksum`。Windows 程序为 `fsh-checks.exe`。共享此程序的入口还有 [base32](../base32/)、[sha1sum](../sha1sum/)、[sha512sum](../sha512sum/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S229](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

对照空文件、二进制流和多文件的 CRC、长度、文件名与退出码，区别于普通 CRC32 输出。

## 交付范围

本仓实现 POSIX CRC，末尾追加原始长度。支持默认格式与 `-a crc`。其余算法明确拒绝。

Windows x64 · `fsh-checks.exe` · 每份 388,096 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/codec.rs + src/applets/sums.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
