//! Explicit -S/-T mode. Hold one input block, then merge adjacent stable runs
//! in pairs. At most one open file per level plus the two active inputs.
use super::*;
use std::io::{self, Result};
use std::path::PathBuf;

pub(super) struct Settings {
    pub sep: u8,
    pub merge: bool,
    pub unique: bool,
    pub check: bool,
    pub check_quiet: bool,
    pub target: usize,
    pub dir: PathBuf,
}

type Compare<'a> = dyn Fn(&[u8], &[u8]) -> Ordering + 'a;

pub(super) fn size(s: &str) -> Option<usize> {
    let split = s
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(s.len());
    let (n, unit) = s.split_at(split);
    let factor: usize = match unit {
        "b" => 1,
        "" | "K" | "k" => 1024,
        "M" => 1024 * 1024,
        "G" => 1024 * 1024 * 1024,
        _ => return None,
    };
    n.parse::<usize>()
        .ok()?
        .checked_mul(factor)
        .filter(|&v| v > 0)
}

fn scratch(dir: &Path) -> Result<File> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut open = OpenOptions::new();
    open.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
        open.share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    for _ in 0..128 {
        let name = dir.join(format!(
            ".fsh-sort-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        match open.open(&name) {
            Ok(f) => {
                #[cfg(unix)]
                std::fs::remove_file(name)?;
                return Ok(f);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn next(reader: &mut impl BufRead, sep: u8, line: &mut Vec<u8>) -> Result<bool> {
    line.clear();
    let present = reader.read_until(sep, line)? > 0;
    if line.last() == Some(&sep) {
        line.pop();
    }
    Ok(present)
}

fn combine(left: File, right: File, opts: &Settings, cmp: &Compare) -> Result<File> {
    let mut a = BufReader::new(left);
    let mut b = BufReader::new(right);
    let mut l = Vec::new();
    let mut r = Vec::new();
    let sep = opts.sep;
    let mut has_l = next(&mut a, sep, &mut l)?;
    let mut has_r = next(&mut b, sep, &mut r)?;
    let mut file = scratch(&opts.dir)?;
    let mut out = BufWriter::new(&mut file);
    while has_l && has_r {
        let order = cmp(&l, &r);
        if order == Ordering::Greater {
            out.write_all(&r)?;
            has_r = next(&mut b, sep, &mut r)?;
        } else {
            out.write_all(&l)?;
            has_l = next(&mut a, sep, &mut l)?;
            if opts.unique && order == Ordering::Equal {
                has_r = next(&mut b, sep, &mut r)?;
            }
        }
        out.write_all(&[sep])?;
    }
    if has_l || has_r {
        out.write_all(if has_l { &l } else { &r })?;
        out.write_all(&[sep])?;
        io::copy(if has_l { &mut a } else { &mut b }, &mut out)?;
    }
    out.flush()?;
    drop(out);
    file.rewind()?;
    Ok(file)
}

fn block(rows: &mut Vec<Vec<u8>>, opts: &Settings, cmp: &Compare) {
    if !opts.merge {
        rows.sort_by(|a, b| cmp(a, b));
    }
    if opts.unique {
        rows.dedup_by(|a, b| cmp(a, b) == Ordering::Equal);
    }
}

fn emit(out: &mut dyn Write, rows: &[Vec<u8>], sep: u8) -> Result<()> {
    for row in rows {
        out.write_all(row)?;
        out.write_all(&[sep])?;
    }
    out.flush()
}

fn push(
    rows: &mut Vec<Vec<u8>>,
    levels: &mut Vec<Option<File>>,
    opts: &Settings,
    cmp: &Compare,
) -> Result<()> {
    block(rows, opts, cmp);
    let mut run = scratch(&opts.dir)?;
    emit(&mut BufWriter::new(&mut run), rows, opts.sep)?;
    run.rewind()?;
    rows.clear();
    for level in levels.iter_mut() {
        match level.take() {
            Some(earlier) => run = combine(earlier, run, opts, cmp)?,
            None => {
                *level = Some(run);
                return Ok(());
            }
        }
    }
    levels.push(Some(run));
    Ok(())
}

pub(super) fn run(
    opts: &Settings,
    files: &[String],
    output: Option<String>,
    io: &Io,
    cwd: &Path,
    cmp: &Compare,
) -> i32 {
    let mut rows = vec![];
    let mut levels = vec![];
    let mut bytes = 0usize;
    let mut previous: Option<Vec<u8>> = None;
    let mut index = 0usize;
    let staging = |e| {
        crate::applets::err_io(io, "sort", &opts.dir.to_string_lossy(), &e);
        2
    };
    for file in files {
        let Ok(handle) = open_reader(file, io, cwd, "sort") else {
            return 2;
        };
        let mut reader = BufReader::new(handle);
        loop {
            let mut row = Vec::new();
            match next(&mut reader, opts.sep, &mut row) {
                Err(e) => {
                    crate::applets::err_io(io, "sort", file, &e);
                    return 2;
                }
                Ok(false) => break,
                Ok(true) => {}
            }
            if opts.check {
                index += 1;
                if let Some(ref prev) = previous {
                    let order = cmp(prev, &row);
                    if order == Ordering::Greater || opts.unique && order == Ordering::Equal {
                        if !opts.check_quiet {
                            io.errf(format_args!("sort: disorder at line {index}\n"));
                        }
                        return 1;
                    }
                }
                previous = Some(row);
                continue;
            }
            bytes = bytes.saturating_add(row.capacity() + std::mem::size_of_val(&row));
            rows.push(row);
            if bytes >= opts.target {
                if let Err(e) = push(&mut rows, &mut levels, opts, cmp) {
                    return staging(e);
                }
                bytes = 0;
            }
        }
        // In merge mode each input is already sorted independently.
        if opts.merge && !rows.is_empty() {
            if let Err(e) = push(&mut rows, &mut levels, opts, cmp) {
                return staging(e);
            }
            bytes = 0;
        }
    }
    if opts.check {
        return 0;
    }
    if levels.is_empty() {
        block(&mut rows, opts, cmp);
        return write_sort_out(output, io, cwd, &mut |out| emit(out, &rows, opts.sep));
    }
    if !rows.is_empty() {
        if let Err(e) = push(&mut rows, &mut levels, opts, cmp) {
            return staging(e);
        }
    }
    let mut files = levels.into_iter().flatten();
    let mut result = files.next().unwrap();
    for earlier in files {
        result = match combine(earlier, result, opts, cmp) {
            Ok(file) => file,
            Err(e) => return staging(e),
        };
    }
    write_sort_out(output, io, cwd, &mut |out| {
        io::copy(&mut result, out)?;
        out.flush()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_writes_and_full_temporary_volume() {
        struct Quota(usize);
        impl Write for Quota {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.0 == 0 {
                    return Err(ErrorKind::StorageFull.into());
                }
                self.0 -= 1;
                Ok(buf.len().min(1))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let rows = [b"abc".to_vec(), b"def".to_vec()];
        assert_eq!(
            emit(&mut Quota(7), &rows, 0).unwrap_err().kind(),
            ErrorKind::StorageFull
        );
        emit(&mut Quota(8), &rows, 0).unwrap();
    }
}
