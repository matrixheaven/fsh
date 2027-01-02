//! Management runs only via --completions. Interactive lookup is local and read-only.
use super::{
    labels::localized,
    author,
    catalog::{self, array, field, fields, strings},
    cli::{json, string},
    project::{digest, local},
    rules::Rule,
};
use crate::runtime::json::{parse_rule, J};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
mod network;
mod recommend;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v25;
#[cfg(test)]
fn trust_root() -> Vec<u8> {
    tests::key().pk.to_vec()
}
#[cfg(not(test))]
fn trust_root() -> Vec<u8> {
    include_bytes!("packages/catalog.pub").to_vec()
}
mod store;
use store::*;
type Result<T> = std::result::Result<T, String>;
const LIMIT: usize = 512 * 1024;
const MAX: usize = 2 * 1024 * 1024;
const REPO: &str = "matrixheaven/fsh";
const SNAPSHOT_URL: &str =
    "https://raw.githubusercontent.com/matrixheaven/fsh/main/catalog/distribution/current";
const REFRESH: &str = "run fsh --completions catalog refresh";
const ENGINE: &str = "2.4.0";
fn io(e: std::io::Error) -> String {
    e.to_string()
}
fn get<'a>(v: &'a J, k: &str) -> Result<&'a J> {
    field(v, k).ok_or_else(|| format!("missing {k}"))
}
fn text(v: &J, k: &str) -> Result<String> {
    string(get(v, k)?)
}
fn num(v: &J, k: &str) -> Result<u64> {
    match get(v, k)? {
        J::Num(n, None) if *n >= 0. && n.fract() == 0. && *n <= 9007199254740991. => Ok(*n as u64),
        _ => Err(format!("invalid integer {k}")),
    }
}
fn hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn id(k: &str) -> Result<()> {
    catalog::command(k)?;
    if !k
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
        || k.contains("..")
        || matches!(k.rsplit_once('.'), Some((_, "exe" | "com" | "bat" | "cmd")))
    {
        return Err("expected lowercase package ID".into());
    }
    Ok(())
}
fn version(s: &str) -> Result<[u32; 3]> {
    let mut out = [0; 3];
    let mut it = s.split('.');
    for n in &mut out {
        let part = it.next().ok_or("expected x.y.z")?;
        *n = part.parse().map_err(|_| "invalid version")?;
        if part != n.to_string() {
            return Err("noncanonical version".into());
        }
    }
    if it.next().is_some() {
        return Err("expected stable x.y.z".into());
    }
    Ok(out)
}
fn bounded(s: &str) -> Result<J> {
    // Count JSON containers independently of the parser's object-key stack.
    let (mut quote, mut escape, mut depth) = (false, false, 0i32);
    for b in s.bytes() {
        if escape {
            escape = false;
            continue;
        }
        match b {
            b'\\' if quote => escape = true,
            b'"' => quote = !quote,
            b'[' | b'{' if !quote => {
                depth += 1;
                if depth > 16 {
                    return Err("nesting exceeds 16".into());
                }
            }
            b']' | b'}' if !quote => depth -= 1,
            _ => {}
        }
    }
    parse_rule(s)
}
#[derive(Clone, Debug, PartialEq)]
struct Meta {
    name: String,
    ver: String,
    min: String,
    platform: String,
    license: String,
    author: String,
    tool: String,
    description: String,
    example: String,
    limits: String,
    group: String,
    format: u64,
}
impl Meta {
    fn parse(v: &J) -> Result<Self> {
        fields(v,"id command version min_fsh platform license author tool description example limits group format")?;
        let name = text(v, "id")?;
        id(&name)?;
        let group = text(v, "group")?;
        id(&group)?;
        let ver = text(v, "version")?;
        version(&ver)?;
        let min = text(v, "min_fsh")?;
        version(&min)?;
        if text(v, "command")? != name {
            return Err("command must match package ID".into());
        }
        Ok(Self {
            name,
            ver,
            min,
            group,
            format: num(v, "format")?,
            platform: text(v, "platform")?,
            license: text(v, "license")?,
            author: text(v, "author")?,
            tool: text(v, "tool")?,
            description: text(v, "description")?,
            example: text(v, "example")?,
            limits: text(v, "limits")?,
        })
    }
    fn compatible(&self) -> bool {
        self.format == 1
            && version(&self.min).unwrap() <= version(ENGINE).unwrap()
            && (self.platform == "all" || self.platform == std::env::consts::OS)
    }
}
fn package(body: &str, tests: bool) -> Result<(Meta, Rule)> {
    let v = bounded(body)?;
    fields(&v, "manifest rule")?;
    let m = Meta::parse(get(&v, "manifest")?)?;
    if !m.compatible() {
        return Err(format!(
            "incompatible {} (format {}, fsh >= {}, {})",
            m.name, m.format, m.min, m.platform
        ));
    }
    let data = get(&v, "rule")?;
    fields(
        data,
        "schema command options files positions subcommands exclusive tests",
    )?;
    let mut r = catalog::parse(data, &m.name)?.ok_or("wrong rule command")?;
    if tests && author::cases(data, &r, true)? == 0 {
        return Err("missing package tests".into());
    }
    r.version = m.ver.clone();
    r.source = "installed".into();
    Ok((m, r))
}
#[derive(Clone)]
struct Item {
    m: Meta,
    hash: String,
    size: usize,
    tag: String,
    commit: String,
}
#[derive(Default)]
struct Catalog {
    seq: u64,
    expires: u64,
    issued: u64,
    items: Vec<Item>,
    revoked: BTreeSet<String>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Catalog {
    fn parse(body: &str, sig: &str) -> Result<Self> {
        if !hex(sig, 128) {
            return Err("invalid catalog signature".into());
        }
        let bytes: Vec<u8> = (0..128)
            .step_by(2)
            .map(|i| u8::from_str_radix(&sig[i..i + 2], 16).unwrap())
            .collect();
        use ed25519_compact::{PublicKey, Signature};
        let key = PublicKey::from_slice(&trust_root()).map_err(|_| "invalid public key")?;
        key.verify(
            body.as_bytes(),
            &Signature::from_slice(&bytes).map_err(|_| "invalid signature")?,
        )
        .map_err(|_| "catalog signature failed")?;
        let v = bounded(body)?;
        fields(&v, "schema sequence issued expires packages revoked")?;
        let mut c = Self {
            seq: num(&v, "sequence")?,
            issued: num(&v, "issued")?,
            expires: num(&v, "expires")?,
            ..Self::default()
        };
        if num(&v, "schema")? != 1 || c.seq == 0 || c.issued >= c.expires {
            return Err("invalid catalog".into());
        }
        for h in strings(&v, "revoked")? {
            if !hex(&h, 64) {
                return Err("invalid revocation".into());
            }
            c.revoked.insert(h);
        }
        let mut seen = BTreeSet::new();
        for row in array(&v, "packages")? {
            fields(row, "manifest sha256 bytes tag commit")?;
            let m = Meta::parse(get(row, "manifest")?)?;
            let hash = text(row, "sha256")?;
            let size = num(row, "bytes")?;
            let tag = text(row, "tag")?;
            id(&tag)?;
            let commit = text(row, "commit")?;
            if !hex(&hash, 64)
                || !hex(&commit, 40)
                || size == 0
                || size > LIMIT as u64
                || !seen.insert((m.name.clone(), m.ver.clone()))
            {
                return Err("invalid or duplicate catalog entry".into());
            }
            c.items.push(Item {
                m,
                hash,
                size: size as usize,
                tag,
                commit,
            });
        }
        Ok(c)
    }
    fn current(&self) -> Result<()> {
        if self.seq == 0 {
            return Err(REFRESH.into());
        }
        if self.issued > now() || self.expires <= now() {
            return Err(format!("catalog expired or not yet valid, {REFRESH}"));
        }
        Ok(())
    }
    fn select(&self, k: &str, ver: Option<&str>) -> Result<&Item> {
        self.items
            .iter()
            .filter(|i| {
                i.m.name == k
                    && i.m.compatible()
                    && !self.revoked.contains(&i.hash)
                    && ver.is_none_or(|s| i.m.ver == s)
            })
            .max_by_key(|i| version(&i.m.ver).unwrap())
            .ok_or_else(|| format!("{k}: compatible version unavailable"))
    }
}

pub(super) use store::Lookup;
fn refresh(dir: &Path, idx: &Index, args: &[String]) -> Result<String> {
    if trust_root().len() != 32 {
        return Err("official catalog key not configured in this build".into());
    }
    let (body, sig) = match args {
        [flag, file, sig] if flag == "--file" => {
            (read(&path(file)?, MAX)?, read(&path(sig)?, 130)?)
        }
        [] => {
            let prior = idx.catalog(dir).ok();
            let since = prior
                .filter(|c| c.current().is_ok())
                .map_or(0, |c| c.issued);
            let Some(snapshot) = network::fetch(SNAPSHOT_URL.into(), MAX + 129, since)? else {
                return Ok(crate::messages::tr("补全目录没有变化", "catalog unchanged").into());
            };
            // Fetch the signature and exact signed bytes together, as in the local cache.
            let (sig, body) = snapshot.split_once('\n').ok_or("bad snapshot")?;
            if sig.len() != 128 || body.len() > MAX {
                return Err("invalid catalog size".into());
            }
            (body.to_owned(), sig.to_owned())
        }
        _ => return Err("catalog refresh [--file JSON SIG]".into()),
    };
    let sig = sig.trim();
    let c = Catalog::parse(&body, sig)?;
    c.current()?;
    let data = format!("{sig}\n{body}");
    let hash = digest(data.as_bytes());
    if c.seq < idx.seq || c.seq == idx.seq && hash != idx.snapshot {
        return Err("catalog rollback or conflicting sequence".into());
    }
    let mut next = idx.clone();
    next.snapshot = hash.clone();
    next.seq = c.seq;
    next.synced = now();
    next.revoked.extend(c.revoked);
    next.commit(
        dir,
        idx,
        &BTreeMap::from([(format!("catalog-{hash}"), data)]),
    )?;
    if crate::messages::zh() {
        return Ok(format!("目录版本 {}，共 {} 个补全包，到期时间（Unix）{}", c.seq, c.items.len(), c.expires));
    }
    Ok(format!(
        "catalog {}: {} packages, expires {}",
        c.seq,
        c.items.len(),
        c.expires
    ))
}
fn user(root: &Path, k: &str) -> bool {
    local(&root.join(format!(".fsh/completions/{k}.json"))).is_some()
}
fn listing(root: &Path, dir: &Path, idx: &Index, op: &str, term: &str) -> Result<String> {
    let c = idx.catalog(dir)?;
    let mut lines = Vec::new();
    let mut keys = BTreeSet::new();
    for name in catalog::builtin_names() {
        keys.insert(name);
    }
    keys.extend(idx.rows.keys().map(String::as_str));
    keys.extend(c.items.iter().map(|i| i.m.name.as_str()));
    for k in keys {
        let installed = idx.rows.get(k);
        let item = c
            .select(k, None)
            .ok()
            .or_else(|| c.items.iter().find(|i| i.m.name == k));
        let mut state = if catalog::builtin(k).is_some() {
            "builtin"
        } else {
            "available"
        };
        if let Some(i) = item {
            if !i.m.compatible() {
                state = "incompatible"
            }
            if idx.revoked.contains(&i.hash) {
                state = "revoked"
            }
        }
        let mut line = String::from(k);
        if let Some(e) = installed {
            state = if idx.revoked.contains(&e.active.hash) {
                "revoked"
            } else if !e.enabled {
                "disabled"
            } else {
                "installed"
            };
            line.push_str(&format!(
                " {} {}{}",
                e.active.ver,
                e.active.src,
                if e.pin { crate::messages::tr(" 已固定", " pinned") } else { "" }
            ));
            if op == "info" && term == k {
                match idx.check(dir, k, &e.active) {
                    Ok(_) => {
                        let body = read(&dir.join(&e.active.hash), LIMIT)?;
                        let m = package(&body, false)?.0;
                        line.push_str(&format!(
                            " sha256 {} {} B {} {} {} {} | {} | limits: {}",
                            e.active.hash,
                            body.len(),
                            m.license,
                            m.author,
                            m.tool,
                            if e.active.src == "official" { localized(&m.description) } else { &m.description },
                            m.example,
                            if e.active.src == "official" { localized(&m.limits) } else { &m.limits }
                        ));
                        if network::repo(&e.active.src) {
                            line.push_str(&format!(
                                " https://github.com/{}/releases/download/{k}-v{}/{k}.json",
                                e.active.src, e.active.ver
                            ));
                        }
                    }
                    Err(e) => line.push_str(&format!(" {e}")),
                }
            }
        }
        let status = if crate::messages::zh() {
            match state {
                "builtin" => "内置", "available" => "可安装", "installed" => "已安装",
                "disabled" => "已停用", "revoked" => "已撤销", "incompatible" => "不兼容",
                _ => state,
            }
        } else { state };
        line.push_str(&format!(" {status}"));
        if user(root, k) {
            line.push_str(crate::messages::tr(" 已由用户规则覆盖", " shadowed by user"))
        }
        if let Some(i) = item {
            let m = &i.m;
            line.push_str(&format!(
                " @{} {} {} {} B {}",
                m.group, m.ver, m.license, i.size, localized(&m.description)
            ));
            if op == "info" {
                line.push_str(&format!("\n{} / {} / {} / fsh >= {}\n{} | limits: {}\nhttps://github.com/{REPO}/releases/download/{}/{}.json\n{} {}",m.author,m.tool,m.platform,m.min,m.example,localized(&m.limits),i.tag,k,i.commit,i.hash))
            }
        }
        if op == "list"
            || op == "info" && term == k
            || op == "search" && line.to_lowercase().contains(&term.to_lowercase())
        {
            lines.push(line)
        }
    }
    if c.seq == 0 {
        lines.push(REFRESH.into())
    } else if c.current().is_err() {
        lines.push("expired catalog, refresh before installing".into())
    }
    Ok(lines.join("\n"))
}
fn change(dir: &Path, mut idx: Index, op: &str, k: &str) -> Result<String> {
    id(k)?;
    let old = idx.clone();
    let e = idx.rows.get_mut(k).ok_or("not installed")?;
    match op {
        "pin" | "unpin" => e.pin = op == "pin",
        "disable" => e.enabled = false,
        "enable" => {
            old.check(dir, k, &e.active)?;
            e.enabled = true
        }
        "rollback" => {
            let prev = e.prev.as_mut().ok_or("no previous version")?;
            old.check(dir, k, prev)?;
            std::mem::swap(&mut e.active, prev);
        }
        "remove" => {
            idx.rows.remove(k);
        }
        _ => return Err("invalid operation".into()),
    }
    idx.commit(dir, &old, &BTreeMap::new())?;
    if op == "remove" {
        idx.clean(dir, false, old.rows.get(k))?;
    }
    Ok(format!("{op} {k}"))
}
#[derive(Default)]
struct Options {
    names: Vec<String>,
    exclude: BTreeSet<String>,
    sha: Option<String>,
    file: Option<String>,
    offline: Option<PathBuf>,
    dry: bool,
    yes: bool,
    switch: bool,
    new_only: bool,
}
impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut o = Self::default();
        let mut it = args.iter();
        while let Some(s) = it.next() {
            let mut value = || it.next().cloned().ok_or("missing flag value");
            match s.as_str() {
                "--dry-run" => o.dry = true,
                "--yes" => o.yes = true,
                "--switch-source" => o.switch = true,
                "--exclude" => {
                    for k in value()?.split(',') {
                        id(k)?;
                        o.exclude.insert(k.into());
                    }
                }
                "--sha256" if o.sha.is_none() => o.sha = Some(value()?),
                "--file" if o.file.is_none() => o.file = Some(value()?),
                "--offline" if o.offline.is_none() => o.offline = Some(path(&value()?)?),
                _ if !s.starts_with('-') => o.names.push(s.clone()),
                _ => return Err("invalid package option".into()),
            }
        }
        Ok(o)
    }
}
struct Plan {
    target: Ref,
    body: Option<String>,
    url: String,
    metadata: Option<Meta>,
    size: usize,
}
fn install(root: &Path, dir: &Path, idx: Index, op: &str, o: Options) -> Result<String> {
    let mut plans = BTreeMap::new();
    let mut next = idx.clone();
    let mut restore = None;
    let mut group = false;
    if op == "restore" {
        let folder = o.offline.as_ref().ok_or("restore --offline DIR")?;
        if !o.names.is_empty() || o.file.is_some() || o.sha.is_some() {
            return Err("restore --offline DIR".into());
        }
        let lock = Index::decode(&read(&folder.join("lock.json"), MAX)?)?;
        next.revoked.extend(lock.revoked.iter().cloned());
        for (k, e) in &lock.rows {
            let body = read(&folder.join(&e.active.hash), LIMIT)?;
            plans.insert(
                k.clone(),
                Plan {
                    target: e.active.clone(),
                    size: body.len(),
                    body: Some(body),
                    metadata: None,
                    url: String::new(),
                },
            );
        }
        restore = Some(lock);
    } else if o.file.is_some() || o.names.iter().any(|s| s.starts_with("github:")) {
        if op != "install"
            || o.names.len() + usize::from(o.file.is_some()) != 1
            || o.offline.is_some()
        {
            return Err("install one fixed source at a time".into());
        }
        let hash = o
            .sha
            .clone()
            .filter(|s| hex(s, 64))
            .ok_or("provide independent --sha256 HEX")?;
        if let Some(file) = &o.file {
            let body = read(&path(file)?, LIMIT)?;
            if digest(body.as_bytes()) != hash {
                return Err("file digest mismatch".into());
            }
            let (m, _) = package(&body, true)?;
            plans.insert(
                m.name.clone(),
                Plan {
                    target: Ref {
                        hash,
                        ver: m.ver.clone(),
                        src: "file".into(),
                    },
                    url: String::new(),
                    size: body.len(),
                    metadata: Some(m),
                    body: Some(body),
                },
            );
        } else {
            let (repo, spec) = o.names[0][7..]
                .rsplit_once('/')
                .ok_or("github:owner/repo/name@x.y.z")?;
            if !network::repo(repo) {
                return Err("invalid repository".into());
            }
            let (k, ver) = spec.split_once('@').ok_or("version required")?;
            id(k)?;
            version(ver)?;
            plans.insert(
                k.into(),
                Plan {
                    target: Ref {
                        hash,
                        ver: ver.into(),
                        src: repo.into(),
                    },
                    url: format!("https://github.com/{repo}/releases/download/{k}-v{ver}/{k}.json"),
                    size: 0,
                    metadata: None,
                    body: None,
                },
            );
        }
    } else {
        if o.sha.is_some() {
            return Err("--sha256 requires --file or github:".into());
        }
        let c = idx.catalog(dir)?;
        if op == "install" || o.names.iter().any(|s| s.starts_with('@')) {
            c.current()?;
        }
        let mut names = BTreeSet::new();
        if op == "update" && o.names.is_empty() {
            names.extend(idx.rows.keys().cloned())
        } else if o.names.is_empty() {
            return Err("expected package name".into());
        }
        for spec in &o.names {
            if let Some(g) = spec.strip_prefix('@') {
                group = true;
                let mut matched = false;
                for i in &c.items {
                    if i.m.group == g {
                        names.insert(i.m.name.clone());
                        matched = true
                    }
                }
                if !matched {
                    return Err(format!("unknown group {g}"));
                }
            } else {
                names.insert(spec.clone());
            }
        }
        for spec in names {
            let (k, ver) = spec
                .split_once('@')
                .map_or((spec.as_str(), None), |(k, v)| (k, Some(v)));
            id(k)?;
            if o.exclude.contains(k) {
                continue;
            }
            if op == "update" {
                let e = idx.rows.get(k).ok_or("not installed")?;
                if e.pin || e.active.src != "official" {
                    plans.insert(
                        k.to_string(),
                        Plan {
                            target: e.active.clone(),
                            body: None,
                            url: String::new(),
                            size: 0,
                            metadata: None,
                        },
                    );
                    continue;
                }
            }
            c.current()?;
            let i = c.select(k, ver)?;
            if op == "update" && version(&i.m.ver)? < version(&idx.rows[k].active.ver)? {
                return Err("use install with a fixed version to downgrade".into());
            }
            let plan = Plan {
                target: Ref {
                    hash: i.hash.clone(),
                    ver: i.m.ver.clone(),
                    src: "official".into(),
                },
                body: None,
                metadata: Some(i.m.clone()),
                size: i.size,
                url: format!(
                    "https://github.com/{REPO}/releases/download/{}/{}.json",
                    i.tag, k
                ),
            };
            if plans
                .insert(k.to_string(), plan)
                .is_some_and(|p| p.target.hash != i.hash)
            {
                return Err("conflicting version selection".into());
            }
        }
    }

    let mut report = Vec::new();
    let mut changed = false;
    for (k, p) in &mut plans {
        let old = idx.rows.get(k);
        let skip = old.is_some_and(|e| {
            e.active == p.target
                && (p.url.is_empty() && op == "update" || idx.check(dir, k, &e.active).is_ok())
        }) && restore.is_none();
        let switch = old.is_some_and(|e| e.active.src != p.target.src);
        if next.revoked.contains(&p.target.hash) {
            return Err(format!("revoked {k}"));
        }
        if switch && !o.switch && !o.dry {
            return Err(format!(
                "{k}: {} -> {}, confirm with --switch-source",
                old.unwrap().active.src,
                p.target.src
            ));
        }
        let action = if skip {
            "skip"
        } else if old.is_some() {
            "replace"
        } else {
            "install"
        };
        let shadow = user(root, k);
        if o.new_only && (shadow || old.is_some() || catalog::builtin(k).is_some()) {
            return Err("selection changed, rerun recommend --select".into());
        }
        if !skip && shadow && !o.yes && !o.dry {
            return Err(format!(
                "{k}: shadowed by user rule, use --yes to keep it and install underneath"
            ));
        }
        let cached = read(&dir.join(&p.target.hash), LIMIT)
            .ok()
            .filter(|s| digest(s.as_bytes()) == p.target.hash);
        let reuse = cached.is_some();
        if p.body.is_none() {
            p.body = cached;
        }
        if let Some(body) = &p.body {
            if digest(body.as_bytes()) != p.target.hash {
                return Err(format!("{k}: SHA-256 mismatch"));
            }
            if p.metadata.is_none() {
                p.metadata = Some(package(body, true)?.0);
            }
        }
        let size = if skip || reuse {
            "0".to_string()
        } else if p.size == 0 {
            "unknown (max 524288)".into()
        } else {
            p.size.to_string()
        };
        let download = if p.body.is_some() || o.offline.is_some() {
            "0"
        } else {
            &size
        };
        let license = p
            .metadata
            .as_ref()
            .map_or("unknown", |m| m.license.as_str());
        report.push(format!(
            "{action} {k}@{} {} {license} download {download} B disk +{size} B{}{}",
            p.target.ver,
            p.target.src,
            if shadow { " shadowed by user" } else { "" },
            if switch { " source change" } else { "" }
        ));
        changed |= !skip;
    }
    if report.is_empty() {
        return Ok(crate::messages::tr("未选择任何补全包", "nothing selected").into());
    }
    let report = report.join("\n");
    if o.dry || !changed {
        return Ok(report);
    }
    if (group || plans.len() > 1) && !o.yes && restore.is_none() {
        if !std::io::stdin().is_terminal() {
            return Err(format!("{report}\nconfirm group with --yes"));
        }
        eprintln!("{report}\nProceed? [y/N]");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(io)?;
        if !matches!(line.trim(), "y" | "Y" | "yes") {
            return Err("cancelled".into());
        }
    }
    let mut objects = BTreeMap::new();
    for (k, p) in plans {
        let old = idx.rows.get(&k);
        if restore.is_none()
            && old.is_some_and(|e| {
                e.active == p.target
                    && (p.url.is_empty() && op == "update" || idx.check(dir, &k, &e.active).is_ok())
            })
        {
            continue;
        }
        let body = if let Some(s) = p.body {
            s
        } else if let Some(folder) = &o.offline {
            read(&folder.join(format!("{k}.json")), LIMIT)?
        } else {
            network::fetch(p.url, LIMIT, 0)?.ok_or("missing package")?
        };
        if p.size != 0 && body.len() != p.size || digest(body.as_bytes()) != p.target.hash {
            return Err(format!("{k}: size or SHA-256 mismatch"));
        }
        let (m, _) = package(&body, true)?;
        if m.name != k || m.ver != p.target.ver || p.metadata.as_ref().is_some_and(|v| v != &m) {
            return Err(format!("{k}: manifest mismatch"));
        }
        objects.insert(p.target.hash.clone(), body);
        let flags = restore.as_ref().and_then(|i| i.rows.get(&k)).or(old);
        let prev = old.and_then(|e| {
            if e.active == p.target {
                e.prev.clone()
            } else {
                Some(e.active.clone())
            }
        });
        next.rows.insert(
            k,
            Entry {
                active: p.target,
                prev,
                enabled: flags.is_none_or(|e| e.enabled),
                pin: flags.is_some_and(|e| e.pin),
            },
        );
    }
    if o.new_only && o.names.iter().any(|k| user(root, k)) {
        return Err("user rule changed, rerun recommend --select".into());
    }
    next.commit(dir, &idx, &objects)?;
    Ok(report)
}
pub(super) fn dispatch(args: &[String]) -> Option<Result<String>> {
    let (op, args) = args.split_first()?;
    if !matches!(
        op.as_str(),
        "list"
            | "recommend"
            | "info"
            | "search"
            | "catalog"
            | "install"
            | "update"
            | "enable"
            | "disable"
            | "remove"
            | "pin"
            | "unpin"
            | "rollback"
            | "export"
            | "restore"
            | "prune"
    ) {
        return None;
    }
    Some((|| {
        let root = author::home().ok_or("expected local HOME")?;
        let dir = root.join(DIR);
        let idx = Index::load(&dir)?;
        let synced = idx.synced;
        let result = match (op.as_str(), args) {
            ("recommend", _) => recommend::run(&root, &dir, idx, args),
            ("list", []) => listing(&root, &dir, &idx, op, ""),
            ("info" | "search", [k]) => listing(&root, &dir, &idx, op, k),
            ("catalog", [sub, rest @ ..]) if sub == "refresh" => refresh(&dir, &idx, rest),
            ("install" | "update" | "restore", _) => {
                install(&root, &dir, idx, op, Options::parse(args)?)
            }
            ("enable" | "disable" | "remove" | "pin" | "unpin" | "rollback", [k]) => {
                change(&dir, idx, op, k)
            }
            ("export", [flag, out]) if matches!(flag.as_str(), "--lock" | "--bundle") => idx
                .export(&dir, &path(out)?, flag == "--bundle")
                .map(|_| "exported".into()),
            ("prune", []) => idx.clean(&dir, false, None),
            ("prune", [s]) if s == "--dry-run" => idx.clean(&dir, true, None),
            _ => Err(crate::messages::tr("参数无效，请查看 fsh --completions --help", "invalid arguments, see --completions --help").into()),
        };
        result.map_err(|e| {
            if matches!(op.as_str(), "catalog" | "install" | "update") {
                format!(
                    "{e}\nlast sync (Unix): {synced}; offline: install --file FILE --sha256 HEX"
                )
            } else {
                e
            }
        })
    })())
}
