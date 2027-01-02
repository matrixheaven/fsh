# 兼容性与验收证据

优先查看与源码版本匹配的实测记录。每份报告中的程序大小、摘要和测试环境只对应被测构建。旧报告中独立工具仓的固定提交仍可用于复现。

| 要查的问题 | 记录 |
| --- | --- |
| 2.8 哪些命令可安装 | [逐入口交付表](delivery-v2.8.csv) · [安装与校验](components-v2.8.md) · [最终验收与缺项](final-v2.8.md) |
| 进程和文件怎样处理 | [系统工具](system-v2.8.md) · [文本与编码](text-v2.8.md) |
| 归档和流式处理支持哪些格式 | [压缩](compression-v2.8.md) · [归档](archive-v2.8.md) · [组合工作流](modern-compression-v2.8.md) |
| 参数与上游有何差异 | [2.7 参数复核](option-review-v2.7.md) · [性能比较](tools-windows-v2.7.md) · [工具工作流](../../tools/docs/WORKFLOWS-v2.7.md) |
| 旧版如何复现 | [历史基线及跨设备复测](baseline-v1.md) · [差分测试](../../tests/compat-edge/README.md) · [Windows 用例](../../winsuite/README.md) |

运行新测试时另存输出，记录操作系统、Shell 与工具的提交、PATH 顺序和参照版本。缺少远端、权限或独立设备的项目单列。
