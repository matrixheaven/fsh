# 补全目录维护与签发

源码在 fsh 的 catalog/，以下命令从仓库根目录运行。正式资产托管在 matrixheaven/fsh 的 catalog-SEQ 标签下。记录被复核的 fsh 提交与发布标签之间的对应关系。

只接受静态数据。检查来源与授权、工具版本、参数位置、说明、回退和正反例。独立复核变更，禁止在有写权限或签名密钥的环境中执行贡献者代码。CI 用基线脚本和固定 fsh，对 PR 仅取 packages 数据。验证脚本和工作流变更另行审核。

1. 从审核通过的固定提交创建全新干净工作树，确认包版本递增、无重复命令。记录 SHA、上期序号、累积撤销摘要、发布时间和过期日。使用下一个序号和 Unix 秒运行 `python -I catalog/build.py FSH COMMIT SEQ ISSUED EXPIRES catalog.json`，每个撤销追加 `--revoke HEX`。重新构建并比对原始字节。发布前移除被撤销的包或换为修订版。
2. 在独立受控环境用 Ed25519 私钥对目录原文签名。例如 `openssl pkeyutl -sign -rawin -inkey PRIVATE_KEY -in catalog.json -out signature.bin`。将 64 字节签名编码为 128 位小写十六进制写入 catalog.sig。私钥不进入工作树、日志或 CI。用带正式公钥的 fsh 在隔离 HOME 运行 `catalog refresh --file catalog.json catalog.sig` 和分组离线安装。
3. 在主仓创建 catalog-SEQ 草稿 Release，注明经审核的源码提交，上传 catalog.json、catalog.sig 和对应的各个 JSON 原件。逐一复核摘要，发布时指定 `--latest=false`，不占用程序下载入口。再运行 `python catalog/snapshot.py FSH catalog.json catalog.sig`，其中 FSH 为带正式公钥的客户端路径。核对序号、发布时间和撤销列表后提交 `catalog/distribution/current`。该文件由 128 位十六进制签名、一个 LF 和目录原始字节组成，必须保持原始字节。合并后用空 HOME 在线刷新并安装一个包。记录新增、升级、停更、替代、撤销及原因。禁止覆盖旧资产。到期前用更高序号续签。
4. 停更时从后续目录移除并公布最后可用版本。提供替代命令及手动换源说明。收到安全报告先暂停发布，私下复核后在新目录累积撤销受影响摘要，验证旧缓存被拒、内置规则可用。撤销不能靠重新加入旧摘要解除。作者可通过 issue 提交来源与修复证据申请独立复审，涉及安全问题走私密渠道。复核通过后发布新版本。轮换密钥须审核主仓库的新公钥并先发行新客户端，旧客户端保留上次验证结果。
