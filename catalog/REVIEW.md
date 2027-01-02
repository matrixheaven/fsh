# catalog-2 审查与签发记录

基线为 catalog-1 的 7761f3e。保留 40 个命令，其中 kubectl 从 1.2.0 升到 1.2.1，其余 39 个从 1.0.0 升到 1.0.1，新增 160 个 1.0.0。原资产保持不变。已核对上期签名目录，累积撤销集合仍为空，无停更或替代。

## 正式签发

- 独立 AI 静态复核通过，范围为提交 d836f47e72367fadaa8ea91619e50f8453323011 的 200 个包、清单和 build.py。复算 127 份缓存来源摘要，另 73 份仅核对提取内容和元数据。未运行上游程序。清单中的 review 保留候选时的来源核验状态。
- 两次干净构建的目录字节一致。目录序号 2，签发时间字段 2026-12-31 04:45:14 UTC，到期时间 2027-06-29 04:45:14 UTC。正式 catalog.json SHA-256 为 6fde1b28255b444acdbb252408030cfaa2df0360a020a8491ec16c2a57f69c78。
- 正式密钥签名后，两个客户端在 Windows 分组离线安装全部 200 包。40 包从上期升级成功，kubectl 回滚及再次升级通过。202 个资产逐项核对摘要，[正式发布](https://github.com/matrixheaven/fsh-completions/releases/tag/catalog-2) 后在线刷新和安装 kubectl、gemini 通过。

| 分组 | 已有 | 新增命令 |
|---|---:|---|
| @ai | 0 | accelerate, aider, codex, gemini, hf, jupyter, llm, mlflow, openai, sgpt, tensorboard, transformers |
| @backend | 0 | composer, django-admin, erlc, flask, groovy, gunicorn, java, javac, javadoc, nodemon, php, pm2, scala, uvicorn |
| @build | 9 | ant, just, meson, scons |
| @cloud | 0 | az, b2, cdk, cdktf, firebase, heroku, netlify, openstack, rclone, s3cmd, sam, serverless, swift, vagrant, vercel, wrangler |
| @containers | 6 | buildah, nerdctl, runc, skopeo |
| @cpp | 0 | addr2line, ar, clang, gcc, ld, nm, objcopy, objdump, readelf, size, strings, strip |
| @database | 0 | alembic, createdb, dropdb, mariadb, memcached, mysql, mysqldump, pg_dump, pg_isready, pg_restore, psql, redis-cli, sqlite3, vacuumdb |
| @frontend | 0 | astro, eslint, gulp, http-server, mocha, next, nuxt, parcel, prettier, rollup, sass, serve, stylelint, tailwindcss, vitest, webpack |
| @media | 0 | convert, ffmpeg, ffplay, ffprobe, flac, identify, lame, mpv, sox, yt-dlp |
| @mobile | 0 | adb, apksigner, apktool, appium, cordova, expo, fastboot, ideviceinfo, idevicesyslog, ionic |
| @python | 5 | black, hatch, mypy, pipenv |
| @rust | 0 | cargo-audit, cargo-bloat, cargo-deny, cargo-expand, cargo-machete, cargo-nextest, cargo-outdated, cargo-watch |
| @terminal | 0 | btop, eza, htop, less, nano, screen, starship, tmux, tree, watch, xterm, zoxide |
| @tools | 8 | bzip2, pandoc, patch, xz |
| @web | 6 | grunt, jest, nest, ng |
| @windows | 6 | attrib, compact, driverquery, icacls |
| @windows-dev | 0 | ipconfig, netstat, ping, reg, robocopy, schtasks, systeminfo, taskkill, tasklist, tracert, wevtutil, xcopy |

## 复查方式

[inventory.json](inventory.json) 按名称记录示例、参数限制、平台、来源、维护者和规则许可。40 位摘要是 Git blob ID，64 位是下载文件的 SHA-256。包注册表取源归档，手册取下载时的页面。网页可能更新，Debian 版本参考 bookworm 的 amd64 包索引，Windows Server 2025 指文档适用范围。仅对示例入口选取证据，不能推断工具全部版本或所有参数已适配。未执行目标程序。MIT 仅适用于自编静态规则。

v1 不接受加号包名，g++ 与 clang++ 未计入。Windows 斜杠开关按位置值提示。Cargo 插件以可执行文件名注册，不能在 cargo 子命令中注入规则。部分 CLI 入口可能随版本变化，发布前逐项复核。未纳入没有可靠入口证据的候选。

Windows 离线测试对比 v25-baseline 与本次开发构建。200 个包共 232585 字节，最大 2681 字节，780 条内嵌用例及 200 次双横线回退检查。相同参数生成的目录均为 104789 字节。以下命令生成仅供比较的过期预览，固定基线 SHA 用于复现，不可签发。

```powershell
python build.py C:/tools/fsh.exe 7761f3e64ff93d21a467e09d4482cfdfcf9d8652 2 1 1000 catalog.preview.json
```

预览 SHA-256 为 1132a56556e1118912589f69fbb1a334712f7f530030a6599993b9bcea7020aa。主仓测试构建以测试信任根演练 17 组单装、排除、整组、禁用、固定、升级、回滚、移除与离线恢复。旧版回滚夹具使用合成的 0.0.1。500 包合成目录 204753 字节，含前版的索引 150967 字节。

独立贡献者可按 README 和 PR 模板准备包与清单条目。Windows 专用包在 Linux 构建中先检查原件被拒，再对临时副本验证静态语法。正式目录仅引用原件。真实独立贡献者提交到离线安装的流程仍待验收。
