# 补全包 v1

## 从独立补全仓迁移

原仓地址已停用。旧构建仍能使用已安装的本地规则，在线刷新和下载需要换用包含主仓地址的新版 fsh。可按[构建指南](../CONTRIBUTING.md)从主分支构建。升级后运行 `fsh --completions catalog refresh`，用 `fsh --completions info kubectl` 查看下载来源。无需清空缓存或更换公钥。

暂时无法升级时，可从下方的 catalog-2 下载目录和签名，执行 `fsh --completions catalog refresh --file catalog.json catalog.sig`。旧客户端仍需通过离线包迁移规则。

客户端使用[官方目录](https://github.com/matrixheaven/fsh/releases/tag/catalog-2)和[仓内贡献模板](../catalog/CONTRIBUTING.md)。catalog-2 提供 17 组共 200 个包，其中 16 个限 Windows，有效至 2027-06-29 04:45:14 UTC。正式公钥原始 32 字节的 SHA-256 为 `aaf843cef1e83cbc4357877669ff9c8fdf55d058271fcad68e73c410c7358c0a`。请使用包含该公钥的构建。`min_fsh` 对照 2.4.0 补全引擎，源码版本见 [Cargo.toml](../Cargo.toml)。

## 使用本地文件或社区 Release

从作者独立提供的可信渠道核对 **64 位小写十六进制 SHA-256**。仅从同一下载地址算出的摘要无法证明作者身份。示例使用环境变量 `HASH` 保存已核对的值。

```bash
fsh --completions install --file ship.json --sha256 "$HASH" --dry-run
fsh --completions install --file ship.json --sha256 "$HASH"
fsh --completions query --line 'ship --h' --json
fsh --completions explain ship
# 替换为自己的仓库。换源需要另加 --switch-source
fsh --completions install github:owner/repo/ship@1.0.0 --sha256 "$HASH" --switch-source
```

社区地址固定为 `https://github.com/owner/repo/releases/download/ship-v1.0.0/ship.json`。未缓存的社区包在预览时无法知道许可和精确大小。可先手动下载，再用文件方式预览。社区包与本地文件均不参与 `update`。包内只允许静态数据，不能附加安装脚本、提供者或依赖。

## 官方目录

```bash
fsh --completions catalog refresh
fsh --completions search kube
fsh --completions info kubectl
fsh --completions install @containers --exclude kind,kustomize --dry-run
fsh --completions install kubectl@1.2.1
fsh --completions pin kubectl
fsh --completions update --dry-run
fsh --completions unpin kubectl
fsh --completions update kubectl
fsh --completions rollback kubectl
```

`list/search/info`、启动、Tab 和预览仅读本机。刷新读取主仓 main 的 [签名快照](../catalog/distribution/current)，下载时使用目录中指定的主仓 Release 标签。显式下载调用系统目录的 curl，忽略项目配置、环境代理和 PATH，限 HTTPS 和 GitHub 资产域。代理必需或下载器不可用时，在另一台机器取回 `catalog.json`、`catalog.sig` 和所需的 `命令.json`，执行 `catalog refresh --file catalog.json catalog.sig` 再 `install kubectl --offline DIR`。过期目录不能用于新安装，已装包继续可用。

默认取平台兼容的最高稳定版本。指定版本只影响这次安装。批量操作一次确认，无交互输入时用 `--yes`。手写规则优先，`--yes` 允许在其下方安装。换源还须 `--switch-source`。预览的磁盘增量只计新增包内容，索引和暂存另占少量空间。已校验缓存可复用。数据位于 `~/.fsh/completions-store/`，整批验证成功后在写锁内切换索引。并发写冲突时重新预览并重试。

## 迁移和清理

```bash
fsh --completions disable ship
fsh --completions enable ship
fsh --completions export --lock versions.json
fsh --completions export --bundle offline
fsh --completions restore --offline offline
fsh --completions remove ship
fsh --completions prune --dry-run
fsh --completions prune
```

导出到新文件或新目录。bundle 含 `lock.json` 与按摘要命名的当前版本，保留来源、固定和启用状态以及已知撤销。不含历史版本、手写规则、用户路径或目录缓存。**只从独立核对过的受信锁恢复**，锁中的来源标签由导出者声明。恢复合并指定命令，保留其他命令。禁用会同时抑制该命令的内置及生成层，手写和显式注册继续优先。删除恢复下层，回收该包无引用内容。默认保留上一版供回滚，prune 清理更旧的无引用对象。

## 文件与签名

包为单个 UTF-8 JSON 对象，只含 `manifest`、`rule`，最多 512 KiB，嵌套最多 16 层。示例可保存为 `ship.json`。

```json
{
  "manifest": {
    "id":"ship","command":"ship","version":"1.0.0","format":1,
    "min_fsh":"2.4.0","platform":"all","tool":"1.x","group":"tools",
    "author":"Example","license":"MIT","description":"Ship CLI",
    "example":"ship --help","limits":"Static flags only"
  },
  "rule": {
    "schema":1,"command":"ship","files":"never","options":["--help"],
    "tests":[{"line":"ship --h","candidates":["--help"]},{"line":"ship -- --h","candidates":[]}]
  }
}
```

ID、命令、文件主名必须一致，最多 64 字节。使用小写 ASCII 字母、数字、下划线、点和短横线，避开设备名、连续点、开头的点或短横线、结尾的点与可执行后缀。版本为规范三段数字。平台为 `all`、`windows` 或 `linux`。说明字符串限 256 字节，禁用控制字符。[规则语法](README.md)中仅接受 schema、command、options、files、positions、subcommands、exclusive 和 tests。至少一个声明式测试，目录贡献须含正反例。

目录最多 2 MiB。顶层为 `schema: 1`、递增正整数 `sequence`、Unix 秒 `issued` 和 `expires`、撤销摘要数组 `revoked` 与 `packages`。每项含完全相同的 manifest、整数 bytes、sha256、40 位来源 commit 和发布 tag。资产名为 `<id>.json`。catalog.sig 保存对 catalog.json **原始字节**的 Ed25519 分离签名，128 位小写十六进制。拒绝过期、未来、降序和同序不同内容。撤销在本地累积，重新发布要用新版本与新摘要。公钥轮换须先经审核发布带新公钥的 fsh，再用新密钥签更高序号。旧版将拒绝新目录。密钥丢失或泄露时暂停发布，通过独立受信渠道更新程序和撤销清单。

<a id="recommend"></a>
## 发现可选补全

```bash
fsh --completions catalog refresh   # 显式联网，也可使用 refresh --file JSON SIG
fsh --completions recommend
fsh --completions recommend --all --json
fsh --completions recommend --select
```

默认按用途列出本机可新增补全的命令。`--all` 还会按状态列出自定义、内置、已安装、已停用、已固定、已撤销和不兼容项。用 `fsh --completions info 命令名` 查看单包详情。

推荐只检查已验签目录里的命令名，不运行工具或探测版本。PATH 是系统查找命令的目录列表。扫描会跳过空、相对、共享、链接和不可达的目录，Windows 还会检查 PATHEXT。用 `--json` 查看按命令名排序的详细结果和 skipped 中的跳过原因计数，不输出本机路径。tool 和 limits 描述作者核对范围。

`--select` 直接打开可安装项的滚动菜单。上下键移动，空格勾选或取消，回车预览已选项。未勾选时回车预览当前项。预览中按 N 返回修改，Y 确认安装，Esc 退出。总量只计新增包内容，不含索引、临时文件和文件系统分配开销。索引变化后需重新选择。重定向时只列出结果，可用 `install NAME --dry-run` 预览。启动、输入和 Tab 都不触发推荐。
