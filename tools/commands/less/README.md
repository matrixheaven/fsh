# less · 分页阅读

安装时勾选 `less`。Windows 程序为 `less.exe`。

[命令索引](../README.md) · [安装指南](../../../docs/SETUP.md) · [S236](../../../docs/ROADMAP-v2.8.md#batch-3)

## 使用与限制

安装器勾选「分页阅读器」。运行 `less 日志.txt` 或 `cat 日志.txt | less`，空格下翻，`b` 上翻，`/关键字` 搜索，`n` 查找下一处，`q` 退出。保留上游帮助 `less --help`。`-h` 指定向后滚动行数。中文文件使用 UTF-8。阅读不可信文件时可设置 `LESSSECURE=1` 限制外部命令。

Select **Pager** in setup. Open `less file.txt` or pipe text to `less`. Press Space to advance, `b` to go back, `/text` to search, `n` for the next match and `q` to quit. Use `less --help` for the original manual. Place your own pager earlier on PATH to override this one.

## 来源与复跑

[上游发行源码](https://www.greenwoodsoftware.com/less/less-710.tar.gz)由 Mark Nudelman 发布，包含 Henry Spencer 的 regexp.c。[原始归档](less-710.tar.gz) 的 SHA-256 为 `d1008fb78dcae1323ddab664bcb352a61f022b1b131bd8018548e021d975ec7a`。选择 Less License，保留[全文与正则引擎声明](NOTICE)。fsh-tools 维护[构建脚本](build.py)，使用 MSVC Makefile.wnm，链接时添加 /Brepro 和分发包版本资源。上游源文件未改动。

在仓库根目录运行 `python tools/build.py --all-tools --stage-shell target/release/flash-sh.exe`。安装器将声明写入 SOURCES.txt。`less --version` 显示 710，PE 标记对应 fsh-tools 分发版本。上游向关闭的管道输出帮助时退出 0。完整的[终端测试和成本](../../../docs/compat/system-v2.8.md)在主仓。

Rust 候选 minus 6.0.0 的 static_output 和 search 组合在本机 Windows MSVC 下遇到 E0599，search.rs 第 452 行引用 rustyline 19.0.0 在 Windows 缺少的 ReadlineError::Errno。仅隔离评估，未分发。

## 候选与参考

- [gwsw/less](https://github.com/gwsw/less/tree/5ad336474aa0bc90bf05deba19d067b0c601f322) · Less License
- [AMythicDev/minus](https://github.com/AMythicDev/minus/tree/e959fd132feee1bee110ab515b397e290e71baa0) · MIT OR Apache-2.0
