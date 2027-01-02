//! Strict, local unified diffs. Parse and plan every file before publishing any.
use super::{gzip::safe_base, metadata::is_reparse};
use crate::{
    extra::{help, input},
    messages::tr,
};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LIMIT: usize = 32 << 20;

#[derive(Default)]
struct Options {
    dry: bool,
    reverse: bool,
    backup: bool,
    strip: usize,
    reject: Option<String>,
}
struct Hunk<'a> {
    at: usize,
    before: Vec<&'a str>,
    after: Vec<&'a str>,
}
struct Change<'a> {
    name: String,
    create: bool,
    delete: bool,
    hunks: Vec<Hunk<'a>>,
}

fn name(header: &str, prefix: &str, strip: usize) -> Result<Option<String>> {
    let s = header
        .strip_prefix(prefix)
        .ok_or("expected unified diff (use GNU patch for other formats)")?
        .split('\t')
        .next()
        .unwrap()
        .trim_end_matches(['\n', '\r']);
    if s == "/dev/null" {
        return Ok(None);
    }
    let parts: Vec<_> = s.split(['/', '\\']).collect();
    if parts.len() <= strip || parts.len() > 64 || parts.iter().any(|p| *p != "." && !safe_base(p))
    {
        return Err(format!("unsafe patch path: {s:?}").into());
    }
    let path = parts[strip..]
        .iter()
        .copied()
        .filter(|p| *p != ".")
        .collect::<Vec<_>>()
        .join("/");
    if path.is_empty() {
        return Err("empty patch path".into());
    }
    Ok(Some(path))
}
fn range(s: &str, sign: char) -> Result<(usize, usize)> {
    let v = s.strip_prefix(sign).ok_or("invalid range")?;
    let (a, n) = v.split_once(',').unwrap_or((v, "1"));
    let n = n.parse::<usize>()?;
    let at = a
        .parse::<usize>()?
        .checked_sub(usize::from(n != 0))
        .ok_or("invalid line number")?;
    if at > LIMIT || n > LIMIT {
        return Err("range too large".into());
    }
    Ok((at, n))
}
fn parse<'a>(text: &'a str, o: &Options) -> Result<Vec<Change<'a>>> {
    if text.contains('\0') || !text.ends_with('\n') || text.lines().take(500001).count() > 500000 {
        return Err("expected complete text patch (max 500000 lines)".into());
    }
    let mut lines = text.split_inclusive('\n').peekable();
    let mut changes = vec![];
    let mut paths = HashSet::new();
    while let Some(header) = lines.next() {
        let mut a = name(header, "--- ", o.strip)?;
        let mut b = name(lines.next().ok_or("missing +++")?, "+++ ", o.strip)?;
        // Reversing swaps content, never silently retargets another existing file.
        let path = a.as_ref().or(b.as_ref()).ok_or("two null paths")?.clone();
        if o.reverse {
            std::mem::swap(&mut a, &mut b)
        }
        if !paths.insert(path.to_uppercase()) || changes.len() >= 1024 {
            return Err("duplicate path or too many files".into());
        }
        let mut hunks = vec![];
        let (mut end_old, mut end_new) = (0, 0);
        while lines.peek().is_some_and(|l| l.starts_with("@@ ")) {
            let mut header = lines.next().unwrap().split_whitespace().skip(1);
            let (old_at, old) = range(header.next().unwrap_or(""), '-')?;
            let (new_at, new) = range(header.next().unwrap_or(""), '+')?;
            if old_at < end_old || new_at < end_new || old_at - end_old != new_at - end_new {
                return Err("inconsistent hunk offsets".into());
            }
            end_old = old_at + old;
            end_new = new_at + new;
            if header.next() != Some("@@") || old + new == 0 {
                return Err("invalid hunk header".into());
            }
            let (mut before, mut after) = (vec![], vec![]);
            let mut changed = false;
            while before.len() < old || after.len() < new {
                let line = lines.next().ok_or("truncated hunk")?;
                let sign = line.as_bytes()[0];
                if !matches!(sign, b' ' | b'+' | b'-') {
                    return Err("invalid hunk".into());
                }
                let mut value = &line[1..];
                if lines
                    .peek()
                    .is_some_and(|l| l.trim_end() == "\\ No newline at end of file")
                {
                    lines.next();
                    value = value.strip_suffix('\n').unwrap();
                }
                if sign != b'+' {
                    before.push(value)
                }
                if sign != b'-' {
                    after.push(value)
                }
                changed |= sign != b' ';
            }
            if before
                .iter()
                .rev()
                .skip(1)
                .chain(after.iter().rev().skip(1))
                .any(|l| !l.ends_with('\n'))
            {
                return Err("misplaced missing-newline marker".into());
            }
            if !changed || before.len() != old || after.len() != new {
                return Err("wrong hunk size".into());
            }
            if o.reverse {
                std::mem::swap(&mut before, &mut after)
            }
            hunks.push(Hunk {
                at: if o.reverse { new_at } else { old_at },
                before,
                after,
            });
        }
        if hunks.is_empty() {
            return Err("missing unified hunk".into());
        }
        changes.push(Change {
            name: path,
            create: a.is_none(),
            delete: b.is_none(),
            hunks,
        });
    }
    if changes.is_empty() {
        return Err("empty patch".into());
    }
    Ok(changes)
}
fn read(r: impl Read) -> Result<String> {
    let mut s = String::new();
    r.take(LIMIT as u64 + 1).read_to_string(&mut s)?;
    if s.len() > LIMIT || s.contains('\0') {
        return Err("expected UTF-8 text up to 32 MiB".into());
    }
    Ok(s)
}
// Parents must already exist. Refuse dangling links and NTFS junctions too.
fn inspect(path: &Path) -> Result<Option<fs::Metadata>> {
    for parent in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let m = fs::symlink_metadata(parent)?;
        if !m.is_dir() || is_reparse(&m) {
            return Err("unsafe patch parent".into());
        }
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !is_reparse(&m) => Ok(Some(m)),
        Ok(_) => Err("expected ordinary file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn original(path: &Path) -> Result<Option<String>> {
    if let Some(m) = inspect(path)? {
        if m.permissions().readonly() {
            return Err("read-only target".into());
        }
        Ok(Some(read(fs::File::open(path)?)?))
    } else {
        Ok(None)
    }
}
fn publish(name: &str, data: &str, replace: bool) -> Result<()> {
    let p = Path::new(name);
    let meta = inspect(p)?;
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(data.as_bytes())?;
    if replace {
        tmp.as_file()
            .set_permissions(meta.ok_or("target disappeared")?.permissions())?;
        tmp.persist(p)?;
    } else {
        tmp.persist_noclobber(p)?;
    }
    Ok(())
}
fn apply(c: &Change, src: &str, out: &mut dyn Write) -> Result<String> {
    if src.lines().take(1000001).count() > 1000000 {
        return Err("too many source lines".into());
    }
    let lines: Vec<_> = src.split_inclusive('\n').collect();
    let mut result = String::new();
    let mut cursor = 0;
    let mut offset = 0isize;
    for h in &c.hunks {
        let expected = h.at.saturating_add_signed(offset);
        let matches = |i: usize| lines.get(i..i + h.before.len()) == Some(&h.before[..]);
        let pos = if h.before.is_empty() {
            if expected < cursor
                || expected > lines.len()
                || lines[expected..].starts_with(&h.after)
            {
                return Err("invalid or repeated insertion".into());
            }
            expected
        } else if expected >= cursor && matches(expected) {
            expected
        } else {
            let mut found = (cursor.max(expected.saturating_sub(1000))
                ..=lines.len().min(expected + 1000))
                .filter(|&i| matches(i));
            let i = found.next().ok_or("context mismatch")?;
            if found.next().is_some() {
                return Err("ambiguous offset".into());
            }
            offset = i as isize - h.at as isize;
            writeln!(out, "{}: offset {offset}", c.name)?;
            i
        };
        if pos + h.before.len() < lines.len() && h.after.last().is_some_and(|l| !l.ends_with('\n'))
        {
            return Err("missing-newline marker before end of file".into());
        }
        for line in lines[cursor..pos].iter().chain(&h.after) {
            result.push_str(line)
        }
        cursor = pos + h.before.len();
    }
    for line in &lines[cursor..] {
        result.push_str(line)
    }
    if c.delete && !result.is_empty() {
        return Err("deletion leaves content".into());
    }
    Ok(result)
}
pub fn run(cmd: &str, args: Vec<String>, out: &mut dyn Write) -> Result<i32> {
    if help(&args,out,cmd,"[--dry-run] [-p N] [-R] [-b] [-r FILE] [-i PATCH]",
 tr("应用 UTF-8 统一差异。默认从标准输入读取，-i 读文件，-p 去掉路径前缀层数。\n  --dry-run 仅预演，-R 反向，-b 保留 .orig，-r 在冲突时保存整份未应用补丁。\n  多文件先整体检查，再逐文件提交。其他格式请使用 GNU patch。",
 "Apply UTF-8 unified diffs from stdin or -i FILE. -p strips path components.\n  --dry-run checks only, -R reverses, -b saves .orig, -r saves the full rejected patch.\n  Preflight all files, commit per file. Use GNU patch for other formats."),"--dry-run -p1 -i change.diff")?{return Ok(0)}
    let mut o = Options::default();
    let mut source = "-".to_string();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dry-run" => o.dry = true,
            "-R" | "--reverse" => o.reverse = true,
            "-b" | "--backup" => o.backup = true,
            "-i" => source = it.next().ok_or("missing patch")?,
            "-r" => o.reject = name(&it.next().ok_or("missing reject path")?, "", 0)?,
            "-p" => o.strip = it.next().ok_or("missing count")?.parse()?,
            s if s.starts_with("-p") => o.strip = s[2..].parse()?,
            _ => return Err(format!("unsupported: {arg}, use GNU patch for other formats").into()),
        }
    }
    let text = read(input(&source)?)?;
    let changes = parse(&text, &o)?;
    if o.backup {
        let names: HashSet<_> = changes.iter().map(|c| c.name.to_uppercase()).collect();
        if names.iter().any(|n| names.contains(&format!("{n}.ORIG"))) {
            return Err("backup overlaps target".into());
        }
    }
    let mut plans = vec![];
    let mut bytes = 0;
    for c in &changes {
        let old = original(Path::new(&c.name))?;
        if o.backup && old.is_some() && inspect(Path::new(&format!("{}.orig", c.name)))?.is_some() {
            return Err("backup exists".into());
        }
        let new = if old.is_none() != c.create {
            Err("unexpected target existence".into())
        } else {
            apply(c, old.as_deref().unwrap_or(""), out)
        };
        let new = match new {
            Ok(n) => n,
            Err(e) => {
                if !o.dry {
                    if let Some(r) = &o.reject {
                        if changes
                            .iter()
                            .any(|v| v.name.to_uppercase() == r.to_uppercase())
                        {
                            return Err("reject overlaps target".into());
                        }
                        publish(r, &text, false)?;
                    }
                }
                return Err(format!("{}: {e}, no files applied", c.name).into());
            }
        };
        bytes += old.as_ref().map_or(0, String::len) + new.len();
        if bytes > 128 << 20 {
            return Err("plan exceeds 128 MiB".into());
        }
        writeln!(out, "check {}", c.name)?;
        plans.push((c, old, new));
    }
    out.flush()?;
    if !o.dry {
        for (c, old, new) in plans {
            let path = Path::new(&c.name);
            if original(path)? != old {
                return Err(format!("{} changed after preflight", c.name).into());
            }
            if let Some(data) = old.as_ref().filter(|_| o.backup) {
                publish(&format!("{}.orig", c.name), data, false)?
            }
            if c.delete {
                fs::remove_file(path)?
            } else {
                publish(&c.name, &new, old.is_some())?
            }
            writeln!(out, "applied {}", c.name)?;
            out.flush()?;
        }
    }
    Ok(0)
}
