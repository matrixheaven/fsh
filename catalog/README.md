# 按需安装的补全规则

[正式目录 catalog-2](https://github.com/matrixheaven/fsh/releases/tag/catalog-2) 收录 17 组、200 个静态 JSON 包，其中 16 个仅限 Windows。这里维护[包源码](packages/)、[核验清单](inventory.json)和[审核记录](REVIEW.md)。安装补全包只增加候选，命令本身需另行安装。

## 使用

```powershell
fsh --completions recommend
fsh --completions recommend --select
fsh --completions explain rg
```

推荐结果取决于本机 PATH 和已缓存目录。首次取得签名目录、切换来源和离线恢复见[补全包指南](../completions/PACKAGES.md)。只想给个人脚本添加提示，可直接写[本地规则](../completions/README.md)。

## 提交规则

1. 参考 [rg](packages/rg.json) 或 [kubectl](packages/kubectl.json)，按命令命名，注明作者、MIT 授权、实际核对的工具版本和未覆盖范围。已发布内容变更须递增版本。
2. 同步更新 inventory.json。为有效前缀、错误参数位置和双横线后的行为各留一个例子。按[提交模板](CONTRIBUTING.md)列出证据。
3. 在仓库根目录用已构建的 Shell 做离线检查。以下序号和时间只用于生成预览，不用于发布。

```powershell
python -I catalog/build.py target/release/flash-sh.exe (git rev-parse HEAD) 3 1 1000 target/catalog.preview.json
```

检查在临时 HOME 和空 PATH 下运行，不调用目标命令。合并源码不会签发目录。维护者按[签发与撤销流程](MAINTAINERS.md)处理正式资产。旧客户端的在线刷新需要升级，详见[迁移说明](../completions/PACKAGES.md)。
