# csplit · 按内容切分文件

安装时勾选 `csplit`。Windows 程序为 `fsh-text.exe`。共享此程序的入口还有 [numfmt](../numfmt/)、[unexpand](../unexpand/)。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S232](../../../docs/ROADMAP-v2.8.md#batch-2)

## 使用与限制

按行号和正则切片，区分匹配失败与写入失败，保护已有输出并核对清理策略。

## 交付范围

复用本仓基本正则转换与 regex。支持行号、`/BRE/`、`%BRE%`、重复、`-f -n -k -s`。拒绝覆盖已有分片，不支持正则偏移和反向引用。Windows 下 Ctrl+C 会清理分片，`-k` 保留。

Windows x64 · `fsh-text.exe` · 每份 1,063,424 字节。同组程序只计一次。由 fsh-tools 维护，沿用 MIT。源码位于 `src/extra/format.rs + src/extra/split.rs`。第三方版本、提交及修改见 [sources.json](../../sources.json) 与[许可正文](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

[复跑方法](../../README.md#optional-commands) · [GNU 对照](../../tests/optional28.py) · [本机记录](../../tests/results/optional28-windows.json)。卸载此入口可重新运行 setup.exe 取消勾选。保留其他实现时让其目录在 PATH 中优先。

## 候选与参考

- [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT · [接入记录](../../integrations/uutils/)
