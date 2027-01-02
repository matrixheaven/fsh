# base32 · Base32 编解码

安装时勾选 `base32`。Windows 程序为 `fsh-checks.exe`。共享此程序的入口还有 [cksum](../cksum/)、[sha1sum](../sha1sum/)、[sha512sum](../sha512sum/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S229](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

编码任意字节，解码后逐字节一致。覆盖填充、换行宽度、非法字符与断管。

## 交付范围

采用 data-encoding 2.12.0，MIT，Julien Cretin 与 Google。流式编码、解码和折行，支持 `-d -i -w`。错误输入可能已输出部分字节，必须检查退出码。

Windows x64 · `fsh-checks.exe` · 每份 388,096 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/codec.rs + src/applets/sums.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
