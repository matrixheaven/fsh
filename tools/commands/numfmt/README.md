# numfmt · 数值与单位转换

安装时勾选 `numfmt`。Windows 程序为 `fsh-text.exe`。共享此程序的入口还有 [unexpand](../unexpand/)、[csplit](../csplit/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S231](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

覆盖 SI、IEC、舍入、指定字段、无效数值及区域设置。

## 交付范围

本仓按十进制整数比例缩放，支持 `--from --to --round --field --invalid -d`。以 u128 范围为限，区域小数符号按现有语言表处理，不支持任意 printf 格式和千位分组。

Windows x64 · `fsh-text.exe` · 每份 1,063,424 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/format.rs + src/extra/split.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
