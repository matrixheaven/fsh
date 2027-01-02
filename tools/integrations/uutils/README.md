# uutils

[S229](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) · [库索引](../) · [uutils/coreutils](https://github.com/uutils/coreutils/tree/9a1338a5bae587299c856549a15ac6baa52f504c) · MIT

按命令评估 uu_* 接口、uucore、CLI 依赖和体积。与当前实现及 GNU 同机对照，结论不能跨命令外推。

相关入口　[base32](../../tools/base32/) · [cksum](../../tools/cksum/) · [sha1sum](../../tools/sha1sum/) · [sha512sum](../../tools/sha512sum/) · [numfmt](../../tools/numfmt/) · [unexpand](../../tools/unexpand/) · [csplit](../../tools/csplit/) · [truncate](../../tools/truncate/)

## S229–S232 实测

仅在隔离目录用 uucore 0.13.0 与相应 uu_* 0.13.0 的 bin 宏编译独立程序。未复制或分发上游二进制、源码或数据。Windows x64，Cargo 默认 release，与本仓体积优先配置不同。每个进程预热一次、测九次，含启动和短输入。详见[原始记录](../../tests/results/optional28-windows.json)。不能据此判断大文件吞吐。

| 命令 | uutils 字节 | 本次决定 |
|---|---:|---|
| base32 | 1,617,408 | 复用 data-encoding。需要折行及错误时的部分输出 |
| cksum | 2,518,528 | 当前只需要 POSIX CRC，避免引入全套算法 |
| numfmt | 1,656,320 | `--to=si 1500` 得 1.5k，GNU 9.0 与本仓为 1.5K |
| unexpand | 1,377,280 | 与现有 expand 共用制表规则 |
| csplit | 3,023,872 | 保留本仓不覆盖和取消清理行为 |
| truncate | 1,384,960 | 标准库足以支持本批范围，单独安装更小 |

若需要更完整的 GNU 参数，按命令重新对照。SHA 两项单独复用 [RustCrypto](../rustcrypto/)，不引入另一套清单解析器。
