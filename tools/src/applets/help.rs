//! Usage for the installed programs.
use crate::shell::Io;

const ENGLISH: &str = include_str!("help.en.txt");
const MANUAL: &str = include_str!("help.txt");

fn short_help(name: &str) -> bool {
    !matches!(
        name,
        "du" | "ls" | "sort" | "grep" | "egrep" | "fgrep" | "touch" | "nl" | "od"
    )
}

pub(crate) fn requested(name: &str, args: &[String]) -> bool {
    matches!(args, [flag] if flag == "--help" || (flag == "-h" && short_help(name)))
}

#[cold]
pub(crate) fn show(name: &str, short: bool, io: &Io, zh: bool) -> Option<i32> {
    let manual = if zh { MANUAL } else { ENGLISH };
    let (syntax, body) = manual.split("\n\n").find_map(|entry| {
        let (heading, body) = entry.split_once('\n')?;
        let (names, syntax) = heading.split_once(' ').unwrap_or((heading, ""));
        names
            .split(',')
            .any(|alias| alias == name)
            .then_some((syntax, body))
    })?;
    let usage = format!("{name} {syntax}");
    let usage = usage.trim_end();
    let text = if short {
        format!("{name}: {usage}\n")
    } else {
        let flags = if short_help(name) {
            "-h, --help"
        } else {
            "--help"
        };
        let full = if zh {
            "查看完整帮助"
        } else {
            "Show help"
        };
        let (status, warning) = notes(name, zh);
        format!(
            "Usage: {usage}\n{}\n\n  {flags}  {full}\n{status}{warning}\n",
            body.trim_end()
        )
    };
    Some(if io.out(&text) { 0 } else { 141 })
}

#[cfg(test)]
mod tests {
    #[test]
    fn manual_covers_each_applet_once() {
        assert!(super::ENGLISH.is_ascii());
        for (manual, marker) in [
            (super::MANUAL, "\n示例\n"),
            (super::ENGLISH, "\nExamples\n"),
        ] {
            let mut names = Vec::new();
            for entry in manual.trim_end().split("\n\n") {
                let (heading, body) = entry.split_once('\n').unwrap();
                let (description, examples) = body.split_once(marker).expect(heading);
                assert!(
                    !description.trim().is_empty() && !examples.trim().is_empty(),
                    "{heading}"
                );
                names.extend(heading.split_whitespace().next().unwrap().split(','));
            }
            names.sort_unstable();
            assert_eq!(names.join(" "), super::super::names());
        }
    }
}

fn notes(name: &str, zh: bool) -> (&'static str, &'static str) {
    let local = |cn, en| if zh { cn } else { en };
    let status = match name {
        "cmp" | "diff" => local(
            "退出码  0 相同，1 不同，2 出错。",
            "Exit status  0 equal, 1 different, 2 error.",
        ),
        "grep" | "egrep" | "fgrep" => local(
            "退出码  0 匹配，1 无匹配，2 出错。",
            "Exit status  0 match, 1 no match, 2 error.",
        ),
        "expr" => local(
            "退出码  非零非空结果为 0，零或空为 1，错误大于 1。",
            "Exit status  0 true, 1 zero or empty, above 1 on error.",
        ),
        "timeout" => local(
            "退出码  默认超时为 124，否则返回命令状态。",
            "Exit status  124 on timeout by default, otherwise the command status.",
        ),
        "env" | "nohup" => local(
            "退出码  成功启动后返回命令状态。",
            "Exit status  Returns the child status after a successful launch.",
        ),
        "gzip" | "gunzip" => local(
            "退出码  0 成功，1 出错，2 警告。",
            "Exit status  0 success, 1 error, 2 warning.",
        ),
        "sort" => local(
            "退出码  0 成功，检查发现乱序为 1，出错为 2。",
            "Exit status  0 success, 1 out of order when checking, 2 error.",
        ),
        "printenv" => local(
            "退出码  指定名称都存在为 0，有缺失为 1。",
            "Exit status  0 if all requested names exist, 1 if any are missing.",
        ),
        "awk" | "gawk" | "sed" => local(
            "退出码  通常成功为 0，程序可自行指定退出码。",
            "Exit status  Normally 0 on success. The program may set its own status.",
        ),
        _ => local(
            "退出码  成功为 0，失败为非零。",
            "Exit status  0 on success, nonzero on failure.",
        ),
    };
    let warning = match name {
        "gzip" | "gunzip" => local(
            "\n文件模式默认替换输入文件。保留原件请用 -k。",
            "\nFile mode replaces the input by default. Use -k to keep it.",
        ),
        "rm" | "rmdir" => local(
            "\n删除不经过回收站，请先核对目标。",
            "\nDeletion bypasses the recycle bin. Check targets first.",
        ),
        "tee" => local(
            "\n默认截断输出文件，追加请用 -a。",
            "\nOutput files are truncated by default. Use -a to append.",
        ),
        "sed" => local(
            "\n-i 改写源文件，先去掉 -i 查看输出。",
            "\n-i modifies input files. Preview without -i first.",
        ),
        "dos2unix" | "unix2dos" => local(
            "\n用 --stdout 预览。-n 只创建新文件，拒绝覆盖。",
            "\nPreview with --stdout. Use -n for a new file. Existing outputs are rejected.",
        ),
        "mv" | "cp" | "install" | "split" => local(
            "\n已有目标可能被替换。请先检查输出路径。",
            "\nExisting destinations may be replaced. Check output paths first.",
        ),
        "xargs" | "find" => local(
            "\n执行外部命令前请先检查参数和匹配范围。",
            "\nReview arguments and matches before running external commands.",
        ),
        _ => "",
    };
    (status, warning)
}
