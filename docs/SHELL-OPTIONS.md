# fsh 选项清单 · S02、S23–S28、S30–S55

当前行为见 [v2.1](history/ROADMAP-v2.1.md) 和 [v2.2 第五批](history/ROADMAP-v2.2.md#release)。范围是当前 fsh 的 `set -o` 和 `shopt` 无参数清单。默认值按无启动文件、非登录 Shell 记录。斜线左边为脚本，右边为交互，单值表示两者相同。探针请在独立会话的临时目录运行，先开关选项，再另起一行输入例子。涉及文件的例子先准备所述文件。

- **完整** 表示已有执行路径，覆盖表内描述的开关语义。此清单不保证所有 GNU Bash 边界都兼容。
- **部分** 表示有行为，但只覆盖部分场景，或有平台、交互、嵌套等限制。
- **仅识别** 表示没有控制目标行为的读取点。当前为 0 项。另有 1 项 `nolog` 只兼容状态，计入部分支持，不能用来保护隐私。
- **拒绝** 表示不允许用该接口开启。`login_shell` 属于启动状态，另外两项涉及尚未提供的运行模式。

## 入口与定位

用 `help --support set NAME` 或 `help --support shopt NAME` 查询实现程度，四级对应 `full`、`partial`、`recognized`、`rejected`。已登记名称返回 0，未知名称返回 1，参数错误返回 2。开关状态仍用 `shopt -q` 或 `shopt -qo` 查询。

`set` 表中的短选项用 `set -字母` 开、`set +字母` 关。所有名字也能用 `set -o NAME`、`set +o NAME` 或 `shopt -so NAME`、`shopt -uo NAME`。`shopt` 表用 `shopt -s NAME`、`shopt -u NAME`。启动参数对应 `-o/+o` 和 `-O/+O`。只读和拒绝项以表内说明为准。

[选项登记和查询](../src/builtins.rs)见 `set_opt_entries`、`set_opt`、`shopt_is_enabled`、`shopt`。表中读取点以 `src/` 为根，斜线后列出函数、字段或搜索词。常用入口有 [执行器](../src/shell.rs)、[展开](../src/expand.rs)、[解析器](../src/parser.rs)、[交互循环](../src/interactive/mod.rs) 和 [启动参数](../src/main.rs)。

**回归索引**　用斜线后的函数名定位行为测试。[rust](../tests/compat_regressions.rs) 随 Cargo 运行，[shell](../tests/conformance/semantics_v22.py) 运行脚本和文件系统测试，[win](../tests/windows/interactive_v22.py) 与 [pty](../tests/windows/partial_v22.py) 使用 Windows ConPTY。平台列表示该回归的适用范围，实测系统见[第五批记录](history/ROADMAP-v2.2.md#results5)。完整项的“表内无已知差异”仅限本行探针。

## set

| 类别 | 名称 | 默认 | 入口 | 状态 | 读取点 | 平台 | 行为测试 | 剩余差异或限制 | 行为对照 |
|---|---|---|---|---|---|---|---|---|---|
| set | `allexport` | off | `-a/+a` | 部分 | `shell.rs/set_scalar_mode` | 跨平台 | `shell/scope` | 数组不导出到环境 | 赋值 `X=abc` 后，`env` 出现 X。整数赋值会导出，数组不导出 |
| set | `braceexpand` | on | `-B/+B` | 完整 | `expand.rs/nobraceexpand` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `echo a{1,2}` 开时输出 a1 a2，关时保留花括号 |
| set | `emacs` | off/on | `-o/+o` | 部分 | `interactive/mod.rs、editor.rs/edit_mode` | Windows | `pty/editing` | 未覆盖所有 Readline 绑定 | 交互输入 abc 后按 Ctrl+A 回行首，关闭编辑后不走该键位 |
| set | `errexit` | off | `-e/+e` | 部分 | `shell.rs/errexit` | 跨平台 | `shell/errors` | 复杂嵌套条件未穷举 | `false; echo after` 跳过 after。另测条件函数和失败管道 |
| set | `errtrace` | off | `-E/+E` | 部分 | `shell.rs/run_func_with_traps` | 跨平台 | `shell/errors` | 嵌套陷阱未穷举 | `trap 'echo hit' ERR; f(){ false; :; }; f` 在函数内打印 hit |
| set | `functrace` | off | `-T/+T` | 部分 | `shell.rs/finish_func_traps` | 跨平台 | `shell/debug` | 动态重设陷阱未穷举 | `trap 'echo hit' RETURN; f(){ :; }; f` 在函数返回时打印 hit |
| set | `hashall` | on | `-h/+h` | 完整 | `shell.rs/resolve_for_execution` | 跨平台 | `rust/hashall_execution_and_subshell_isolation` | 表内无已知差异 | 运行外部程序后 `hash -t 名称` 可查，关闭时返回 1 |
| set | `histexpand` | off | `-H/+H` | 部分 | `interactive/history/expansion.rs/scan` | Windows | `pty/shared` | 不支持全部事件修饰符 | 交互输入 `set -H` 后另起一行输入 `echo hello`，再输入 `!!` 重放 |
| set | `history` | off/on | `-o/+o` | 部分 | `interactive/mod.rs/history_enabled` | Windows | `pty/shared` | 历史文件使用自有转义 | 交互执行 `echo marker` 后用上箭头回看，关闭后不再收录新行 |
| set | `ignoreeof` | off | `-o/+o` | 部分 | `interactive/mod.rs/ignoreeof` | Windows | `pty/editing` | 仅真终端 | 真终端按 IGNOREEOF 忽略连续空行 Ctrl+D，默认 10 次，提交输入后重新计数 |
| set | `interactive-comments` | on | `-o/+o` | 完整 | `parser.rs/skip_blanks` | 跨平台 | `rust/s02_interactive_comments_shared_state` | 表内无已知差异 | 交互下下一行 `echo a # b` 开时输出 a，关时输出 a # b |
| set | `keyword` | off | `-k/+k` | 部分 | `parser.rs/keyword_assignments` | 跨平台 | `shell/scope` | 复杂引用赋值未穷举 | `env X=abc` 的尾部赋值交给 Shell 处理，可用 `echo X=abc` 对照参数消失 |
| set | `monitor` | off | `-m/+m` | 部分 | `shell.rs/run_multi_pipeline` | Windows | `pty/jobs` | 原生前台键盘交接受限 | 开启 lastpipe 后执行 `echo ok \| read x`，monitor 开时 x 不留在当前 Shell |
| set | `noclobber` | off | `-C/+C` | 部分 | `shell.rs/noclobber` | 跨平台 | `shell/paths` | Windows文件符号链接需权限 | 已有普通文件时 `echo x >file` 失败，`>\|file` 可覆盖 |
| set | `noexec` | off | `-n/+n` | 部分 | `shell.rs/noexec` | 跨平台 | `shell/inputs` | 不做运行期检查 | `fsh -n -c 'echo hi'` 仅检查语法，无输出 |
| set | `noglob` | off | `-f/+f` | 完整 | `expand.rs/noglob` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 存在 a.txt 时 `echo *.txt` 仍输出字面模式 |
| set | `nolog` | off | `-o/+o` | 部分 | `builtins.rs/set_opt` | 跨平台 | `rust/s43_nolog_state_only` | 仅状态兼容，无隐私保护 | 仅状态兼容。shopt -qo nolog 和 SHELLOPTS 反映开关，不关闭历史和跟踪 |
| set | `notify` | off | `-b/+b` | 部分 | `interactive/editor.rs/read、jobs.rs/notify_completed` | Windows | `pty/jobs` | 系统行输入延至提示符 | `set -mb; sleep 2 &` 在 Windows 行编辑期间报告完成。用 `set -m +b` 延至下次主提示符，`set +m +b` 关闭自动通知。系统行输入回退只在提示符前检查。 |
| set | `nounset` | off | `-u/+u` | 部分 | `expand.rs/nounset` | 跨平台 | `shell/errors` | 间接引用边界未穷举 | `unset x; echo "$x"` 报未绑定变量，空数组整体展开成功，缺失元素报错 |
| set | `onecmd` | off | `-t/+t` | 部分 | `shell.rs/onecmd` | 跨平台 | `shell/inputs` | 命令字符串仍整体执行 | 两行脚本用 `fsh -t file` 启动，只执行首个顶层输入单元 |
| set | `physical` | off | `-P/+P` | 部分 | `builtins.rs/physical` | 跨平台 | `shell/paths` | UNC待实测 | `cd link; pwd` 显示物理目录，需有目录符号链接 |
| set | `pipefail` | off | `-o/+o` | 完整 | `shell.rs/run_multi_pipeline` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `false \| true; echo $?` 从 0 变为 1 |
| set | `posix` | off | `-o/+o` | 部分 | `builtins.rs/set_opt、source` | 跨平台 | `shell/inputs` | 未覆盖所有 POSIX 规则 | `set -o posix; shopt -q inherit_errexit` 返回 0，仅实现部分 POSIX 规则 |
| set | `privileged` | off | `-p/+p` | 拒绝 | `builtins.rs/set_opt、main.rs` | 跨平台 | `rust/s02_unsupported_modes_never_claim_protection` | 不提供特权模式 | `set -p` 报不支持并返回 2，状态保持关闭 |
| set | `verbose` | off | `-v/+v` | 完整 | `shell.rs/trace_input_line` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `fsh -v -c 'echo hi'` 把输入行写到 stderr |
| set | `vi` | off | `-o/+o` | 部分 | `interactive/editor.rs/edit_mode` | Windows | `pty/editing` | 仅部分命令 | 输入 abc 后按 Esc、0、x 删除首字符，只提供部分 vi 操作 |
| set | `xtrace` | off | `-x/+x` | 部分 | `shell.rs/trace` | 跨平台 | `shell/debug` | PS4 不执行命令替换 | `echo hi` 额外向 stderr 写执行轨迹，支持 BASH_XTRACEFD、PS4 简单变量和 source 深度 |

## shopt

| 类别 | 名称 | 默认 | 入口 | 状态 | 读取点 | 平台 | 行为测试 | 剩余差异或限制 | 行为对照 |
|---|---|---|---|---|---|---|---|---|---|
| shopt | `assoc_expand_once` | off | `-s/-u` | 部分 | `shell.rs/assoc_expand_once` | 跨平台 | `shell/scope` | 仅部分下标路径 | `declare -A a=([x]=1); k=x; [[ -v 'a[$k]' ]]` 仍展开一次。开启时 `test -v 'a[$k]'` 按字面键检查 |
| shopt | `autocd` | off | `-s/-u` | 部分 | `shell.rs/run_external_opts` | 跨平台 | `rust/s30_autocd_only_after_command_lookup` | 只在交互命令未命中时尝试 | 交互会话中未命中命令时，输入目录名按 cd -- 处理 |
| shopt | `cdable_vars` | off | `-s/-u` | 部分 | `builtins.rs/cd_impl` | 跨平台 | `shell/paths` | 仅常规查找失败后尝试 | 常规查找失败后按变量值切换并打印，真实目录优先 |
| shopt | `cdspell` | off | `-s/-u` | 部分 | `builtins.rs/cd_impl` | 跨平台 | `rust/s31_cdspell_priority_and_ambiguity` | 歧义路径拒绝跳转 | 交互 cd 常规查找和变量回退失败后修正唯一的近似路径 |
| shopt | `checkhash` | off | `-s/-u` | 完整 | `shell.rs/lookup_command` | 跨平台 | `rust/hashall_execution_and_subshell_isolation` | 表内无已知差异 | 已缓存程序被移走后，重新搜索 PATH 并执行下一份 |
| shopt | `checkjobs` | off | `-s/-u` | 部分 | `jobs.rs/check_exit` | Windows | `pty/jobs` | 仅拦截首次交互退出 | 有活动作业时首次交互退出列出作业，连续再次退出放行 |
| shopt | `checkwinsize` | on | `-s/-u` | 部分 | `shell.rs/refresh_window_size` | Windows | `win/size` | 直接外部命令且stderr为终端 | 前台外部程序返回时从终端 stderr 更新 LINES、COLUMNS |
| shopt | `cmdhist` | on | `-s/-u` | 部分 | `interactive/history.rs/record` | Windows | `pty/shared` | 只折叠可安全合并的行 | 关闭时按物理行记录，开启时保留完整命令 |
| shopt | `complete_fullquote` | on | `-s/-u` | 部分 | `interactive/completion.rs` | Windows | `win/completion` | 简单变量引用规则 | 开时转义文件名中的美元符，关时允许简单 $NAME 展开 |
| shopt | `direxpand` | off | `-s/-u` | 部分 | `interactive/completion/files.rs` | Windows | `win/completion` | 仅简单前缀 | Windows Tab 补全时将开头的目录变量或波浪号写成展开路径 |
| shopt | `dirspell` | off | `-s/-u` | 部分 | `interactive/completion/files.rs` | Windows | `win/completion` | 歧义时不自动纠正 | Windows Tab 在不存在的目录分量上尝试纠错，保留文件名前缀 |
| shopt | `dotglob` | off | `-s/-u` | 完整 | `expand.rs/dotglob` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 有 .hidden 时 `echo *` 包含它 |
| shopt | `execfail` | off | `-s/-u` | 部分 | `shell.rs/exec_builtin` | 跨平台 | `shell/errors` | 子 Shell 仍退出 | 顶层 exec 找不到程序可继续，子 Shell 仍退出 |
| shopt | `expand_aliases` | off/on | `-s/-u` | 部分 | `shell.rs/aliases_for_parser` | 跨平台 | `shell/inputs` | 已解析的命令不回溯 | 定义 `alias hi='echo ok'` 后，在下一行调用 hi 会展开。交互启动默认开启 |
| shopt | `extdebug` | off | `-s/-u` | 部分 | `shell.rs/run_func_with_traps` | 跨平台 | `shell/debug` | 无完整调试器 | 联动 functrace 和 errtrace，DEBUG 回调返回 2 退出当前函数或 source，未实现全套调试器行为 |
| shopt | `extglob` | off | `-s/-u` | 部分 | `parser.rs/EXTGLOB、expand.rs/extglob` | 跨平台 | `shell/patterns` | 解析开关有进程级状态 | 在下一行 `echo @(a\|b)` 匹配文件 a 和 b。解析开关仍有进程级状态 |
| shopt | `extquote` | on | `-s/-u` | 完整 | `expand.rs/expand_parts` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | x 未设置时，`echo "${x:-$'a\tb'}"` 开时解码制表符 |
| shopt | `failglob` | off | `-s/-u` | 完整 | `expand.rs/failglob` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 无匹配时 `echo absent_s02*` 报错并阻止命令执行 |
| shopt | `force_fignore` | on | `-s/-u` | 部分 | `interactive/programmable.rs/filter_files` | Windows | `win/completion` | 不覆盖回调返回值 | FIGNORE 过滤后没有候选时，关可恢复被忽略的文件 |
| shopt | `globasciiranges` | on | `-s/-u` | 部分 | `pattern.rs/configure_ranges` | 跨平台 | `rust/s37_ranges_switch_without_cache_leaks` | 排序依赖系统区域库 | 关时按 LC_ALL、LC_COLLATE、LANG 选择可用的本地区域排序 |
| shopt | `globskipdots` | on | `-s/-u` | 完整 | `expand.rs/globskipdots` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 关闭后 `echo .*` 可包含 . 和 ..，需未设置 GLOBIGNORE |
| shopt | `globstar` | off | `-s/-u` | 部分 | `expand.rs/globstar` | 跨平台 | `shell/patterns` | 遍历上限256层 | `echo **/a.txt` 可跨多层目录匹配，不沿目录链接递归，遍历有 256 层上限 |
| shopt | `gnu_errfmt` | off | `-s/-u` | 部分 | `shell.rs/errmsg` | 跨平台 | `rust/s38_gnu_source_lines_and_status` | 只改有位置的Shell诊断 | 开时可定位错误使用 文件名:行号: 格式 |
| shopt | `histappend` | off | `-s/-u` | 部分 | `interactive/history.rs/save` | Windows | `pty/shared` | 共享文件变更后跳过过期删除 | 开启时追加，关闭时在快照不变时同步显式删除 |
| shopt | `histverify` | off | `-s/-u` | 部分 | `interactive/mod.rs/loop_commands` | Windows | `pty/shared` | 系统行输入只预览 | 开启历史展开后输入 `!!`，Windows 编辑器回填并等待确认，系统行输入仅预览 |
| shopt | `hostcomplete` | on | `-s/-u` | 部分 | `interactive/completion/files.rs` | Windows | `win/hosts` | 只读显式本地HOSTFILE | Windows Tab 为 @ 和 user@ 添加显式 HOSTFILE 中的本地主机名 |
| shopt | `huponexit` | off | `-s/-u` | 部分 | `jobs.rs/hangup` | 跨平台 | `rust/s39_hangup_login_only` | Windows原生进程受作业对象约束 | 交互登录 Shell 退出时向仍受管理的活动作业发送挂断通知 |
| shopt | `inherit_errexit` | off | `-s/-u` | 完整 | `expand.rs/inherit_errexit` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `set -e; x=$(false; echo ok)` 的子 Shell 在 false 处退出 |
| shopt | `interactive_comments` | on | `-s/-u` | 完整 | `parser.rs/skip_blanks、interactive/editor.rs/draw` | 跨平台 | `rust/s02_interactive_comments_shared_state` | 表内无已知差异 | 交互关闭后 `echo a # b` 保留 # b，编辑器也不标为注释 |
| shopt | `lastpipe` | off | `-s/-u` | 完整 | `shell.rs/run_multi_pipeline` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 关闭 monitor 时 `echo ok \| read x` 让当前 Shell 的 x 为 ok |
| shopt | `lithist` | off | `-s/-u` | 部分 | `interactive/history.rs/record` | Windows | `pty/shared` | 依赖cmdhist | cmdhist 开启时保留换行，关闭时仅折叠可安全合并的行 |
| shopt | `localvar_inherit` | off | `-s/-u` | 部分 | `builtins.rs/declare、shell.rs/localvar_inherit` | 跨平台 | `shell/scope` | 不继承引用属性 | `x=out; f(){ local x; echo "$x"; }; f` 输出 out |
| shopt | `localvar_unset` | off | `-s/-u` | 部分 | `shell.rs/unset_raw` | 跨平台 | `shell/scope` | 多层引用未穷举 | `x=global; f(){ local x=local; g; echo "${x-unset}"; }; g(){ unset x; }; f` 关时输出 global，开时输出 unset |
| shopt | `login_shell` | off | `-s/-u` | 拒绝 | `main.rs/startup.login、builtins.rs/shopt` | 跨平台 | `rust/s55_login_shell_is_read_only` | 启动时决定，运行时只读 | `shopt -s login_shell` 返回 1，`fsh -l` 启动时才置位 |
| shopt | `mailwarn` | off | `-s/-u` | 部分 | `interactive/mail.rs` | Windows | `win/mail` | 依赖访问时间更新 | 主提示符前检查配置的邮箱，开时报告访问时间变化 |
| shopt | `no_empty_cmd_completion` | off | `-s/-u` | 部分 | `interactive/completion.rs` | Windows | `pty/aliases` | 仅编辑器命令行 | Windows 下空命令行按 Tab 不生成候选 |
| shopt | `nocaseglob` | off | `-s/-u` | 部分 | `expand.rs/nocaseglob` | 跨平台 | `shell/patterns` | 依赖卷的大小写规则 | 仅有 A.txt 时 `echo a*.txt` 可匹配它，大小写敏感文件系统上对照 |
| shopt | `nocasematch` | off | `-s/-u` | 部分 | `shell.rs/eval_cond、expand.rs/nocasematch` | 跨平台 | `shell/patterns` | 区域排序依赖宿主 | `[[ A == a ]]` 返回 0，替换模式也读取此项 |
| shopt | `noexpand_translation` | off | `-s/-u` | 部分 | `translation.rs、expand.rs` | 跨平台 | `rust/s41_offline_translations_and_fallback` | 仅UTF-8单数消息 | 命中本地 MO 译文时，开启后原样保留变量，关闭后展开简单变量 |
| shopt | `nullglob` | off | `-s/-u` | 完整 | `expand.rs/nullglob` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 无匹配时 `set -- absent_s02*; echo $#` 从 1 变为 0 |
| shopt | `patsub_replacement` | on | `-s/-u` | 完整 | `expand.rs/patsub_replacement` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `x=abc; echo "${x/b/[&]}"` 开时打印 a[b]c，关时打印 a[&]c |
| shopt | `posix_path` | off | `-s/-u` | 部分 | `path.rs/path_style` | Windows | `interop/s63_s66_scripts` | 仅标量 PATH | 开启后转换为冒号列表，关闭恢复本机格式 |
| shopt | `progcomp` | on | `-s/-u` | 部分 | `interactive/programmable.rs/progcomp` | Windows | `pty/aliases` | 仅支持部分补全规范 | 注册 `complete -W 'a b' demo` 后输入 demo 和空格，Tab 出现自定义候选 |
| shopt | `progcomp_alias` | on | `-s/-u` | 部分 | `interactive/completion.rs` | Windows | `pty/aliases` | 限字面别名链64层 | Windows 下简单别名继承原命令补全并计入固定参数 |
| shopt | `promptvars` | on | `-s/-u` | 部分 | `interactive/prompt.rs/promptvars` | Windows | `pty/editing` | 仅简单变量 | `PS1='$USER> '` 开时展开变量，受提示符实现范围限制 |
| shopt | `restricted_shell` | off | `-s/-u` | 拒绝 | `builtins.rs/shopt、main.rs` | 跨平台 | `rust/s02_unsupported_modes_never_claim_protection` | 不提供受限模式 | `shopt -s restricted_shell` 返回 1，再查仍关闭 |
| shopt | `shift_verbose` | off | `-s/-u` | 完整 | `builtins.rs/shift` | 跨平台 | `rust/s02_shift_verbose_preserves_parameters` | 表内无已知差异 | `set -- a; shift 3` 仍返回 1，新增越界诊断，参数不变 |
| shopt | `sourcepath` | on | `-s/-u` | 完整 | `builtins.rs/source` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | 当前目录无脚本时 `source demo` 开时能找到 PATH 中的 demo |
| shopt | `strict_line_endings` | off | `-s/-u` | 部分 | `shell.rs/strip_data_cr、expand.rs` | 跨平台 | `shell/endings` | 非 Windows 不转换CRLF | Windows 上 `x=$(printf 'a\r\n')` 开时保留 CR，非 Windows 无此转换 |
| shopt | `varredir_close` | off | `-s/-u` | 完整 | `shell.rs/varredir_close` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `: {fd}>file; echo ok >&"$fd"` 第二条因描述符已关闭而失败 |
| shopt | `xpg_echo` | off | `-s/-u` | 完整 | `builtins.rs/echo_impl` | 跨平台 | `rust/s55_full_behaviors` | 表内无已知差异 | `echo 'a\tb'` 不加 -e 也输出制表符 |

## 升级与迁移

### v2.2 默认开启项速查

这五个开关的默认值沿用原值，升级后开始影响行为。需要覆盖默认设置时，可将对应命令放在交互启动文件中。非交互脚本应在相关命令之前显式设置。

| 选项 | 生效范围 | 如何关闭及影响 |
|---|---|---|
| `checkwinsize` | 前台外部程序返回后更新终端尺寸 | `shopt -u checkwinsize` 保留手动行列值 |
| `complete_fullquote` | 补全时保护字面美元符 | `shopt -u complete_fullquote` 允许简单变量在执行时展开，可能改变文件名 |
| `force_fignore` | 全部候选均被 FIGNORE 忽略时仍过滤 | `shopt -u force_fignore` 可恢复候选，`unset FIGNORE` 停止后缀过滤 |
| `globasciiranges` | 默认保持字符顺序 | `shopt -u globasciiranges` 改用可用的区域排序，结果可能跨机器变化 |
| `hostcomplete` | 从显式 HOSTFILE 加入本地主机候选 | `shopt -u hostcomplete` 或 `unset HOSTFILE` 停止读取 |

### v2.2 第三批

- Windows 行编辑器默认开启 `hostcomplete`。只有显式设置 `HOSTFILE` 才从本地 UTF-8 hosts 文件添加 `@前缀` 和 `user@前缀` 候选。每次按 Tab 重新读取，文件上限 1 MiB，支持 IPv4、IPv6、别名和 # 注释。不会查询 DNS 或处理包含指令。用 `shopt -u hostcomplete` 停止添加主机名，仍可补全文件及已注册的候选。
- `$"…"` 可读取 `TEXTDOMAINDIR/区域/LC_MESSAGES/TEXTDOMAIN.mo`。依次采用 LC_ALL、LC_MESSAGES、LANG 的首个非空值，按完整区域、去编码区域和语言查找。仅支持 UTF-8 单数消息，目录文件上限 8 MiB，单条译文上限 64 KiB。默认展开译文中的简单变量，`shopt -s noexpand_translation` 保留原文。含命令替换等复杂表达式的译文整体按字面处理。C、POSIX、缺失或损坏的目录回到普通双引号语义。
- 交互会话仅对显式配置的 MAILPATH 或 MAIL 在主提示符前检查，MAILPATH 优先。MAILCHECK 默认 60 秒，0 表示每次提示，取消设置或无效值停止检查。首次建立基线，随后邮箱增长或轮换可触发新邮件提示。开启 `shopt -s mailwarn` 才额外报告未改写邮箱的访问时间前移。访问时间不更新时无法推断已读。不会执行 MAILPATH 的自定义消息表达式。
- `set -o nolog` 只改变可查询的选项状态，`set +o nolog` 清除此状态。**它不会关闭历史、阻止 HISTFILE 写入或关闭 xtrace，也不提供隐私保护。**

### v2.2 第二批

- Windows 编辑器默认开启 `complete_fullquote`。例如文件名 `cash$VAR one.txt` 中的美元符会被转义。关闭后简单的 `$NAME` 可能在执行时展开，处理字面文件名建议保留默认值。单引号、显式转义和回调的 `compopt -o noquote` 仍按各自的引用规则处理。S33 的目录变量前缀继续由 `direxpand` 控制。
- `FIGNORE=.o:.tmp` 过滤默认和 `complete -f` 文件候选，保留目录和回调主动返回的结果。若只剩被忽略文件，默认不补全，`shopt -u force_fignore` 允许恢复候选。清空 FIGNORE 可完全取消过滤。
- `globasciiranges` 保持默认开启可获得稳定的字符范围。关闭后，文件展开、case 和 `[[ == ]]` 的范围按 LC_ALL、LC_COLLATE、LANG 依次选取首个非空值。Windows 使用系统排序，Unix 使用已安装区域的排序。C、POSIX 或无法识别的区域回到字符顺序。操作系统和区域数据库可能影响结果。
- `shopt -s gnu_errfmt` 使有位置的 Shell 诊断使用 `文件名:行号: 消息`。依赖旧格式的工具可保持默认关闭。外部程序自行写出的 stderr 原样传递。
- `shopt -s huponexit` 在交互式登录 Shell 正常退出时通知活动作业，跳过已完成、已 disown 和进程替换任务。首次 checkjobs 提醒期间不发送。运行中和暂停的线程作业有机会运行 HUP trap，所有作业共用 500 毫秒收尾时间。Windows 仅给支持 fsh 软信号的进程发送通知，原生程序仍按 Job Object 策略收尾，disown 也不解除操作系统限制。Unix 给受管理的进程组发送 SIGHUP，并对已停止的作业发送 SIGCONT。

### v2.2 第一批

- `autocd`、`cdspell`、`dirspell`、`direxpand` 默认关闭。`autocd` 仅在交互会话中查不到命令且操作数是目录时尝试 `cd --`。`cdspell` 只对交互式显式目录参数做纠错。每级目录允许增删、替换一个字符或交换相邻字符，多条路径同时匹配则不跳转。原生 UNC 和盘符相对路径不做拼写纠正。
- Windows 原生行编辑器支持 `dirspell` 修正 Tab 候选、`direxpand` 改写路径前缀。支持开头的 `$NAME/`、`${NAME}/` 和波浪号加斜杠，不求值复杂表达式。关闭展开时保留变量写法，必要时补引号。补全和 cd 纠错分开控制。
- `checkwinsize` 默认开启。直接启动的外部程序退出时，若该命令的 stderr 连接终端，则手工设定的 `LINES` 和 `COLUMNS` 可能被可见行列数覆盖。用 `shopt -u checkwinsize` 保留手工值，编辑器仍响应窗口大小变化。管道子 Shell 中的更新不会写回父 Shell。

### 从 2.0.0 升级

- `shopt -s extdebug` 同时打开 `set -ET`，关闭时两项也会关闭。需保留其中一项时，切换后再用 `set` 设置。未开启 functrace 时，外层 DEBUG 不跟进 source。PS4 支持简单参数，不执行命令替换，跟踪前缀中的变量值会出现在日志里。
- `localvar_inherit` 和 `local -I` 继承 nameref 的目标名称，不继承引用属性。要修改目标变量，请显式声明 `local -n`。开启 `assoc_expand_once` 后，`[[ -v 'a[$k]' ]]` 仍会展开一次简单下标，`test -v 'a[$k]'` 保留字面键。复杂下标的兼容范围仍有限。

- `shopt -s execfail` 让顶层脚本在程序启动失败后有机会处理状态。`set -e` 仍适用，建议用 `if exec ...; then ...; else ...; fi` 显式处理。成功启动后，即使子程序返回 127，原脚本也不会继续。`shopt -s cdable_vars` 只在显式目录参数常规查找失败后尝试变量值，成功时会打印该值。
- 默认 `cmdhist` 开启，简单循环的换行会合并成分隔符。注释、跨行引号、here-doc 等复杂输入保留原文。需要始终保留整条命令和原换行时用 `shopt -s cmdhist lithist`。关闭 `cmdhist` 后按物理行记录，单行历史可能只是脚本片段，回放前先检查内容。
- **共享历史文件**　`histappend` 默认关闭。退出时仅将 `history -d` 或 `history -c` 显式删除的已加载条目从未变化的快照移除，内存容量淘汰不算删除。文件与最近快照不符时优先合并，跳过过期删除。要维持旧版的追加策略，请在 `.fshrc` 设置 `shopt -s histappend`。两种模式都遵守 `HISTFILESIZE` 和 `erasedups`。`history -a` 仍只提交待追加记录，`-n` 读入未读条目，`-w` 仍会覆盖文件。
- Windows 下 `progcomp_alias` 默认开启。已单独注册的别名补全优先，其余简单字面别名沿链查找首个注册项，遇到环或达到 64 层停止，回调收到含固定参数的命令行。含管道、重定向或命令替换的别名不展开。`shopt -s no_empty_cmd_completion` 可让空行 Tab 跳过补全。
- `shopt -s checkjobs` 后，交互会话遇到运行中或暂停的作业会在第一次 `exit` 或 Ctrl+D 时列出作业。再次退出会结束会话。先用 `wait` 取状态，或执行其他命令使退出提醒重新生效。已完成作业不拦截退出。

### 早期版本

- `set -H` 现在会在交互终端启用历史展开。默认仍关闭。以前在启动文件里设置过它、且路径含感叹号时，删除该设置或改用 `set +H`。开启后用单引号保护字面量。脚本、`-c` 和 `read` 数据不经过这一步。

- `shift_verbose` 默认关闭。启用后如有脚本靠 stderr 为空判成功，改为检查返回值，或在可预期的越界前先检查 `$#`。省略计数时诊断不带数字。负数仍单独报错。
- `interactive-comments` 和 `interactive_comments` 共享状态，同时反映到 `SHELLOPTS` 和 `BASHOPTS`。曾关闭该选项又依赖行尾注释的交互配置应恢复 `shopt -s interactive_comments`。要传字面井号请引用 `'#'`。已解析的同一行不追溯修改，非交互脚本始终识别注释。
- 以前 `set -p` 会静默成功，`shopt -s restricted_shell` 可能显示已受限。现在启动参数 `-p`、`-r`、`--restricted`、`-o privileged`、`-O restricted_shell` 和以 rbash 文件名启动都在运行用户命令前返回 2。运行中 `set` 拒绝时返回 2，`shopt` 返回 1。脚本如需隔离必须使用宿主权限控制并在失败时停止。仅为复原关闭状态可用 `set +p` 和 `shopt -u restricted_shell`。

[黑盒回归](../tests/compat_regressions.rs)中 `s25_option_support` 核对全部 78 个入口的查询结果。 `s02_option_inventory_matches_both_startup_modes` 核对两种启动方式的完整选项列表和默认值。`s02_option_round_trips` 逐项核对可写入口，noexec 通过启动时切换验证。`s55_behavior_registry` 检查 78 项的测试函数及平台登记，完整项通过四组行为测试覆盖。终端和文件系统的未测范围见第五批记录。
