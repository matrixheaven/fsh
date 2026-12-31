# fsh completion packages

正式签名目录 [catalog-2](https://github.com/matrixheaven/fsh-completions/releases/tag/catalog-2) 提供 17 组共 200 个可选包，其中 16 个限 Windows。见[核验清单](inventory.json)与[变更报告](REVIEW.md)。使用 [fsh 补全包 v1](https://github.com/matrixheaven/fl-bash/blob/02079c5eb521b75b151b2cdae5cd1a6e1a9b26cb/completions/PACKAGES.md) 的开发构建。安装无需执行目标工具。

## 贡献一条命令

1. 复制 [rg.json](packages/rg.json) 或 [kubectl.json](packages/kubectl.json)，按命令命名。每项使用自己的描述、MIT 授权和可核对的作者。按实际核对版本填写 tool，limits 说明未覆盖范围。
2. 按 v1 规范填写参数位置、取值类型与路径回退。至少提供一个能触发候选的前缀，一个无效位置和一个双横线后的负例。发布过的内容变更应递增版本。
3. 在本地固定提交后运行以下命令。时间使用示例值，只做离线检查。校验器在临时 HOME 和空 PATH 中安装并复查每个包，不调用命令本身。
4. 可在个人仓库发布标签 `ship-v1.0.0` 和资产 `ship.json`，通过另一条可信渠道提供 SHA-256。提交目录时只提交包 JSON 和 inventory.json 的对应记录，按 [PR 样例](.github/PULL_REQUEST_TEMPLATE.md) 填写。用户需明确选择 `install ship --switch-source` 才能换源。

```powershell
python build.py C:/tools/fsh.exe (git rev-parse HEAD) 2 1 1000 catalog.preview.json
```

[维护与撤销](MAINTAINERS.md) · [MIT](LICENSE)
