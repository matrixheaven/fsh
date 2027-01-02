# 2.8 · 可选命令索引

[开发顺序和验收条件](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md) · [底层库](../integrations/) · [默认 71 个命令](../tools.txt)

41 个规划入口中已有 26 个可选装，其余 15 个仍在规划。安装器按 [components.json](../components.json) 和 `tools.txt` 交付，不扫描这些目录。

实现时补充用户场景、兼容范围、回归命令、来源版本、修改记录、许可和安装成本。核对完整分发物后再开放安装。保留原作者声明，未采用的候选只列作评估记录。

| 命令 | 任务 | 形态 | 首轮验收 |
|---|---|---|---|
| [base32](base32/) | [S229](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 编码任意字节，解码后逐字节一致。覆盖填充、换行宽度、非法字符与断管。 |
| [cksum](cksum/) | [S229](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 对照空文件、二进制流和多文件的 CRC、长度、文件名与退出码，区别于普通 CRC32 输出。 |
| [sha1sum](sha1sum/) | [S230](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 兼容历史校验清单，验证文本与二进制标记、坏行、找不到文件及混合成功状态。 |
| [sha512sum](sha512sum/) | [S230](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 对照长文件、标准输入和含反斜杠的中文文件名。核对校验模式与错误输出。 |
| [numfmt](numfmt/) | [S231](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 覆盖 SI、IEC、舍入、指定字段、无效数值及区域设置。 |
| [unexpand](unexpand/) | [S231](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 覆盖首部和行内空格、自定义制表位、混合制表符、中文与 CRLF。 |
| [csplit](csplit/) | [S232](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 按行号和正则切片，区分匹配失败与写入失败，保护已有输出并核对清理策略。 |
| [truncate](truncate/) | [S232](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-2) | 可选安装 | 覆盖扩展、缩短、相对长度与不创建模式。遇无效长度时原文件不变。 |
| [ps](ps/) | [S233](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) | Windows 可选安装 | 用已知父子进程核对 PID、PPID、退出竞态及不可读字段。标明 Windows 进程视图。 |
| [df](df/) | [S234](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) | Windows 可选安装 | 对照卷总量、用户可用量和卷剩余。默认不探测失联共享，显式路径有错误边界。 |
| [free](free/) | [S235](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) | Windows 可选安装 | 同一时段核对物理内存与提交量。区分可用和空闲，无法取得的字段明确标示。 |
| [less](less/) | [S236](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-3) | Windows 可选安装 | 验证分页、搜索、中文折行、缩放、退出与管道直通。仅分页的库不得冒充完整 less。 |
| [column](column/) | [S237](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4) | 可选安装 | 测试分隔符、空列、ANSI、中文和组合字符的显示宽度，重定向时结果稳定。 |
| [xxd](xxd/) | [S238](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4) | 可选安装 | 验证字节偏移、分组、纯十六进制与反向还原。hexyl 只作显示参考，反向写入另验。 |
| [iconv](iconv/) | [S239](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4) | 可选安装 | 覆盖 UTF-8、UTF-16、GBK、拆分字节与错误位置。列明不支持的编码，禁止无提示替换。 |
| [file](file/) | [S240](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4) | 可选安装 | 核对文本、BOM、空文件、PE、常见压缩头及未知格式。单列魔数库覆盖范围和数据库来源。 |
| [xz](xz/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 验证 .xz 的压缩、解压、检测、内存上限、拼接流和损坏尾部。失败保留源文件。 |
| [unxz](unxz/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 与 xz -d 对照文件名、删除时机、覆盖冲突、标准输入和退出码。 |
| [xzcat](xzcat/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 与 xz -dc 对照多文件串接、损坏输入和断管。始终保留输入文件。 |
| [lzma](lzma/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 单独验证 legacy .lzma 的头、字典限制与原生工具互读，不能只换 .xz 扩展名。 |
| [unlzma](unlzma/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 对照 lzma -d 的旧格式检测、输出路径和损坏流错误。 |
| [lzcat](lzcat/) | [S242](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 对照 lzma -dc 输出原始字节，覆盖重定向、非法输入和断管。 |
| [bzip2](bzip2/) | [S243](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 对照压缩等级、拼接流、校验错误、覆盖冲突和测试模式，确认实际使用的底层库。 |
| [bunzip2](bunzip2/) | [S243](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 与 bzip2 -d 对照后缀、文件冲突、源文件保留和失败清理。 |
| [bzcat](bzcat/) | [S243](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 与 bzip2 -dc 对照零字节、多成员与截断流的 stdout 和状态。 |
| [zcat](zcat/) | [S244](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-5) | 可选安装 | 优先复用已有 gzip 解压路径，验证多成员、坏 CRC、重定向与断管，说明对其他格式的限制。 |
| [tar](tar/) | [S246](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) | 命令候选 | 正反向核对归档、列举、解包、长路径、PAX、管道和组合压缩。阻止越界写入与链接跳转。 |
| [zip](zip/) | [S247](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) | 命令候选 | 对照中文文件名、目录、时间、空文件、Zip64 及跨工具读取。中断不得破坏旧包。 |
| [unzip](unzip/) | [S247](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) | 命令候选 | 对照列举、测试、指定目录和覆盖策略。拒绝越界、重名冲突与不支持的加密方式。 |
| [7z](7z/) | [S248](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-6) | 命令候选 | 先验证 7z 列举、完整性检查和解包，另评估写入、固实包和加密。明确兼容范围及命令冲突。 |
| [zstd](zstd/) | [S249](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) | 命令候选 | 核对标准帧、拼接帧、校验、窗口和线程限制。记录原生依赖、DLL 与静态链接成本。 |
| [unzstd](unzstd/) | [S249](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) | 便捷别名 | 与 zstd -d 对照解压、目标冲突、损坏文件和输入保留。 |
| [zstdcat](zstdcat/) | [S249](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) | 便捷别名 | 与 zstd -dc 对照多个输入的原始输出和错误传播。 |
| [lz4](lz4/) | [S250](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) | 命令候选 | 确认帧格式与原始块的区别，覆盖流式解码、校验、截断和双向互读。 |
| [brotli](brotli/) | [S251](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-7) | 命令候选 | 核对 .br 流、等级、标准输入、损坏样本与内存限制，记录组合许可。 |
| [patch](patch/) | [S253](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-8) | 命令候选 | 先验统一差异、路径剥离、预演与反向应用。多文件失败保留现场，禁止写出工作根目录。 |
| [rsync](rsync/) | [S255](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-8) | 独立程序候选 | 先在隔离目录验证本地预演、增量复制、排除、删除预览和中断恢复。网络与守护模式另审。 |
| [edit](edit/) | [S257](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-9) | 独立程序候选 | 探测已有 Microsoft Edit，保持原名和独立程序。验证空格路径、中文保存、退出和终端恢复。 |
| [rg](rg/) | [S258](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-9) | 独立程序候选 | 保持 rg 原名，对照忽略文件、正则、NUL 与无匹配退出码。保留 grep 的脚本语义。 |
| [fd](fd/) | [S259](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-9) | 独立程序候选 | 保持 fd 原名，对照隐藏文件、排除规则、符号链接与 NUL 输出。保留 find 表达式。 |
| [bat](bat/) | [S260](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-9) | 独立程序候选 | 保持 bat 原名，核对终端着色、分页、管道直通和编码。保留 cat 的二进制路径。 |
