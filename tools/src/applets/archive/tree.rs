//! Archive names never go to a library extraction routine. Decode into flat
//! scratch files first, then publish with no-clobber links and a rollback log.
use super::*;
use std::collections::HashMap;
use std::io::IsTerminal;
use tempfile::TempDir;

pub const COUNT: usize = 10000;
pub const TOTAL: u64 = 512 << 20;
#[derive(Default)]
pub struct Names {
    paths: HashMap<String, (String, bool, bool)>,
    count: usize,
    bytes: u64,
}
impl Names {
    pub fn add(&mut self, name: &str, dir: bool, size: u64) -> Result<String> {
        check()?;
        self.count += 1;
        if self.count > COUNT || size > TOTAL - self.bytes || dir && size != 0 || name.len() > 2048
        {
            return Err("archive entry or size limit".into());
        }
        self.bytes += size;
        if name.starts_with(['/', '\\']) {
            return Err("absolute member path".into());
        }
        let mut path = String::new();
        let mut parts = name
            .split(['/', '\\'])
            .filter(|s| !s.is_empty() && *s != ".")
            .peekable();
        let mut depth = 0;
        while let Some(part) = parts.next() {
            depth += 1;
            if depth > 48 || !gzip::safe_base(part) || part.encode_utf16().count() > 255 {
                return Err("unsafe member path or depth".into());
            }
            if !path.is_empty() {
                path.push('/')
            }
            path.push_str(part);
            let last = parts.peek().is_none();
            let is_dir = !last || dir;
            if self.paths.len() > COUNT * 2 {
                return Err("too many path components".into());
            }
            let state = self
                .paths
                .entry(path.to_uppercase())
                .or_insert_with(|| (path.clone(), is_dir, false));
            if state.0 != path || state.1 != is_dir || last && state.2 {
                return Err("duplicate or conflicting member".into());
            }
            state.2 |= last;
        }
        if path.is_empty() && !dir {
            return Err("empty member".into());
        }
        Ok(path)
    }
}

pub fn inspect(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) if metadata::is_reparse(&m) => Err("link or reparse point on disk".into()),
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn parents(path: &Path) -> Result<PathBuf> {
    let mut existing = PathBuf::new();
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if p.as_os_str().is_empty() {
            continue;
        }
        if let Some(m) = inspect(p)? {
            if !m.is_dir() {
                return Err("expected directory".into());
            }
            existing = p.to_owned()
        }
    }
    Ok(existing)
}
struct Item {
    dst: PathBuf,
    stage: Option<PathBuf>,
    replace: bool,
}
pub struct Tree {
    root: PathBuf,
    scratch: Option<TempDir>,
    items: Vec<Item>,
    staged: HashMap<String, PathBuf>,
    names: Names,
    policy: Policy,
    source: Option<PathBuf>,
}
impl Tree {
    pub fn new(o: &Options) -> Result<Self> {
        let root = std::path::absolute(&o.dir)?;
        let scratch = if o.op == 'x' {
            Some(
                tempfile::Builder::new()
                    .prefix(".fsh-archive-")
                    .tempdir_in(parents(&root)?)?,
            )
        } else {
            None
        };
        Ok(Self {
            root,
            scratch,
            items: vec![],
            staged: HashMap::new(),
            names: Names::default(),
            policy: o.policy,
            source: if o.file == "-" {
                None
            } else {
                Some(fs::canonicalize(&o.file)?)
            },
        })
    }
    pub fn accept(
        &mut self,
        name: &str,
        dir: bool,
        size: u64,
        time: Option<SystemTime>,
        reader: &mut dyn Read,
        list: Option<&mut dyn Write>,
    ) -> Result {
        let path = self.names.add(name, dir, size)?;
        if let Some(out) = list {
            writeln!(out, "{path}{}", if dir { "/" } else { "" })?;
            return Ok(());
        }
        let mut stage = None;
        if !dir {
            let mut file = None;
            if let Some(tmp) = &self.scratch {
                let p = tmp.path().join(self.items.len().to_string());
                file = Some(File::create_new(&p)?);
                self.staged.insert(path.clone(), p.clone());
                stage = Some(p);
            }
            let mut sink = io::sink();
            let out: &mut dyn Write = match &mut file {
                Some(f) => f,
                None => &mut sink,
            };
            if transfer(reader, out, size)? != size {
                return Err("short member".into());
            }
            if let (Some(f), Some(t)) = (file, time) {
                f.set_modified(t)?
            }
        }
        if self.scratch.is_some() && !path.is_empty() {
            self.items.push(Item {
                dst: self.root.join(path),
                stage,
                replace: false,
            })
        }
        Ok(())
    }

