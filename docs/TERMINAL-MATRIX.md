# Windows 终端兼容性与独立终端评估

[查看 Roadmap 2.7 的五宿主实测、窗口截图和交错样本](history/TERMINAL-v2.7.md)。下文保留 2026-12-30 的历史基线。

2026-12-30 在 Windows 11 26300 x64、Ryzen 7 9850X3D 上验证。Release 文件 4,426,752 字节，SHA-256 前缀 `1b0b8d6710a247bb`。[样本、文件指纹和逐组结果](compat/logs/terminal-matrix.json)与[上次测量](compat/logs/s57-latency.json)分开保存。

## 宿主矩阵

同一二进制，默认编辑模式。每个 ConPTY 宿主预热 3 次，首屏采样 21 次，按键和最小 Win32 回显对照各 1,000 次。计时到输出管道收到目标文字，包含宿主耗时，未计 GUI 合成和显示器刷新。首屏预算 30 ms，按键 P95 预算 5 ms。

| 宿主 | 缩放与光标漂移恢复 | Unicode、换行与撤销 | 首屏中位 ms | 按键 P95 ms | Win32 对照 P95 ms | 结论 |
|---|---|---|---:|---:|---:|---|
| 系统 ConPTY | 240 循环通过 | 3 轮通过 | 38.50 | 16.044 | 16.050 | 两项超预算 |
| 微软独立版 ConPTY 1.24.2607.10001 | 240 循环通过 | 3 轮通过 | 16.08 | 0.165 | 0.192 | 两项通过 |
| 经典 Win32 控制台 | 未跑同一缩放夹具 | 未测 | — | — | — | 单独通过原生程序交接、嵌套 Shell、Ctrl+C 与模式恢复 |

空闲 60 秒，两个 ConPTY 会话中 fsh 工作集中位分别为 8.06 和 8.07 MiB，CPU 增量均为 0 ms。本地独立版文件来自 OxideTerm 的配套目录，DLL 和 OpenConsole.exe 的微软签名均有效。没有测试 OxideTerm、Windows Terminal 或 VS Code 的 GUI 绘制。不同字体、输入法候选框及瞬时闪烁仍需前端实测。

## 重绘保护与复现

- 追加普通字符、仅移动光标和结束编辑时，检查实际缓冲区尺寸和光标。失配时丢弃布局，按完整编辑区重画。缩放事件即使最终宽度相同也会使布局失效。保留首屏初始化优化，恢复了逐键同步查询。
- 重绘查询失败时重试一次。已有编辑区连续失败时保留输入并等待下一次绘制，首次绘制无有效尺寸时暂用 80 × 25，禁用该布局的复用。结束编辑时若无法取得坐标，跳过按旧坐标移动。持续断开的控制台无法保证回显。
- [压力测试](../tests/windows/resize_stress.py)每轮包含输入后缩放、输入中缩放、行末追加后退格、宽高快速缩小再还原四组，各 20 次。逐行核对文字、光标、上一行哨兵和清空后的空白行。另注入一次无缩放事件的光标漂移。旧版 `c004534` 显示 `?d abc`，当前构建恢复为 `U> abcd`。若外部程序只覆盖内容且把光标移回原位置，单靠坐标检查无法识别。
- [Unicode 测试](../tests/windows/unicode_console.py)按实测布局检查光标。12 列时家庭 Emoji 在系统版跨 11 列，独立版跨 2 列。独立版屏幕字符接口会将部分组合字符返回为替代字符，另检查 VT 输出含完整组合重音、笑脸与家庭 Emoji。独立版断言针对表中版本。
- 系统版两套测试纳入 Windows CI。独立版使用显式传入的可信 DLL 运行，保持 DLL 与配套的 `x64/OpenConsole.exe` 相对位置。以下命令在仓库根目录用 PowerShell 运行，第二组需要提前将 `$dll` 设为 DLL 的绝对路径。

```powershell
$env:PYTHONUTF8 = '1'
cargo build --release --locked -j 2
$exe = 'target/release/flash-sh.exe'
foreach ($hostName in 'system','standalone') {
    $options = @()
    if ($hostName -eq 'standalone') { $options = @('--conpty-dll', $dll) }
    foreach ($round in 1..3) {
        python tests/windows/resize_stress.py $exe @options
        if ($LASTEXITCODE) { throw 'resize failed' }
        python tests/windows/unicode_console.py $exe @options
        if ($LASTEXITCODE) { throw 'Unicode failed' }
    }
    python bench/interactive_windows.py $exe @options --control-keys 1000 --json "target/$hostName.json"
    if ($LASTEXITCODE) { throw 'benchmark failed' }
}
python tests/windows/classic_console.py $exe
```

## 独立终端产品决策

**本轮保留单文件 fsh，暂缓自研终端。** 两个宿主的最小回显差异已足以解释大部分按键延迟。已有独立宿主能达到管道预算，但缺少实际窗口到屏幕的延迟和输入法数据，尚不足以证明维护新前端的收益。

| 方案 | 能控制的范围 | 代价与风险 | 决策 |
|---|---|---|---|
| 现有终端直接启动 fsh | 行编辑、提示符、子进程交接 | 由外层终端选择宿主 | 默认方案 |
| 独立窗口原型，复用现有终端控件 | 创建 ConPTY、输入、渲染、缩放和关闭 | 配套 DLL 与宿主约 1.12 MiB，另计控件和启动器。需确认分发许可、签名、更新与回退 | 有明确窗口需求时优先试验 |
| 自研完整终端 | 渲染、字体回退、IME、无障碍、标签页与会话管理 | 需长期维护 VT 解析、选择复制、滚动缓冲和图形兼容 | 暂缓 |

原型应单独打包，由窗口进程创建伪控制台并启动原版 fsh，异步读写管道、响应设备查询、按字符网格传递尺寸、关闭时回收进程。避免在已有慢宿主内再嵌套一层并转发回原窗口。启动失败时保留直接运行 fsh 的路径。不要从其他应用目录自动加载 DLL。

重新评估时，先在目标 GUI 中同机比较现有终端和单窗口原型的可见首屏、按键至绘制完成的 P95、空闲资源及包体。复跑本矩阵，并检查中文输入法、字体缩放、多显示器、全屏程序、Ctrl+C、后台作业和关闭后进程回收。只有可见延迟改善且没有显示或交接回归，再考虑扩大功能。
