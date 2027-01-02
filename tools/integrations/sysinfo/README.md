# sysinfo

[S233](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) · [库索引](../) · [GuillaumeGomez/sysinfo](https://github.com/GuillaumeGomez/sysinfo/tree/734e349ae13f1dd7772e1dafb1f600b80b078a74) · MIT

对照直接系统调用与单次快照的成本、精度和字段语义，覆盖 ps、df、free，不启动常驻采集。

相关入口　[ps](../../tools/ps/) · [df](../../tools/df/) · [free](../../tools/free/)

## 第三批结论

另以本机缓存的 [sysinfo 0.40.5](https://github.com/GuillaumeGomez/sysinfo/tree/e416a0ee7009dee5d6f67f77c2ae4eda21c0a1b0) 构建仅启用 system 的进程查询程序。单 PID 与全量命令行查询的中位耗时为 12.69 和 18.34 ms，Windows 直接查询为 7.73 和 12.06 ms。仅作对照，未分发。磁盘和内存需要调用者配额、卷剩余和空闲页等原生读数，沿用 windows-sys。详见[实测方法和限制](https://github.com/matrixheaven/fsh/blob/main/docs/compat/system-v2.8.md)。