    // Never resolve a link against the destination filesystem. Only a
    // previously decoded regular file can supply bytes, never another link.
    pub fn link(&mut self, name: &str, target: &str) -> Result {
        let name = self.names.add(name, false, 0)?;
        let target = Names::default().add(target, false, 0)?;
        let src = self
            .staged
            .get(&target)
            .ok_or("hard link must target an earlier regular member")?;
        self.items.push(Item {
            dst: self.root.join(name),
            stage: Some(src.clone()),
            replace: false,
        });
        Ok(())
    }

    pub fn finish(mut self) -> Result {
        let Some(tmp) = self.scratch.take() else {
            return Ok(());
        };
        // Resolve all conflicts, including interactive decisions, before publishing.
        let mut ready = vec![];
        for mut item in self.items {
            let p = &item.dst;
            parents(p.parent().unwrap())?;
            if let Some(m) = inspect(p)? {
                if item.stage.is_none() && m.is_dir() {
                    continue;
                }
                if item.stage.is_none() || !m.is_file() || Some(fs::canonicalize(p)?) == self.source
                {
                    return Err("destination conflict".into());
                }
                match self.policy {
                    Policy::Skip => continue,
                    Policy::Replace => {}
                    Policy::Fail => return Err("destination exists".into()),
                    Policy::Ask => {
                        if !io::stdin().is_terminal() {
                            return Err("destination exists: use -o or -n".into());
                        }
                        eprint!("{} {} [y/N] ", tr("覆盖", "Replace"), p.display());
                        let mut line = String::new();
                        io::stdin().read_line(&mut line)?;
                        if !line.trim().eq_ignore_ascii_case("y") {
                            continue;
                        }
                    }
                }
                item.replace = true;
            }
            ready.push(item)
        }
        let mut made = vec![];
        let mut files = vec![];
        let mut backups = vec![];
        let result = (|| -> Result {
            for (i, item) in ready.iter().enumerate() {
                check()?;
                let dst = &item.dst;
                let parent = if item.stage.is_some() {
                    dst.parent().unwrap()
                } else {
                    dst
                };
                let existing = parents(parent)?;
                for p in parent
                    .ancestors()
                    .take_while(|p| *p != existing)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    fs::create_dir(p)?;
                    made.push(p);
                }
                if let Some(stage) = &item.stage {
                    if item.replace {
                        if !inspect(dst)?.is_some_and(|m| m.is_file()) {
                            return Err("destination changed".into());
                        }
                        let backup = tmp.path().join(format!("old-{i}"));
                        fs::rename(dst, &backup)?;
                        backups.push((backup, dst));
                    }
                    fs::hard_link(stage, dst)?;
                    files.push(dst);
                }
            }
            check()?;
            Ok(())
        })();
        if result.is_err() {
            let mut failed = false;
            for p in files.into_iter().rev() {
                failed |= fs::remove_file(p).is_err()
            }
            for (b, p) in backups.into_iter().rev() {
                failed |= fs::rename(b, p).is_err()
            }
            for d in made.into_iter().rev() {
                failed |= fs::remove_dir(d).is_err()
            }
            if failed {
                return Err(format!(
                    "rollback incomplete; recovery directory {}",
                    tmp.keep().display()
                )
                .into());
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregate_limits() {
        let mut names = Names::default();
        names.add("first", false, TOTAL).unwrap();
        assert!(names.add("more", false, 1).is_err());
        let mut entries = Names::default();
        for i in 0..COUNT {
            entries.add(&i.to_string(), false, 0).unwrap();
        }
        assert!(entries.add("extra", false, 0).is_err());
    }
}
