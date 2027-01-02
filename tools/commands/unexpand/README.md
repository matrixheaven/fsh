# unexpand · 空格转制表符

安装时勾选 `unexpand`。Windows 程序为 `fsh-text.exe`。共享此程序的入口还有 [numfmt](../numfmt/)、[csplit](../csplit/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S231](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

覆盖首部和行内空格、自定义制表位、混合制表符、中文与 CRLF。

## 交付范围

复用 expand 的制表位与字符宽度。支持 `-a -t --first-only`，保留 CRLF 和原始字节。C 区域按字节计宽，中文区域按现有宽度表计宽。

Windows x64 · `fsh-text.exe` · 每份 1,063,424 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/format.rs + src/extra/split.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
