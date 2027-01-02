use super::*;
use bzip2::{bufread::BzDecoder, write::BzEncoder};
use flate2::{bufread::GzDecoder, write::GzEncoder};
use lzma_rust2::{XzOptions, XzReader, XzWriter};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password};
use std::time::{Duration, UNIX_EPOCH};
use tree::Tree;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

pub const INPUT: u64 = 128 << 20;
const MEMORY_KB: usize = 128 * 1024;

fn tar_write(w: impl Write, sources: &[Source]) -> Result {
    // Count uncompressed bytes (including PAX and padding), so every
    // archive we create also fits the reader's budget.
    struct Limited<W>(W, u64);
    impl<W: Write> Write for Limited<W> {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            check()?;
            if b.len() as u64 > self.1 {
                return Err(io::Error::other("tar too large"));
            }
            let n = self.0.write(b)?;
            self.1 -= n as u64;
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    let mut a = tar::Builder::new(Limited(w, INPUT));
    a.follow_symlinks(false);
    let mut links = std::collections::HashMap::new();
    for s in sources {
        check()?;
        let mut h = tar::Header::new_ustar();
        h.set_metadata(&s.meta);
        if s.meta.is_dir() {
            h.set_size(0);
            h.set_entry_type(tar::EntryType::Directory)
        }
        if s.meta.is_file() {
            if let Some((dev, id, 2..)) = fsh_runtime::files::file_id_nlink(&s.path, false) {
                if let Some(first) = links.get(&(dev, id)) {
                    h.set_size(0);
                    h.set_entry_type(tar::EntryType::Link);
                    a.append_link(&mut h, &s.name, first)?;
                    continue;
                }
                links.insert((dev, id), s.name.as_str());
            }
        }
        let mut name = s.name.as_str();
        if name.len() > 99 || !name.is_ascii() {
            a.append_pax_extensions([("path", name.as_bytes())])?;
            name = "PaxEntry";
        }
        if s.meta.is_dir() {
            a.append_data(&mut h, name, io::empty())?
        } else {
            a.append_data(&mut h, name, File::open(&s.path)?)?
        }
    }
    a.finish()?;
    Ok(())
}
pub(super) fn create(cmd: &str, o: &Options, sources: &[Source], dst: &mut File) -> Result {
    match cmd {
        "tar" => match o.codec {
            's' => {
                let mut w = zstd::stream::Encoder::new(dst, 3)?;
                w.include_checksum(true)?;
                tar_write(&mut w, sources)?;
                w.finish()?;
            }
            'z' => {
                let mut w = GzEncoder::new(dst, flate2::Compression::default());
                tar_write(&mut w, sources)?;
                w.finish()?;
            }
            'j' => {
                let mut w = BzEncoder::new(dst, bzip2::Compression::default());
                tar_write(&mut w, sources)?;
                w.finish()?;
            }
            'J' => {
                let mut w = XzWriter::new(dst, XzOptions::with_preset(3))?;
                tar_write(&mut w, sources)?;
                w.finish()?;
            }
            _ => tar_write(dst, sources)?,
        },
        "zip" => {
            let mut w = ZipWriter::new(dst);
            for s in sources {
                check()?;
                let dt = time::OffsetDateTime::from(s.meta.modified()?);
                let options = SimpleFileOptions::default().last_modified_time(
                    time::PrimitiveDateTime::new(dt.date(), dt.time())
                        .try_into()
                        .unwrap_or_default(),
                );
                if s.meta.is_dir() {
                    w.add_directory(&s.name, options)?
                } else {
                    w.start_file(&s.name, options)?;
                    transfer(&mut File::open(&s.path)?, &mut w, s.meta.len())?;
                }
            }
            w.finish()?;
        }
        _ => {
            let mut w = ArchiveWriter::new(dst)?;
            for s in sources {
                check()?;
                w.push_archive_entry(
                    ArchiveEntry::from_path(&s.path, s.name.clone()),
                    if s.meta.is_dir() {
                        None
                    } else {
                        Some(File::open(&s.path)?)
                    },
                )?;
            }
            w.finish()?;
        }
    }
    Ok(())
}
// bsdtar pads compressed pipes to a record boundary. Only accept zeros
// after a complete, verified member. Never strip zeros from a codec trailer.
fn tar_members(codec: char, src: &mut File, raw: &mut File) -> Result<u64> {
    use io::BufRead;
    let mut r = io::BufReader::new(src);
    let mut size = 0;
    for _ in 0..tree::COUNT {
        size += match codec {
            'z' => transfer(&mut GzDecoder::new(&mut r), raw, INPUT - size)?,
            'j' => transfer(&mut BzDecoder::new(&mut r), raw, INPUT - size)?,
            's' => {
                let mut decoder = zstd::stream::Decoder::with_buffer(&mut r)?.single_frame();
                decoder.window_log_max(27)?;
                transfer(&mut decoder, raw, INPUT - size)?
            }
            _ => return Err("unsupported tar codec".into()),
        };
        match r.fill_buf()?.first() {
            None => return Ok(size),
            Some(0) => loop {
                check()?;
                let data = r.fill_buf()?;
                if data.is_empty() {
                    return Ok(size);
                }
                if data.iter().any(|b| *b != 0) {
                    return Err("non-zero data after tar padding".into());
                }
                let n = data.len();
                r.consume(n);
            },
            _ => continue,
        }
    }
    Err("too many compressed tar members".into())
}
fn tar_read(o: &Options, src: &mut File, tree: &mut Tree, out: &mut dyn Write) -> Result {
    let mut head = [0; 6];
    src.read_exact(&mut head)?;
    src.rewind()?;
    let codec = match head {
        [0x28, 0xb5, 0x2f, 0xfd, ..] => 's',
        [31, 139, ..] => 'z',
        [66, 90, 104, ..] => 'j',
        [253, 55, 122, 88, 90, 0] => 'J',
        _ => '-',
    };
    if o.codec != '-' && o.codec != codec {
        return Err("wrong compression".into());
    }
    let mut raw = tempfile::tempfile()?;
    let size = match codec {
        'J' => transfer(
            &mut XzReader::new_mem_limit(src, true, MEMORY_KB as u32),
            &mut raw,
            INPUT,
        )?,
        '-' => transfer(src, &mut raw, INPUT)?,
        _ => tar_members(codec, src, &mut raw)?,
    };
    if size < 1024 || size % 512 != 0 {
        return Err("truncated tar".into());
    }
    raw.seek(io::SeekFrom::End(-1024))?;
    let mut end = [0; 1024];
    raw.read_exact(&mut end)?;
    if end != [0; 1024] {
        return Err("missing tar terminator".into());
    }
    raw.rewind()?;
    let mut archive = tar::Archive::new(raw);
    for (index, e) in archive.entries()?.enumerate() {
        check()?;
        if index >= tree::COUNT {
            return Err("too many tar entries".into());
        }
        let mut e = e?;
        let kind = e.header().entry_type();
        let path = String::from_utf8(e.path_bytes().into_owned())?;
        if kind.is_symlink() || kind.is_hard_link() {
            if o.op != 'l' {
                if !kind.is_hard_link() || e.size() != 0 {
                    return Err("symbolic or invalid tar link".into());
                }
                let target = e.link_name_bytes().ok_or("missing link name")?;
                tree.link(&path, std::str::from_utf8(&target)?)?;
                continue;
            }
            writeln!(out, "{path:?} -> {:?}", e.link_name()?)?;
            continue;
        }
        if !kind.is_dir() && !kind.is_file() {
            return Err("unsupported tar member type".into());
        }
        let stamp = e
            .header()
            .mtime()
            .ok()
            .and_then(|v| UNIX_EPOCH.checked_add(Duration::from_secs(v)));
        tree.accept(
            &path,
            kind.is_dir(),
            e.size(),
            stamp,
            &mut e,
            if o.op == 'l' { Some(out) } else { None },
        )?;
    }
    Ok(())
}
// Reject oversized directory tables before zip-rs builds its index.
// Only single-volume archives with a final EOCD are accepted.
fn zip_budget(src: &mut File) -> Result {
    let len = src.metadata()?.len();
    let start = len.saturating_sub(65535 + 22 + 20);
    src.seek(io::SeekFrom::Start(start))?;
    let mut tail = vec![0; (len - start) as usize];
    src.read_exact(&mut tail)?;
    let end = tail
        .windows(22)
        .enumerate()
        .rev()
        .find(|(i, b)| {
            b.starts_with(b"PK\x05\x06")
                && i + 22 + usize::from(u16::from_le_bytes([b[20], b[21]])) == tail.len()
        })
        .ok_or("missing ZIP end record")?
        .0;
    let record = &tail[end..];
    if record[4..8] != [0; 4] || record[8..10] != record[10..12] {
        return Err("split ZIP unsupported".into());
    }
    let (count, bytes) = if end >= 20 && tail[end - 20..].starts_with(b"PK\x06\x07") {
        let locator = &tail[end - 20..end];
        if locator[4..8] != [0; 4] || locator[16..] != 1u32.to_le_bytes() {
            return Err("split Zip64 unsupported".into());
        }
        src.seek(io::SeekFrom::Start(u64::from_le_bytes(
            locator[8..16].try_into()?,
        )))?;
        let mut z = [0; 56];
        src.read_exact(&mut z)?;
        if !z.starts_with(b"PK\x06\x06") || z[16..24] != [0; 8] || z[24..32] != z[32..40] {
            return Err("invalid or split Zip64".into());
        }
        (
            u64::from_le_bytes(z[32..40].try_into()?),
            u64::from_le_bytes(z[40..48].try_into()?),
        )
    } else {
        (
            u16::from_le_bytes(record[10..12].try_into()?) as u64,
            u32::from_le_bytes(record[12..16].try_into()?) as u64,
        )
    };
    if count > tree::COUNT as u64 || bytes > 24 << 20 {
        return Err("ZIP directory limit exceeded".into());
    }
    src.rewind()?;
    Ok(())
}
fn zip_read(o: &Options, src: &mut File, tree: &mut Tree, out: &mut dyn Write) -> Result {
    zip_budget(src)?;
    let mut a = ZipArchive::new(src).map_err(|e| format!("invalid or split ZIP: {e}"))?;
    if a.len() > tree::COUNT || a.has_duplicate_names() {
        return Err("too many or duplicate ZIP entries".into());
    }
    for i in 0..a.len() {
        let e = a.by_index_data(i)?;
        if e.encrypted() {
            return Err("encrypted ZIP unsupported".into());
        }
        if e.is_symlink() {
            return Err("ZIP link unsupported".into());
        }
        if !matches!(
            e.compression(),
            zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
        ) {
            return Err("unsupported ZIP compression".into());
        }
    }
    a.validate_header_consistency()?;
    if a.has_overlapping_files()? {
        return Err("overlapping ZIP entries".into());
    }
    for i in 0..a.len() {
        let mut e = a.by_index(i)?;
        let name = e.name()?.into_owned();
        let stamp = e
            .last_modified()
            .and_then(|d| time::PrimitiveDateTime::try_from(d).ok())
            .map(|d| d.assume_utc().into());
        tree.accept(
            &name,
            e.is_dir(),
            e.size(),
            stamp,
            &mut e,
            if o.op == 'l' { Some(out) } else { None },
        )?;
    }
    Ok(())
}
fn seven_read(o: &Options, src: &mut File, tree: &mut Tree, out: &mut dyn Write) -> Result {
    let mut a = ArchiveReader::new_with_memory_limit(src, Password::empty(), MEMORY_KB)
        .map_err(|e| format!("invalid, split or encrypted 7z: {e}"))?;
    a.set_thread_count(1);
    if a.archive().files.len() > tree::COUNT {
        return Err("too many entries".into());
    }
    for (i, e) in a.archive().files.iter().enumerate() {
        if a.archive().is_file_encrypted(i) {
            return Err("encrypted 7z unsupported".into());
        }
        if e.is_anti_item || e.windows_attributes & 0x400 != 0 || e.windows_attributes >> 28 == 10 {
            return Err("7z link or anti-item unsupported".into());
        }
        if o.op == 'l' {
            tree.accept(
                e.name(),
                e.is_directory(),
                e.size(),
                None,
                &mut io::empty(),
                Some(out),
            )?
        }
    }
    if o.op != 'l' {
        a.for_each_entries(|e, r| {
            let stamp = e
                .has_last_modified_date
                .then(|| u64::from(e.last_modified_date()))
                .and_then(|ticks| {
                    UNIX_EPOCH
                        .checked_sub(Duration::from_secs(11644473600))?
                        .checked_add(Duration::new(
                            ticks / 10_000_000,
                            (ticks % 10_000_000) as u32 * 100,
                        ))
                });
            tree.accept(e.name(), e.is_directory(), e.size(), stamp, r, None)
                .map_err(|e| io::Error::other(e.to_string()))?;
            Ok(true)
        })?;
    }
    Ok(())
}
pub(super) fn read(
    cmd: &str,
    o: &Options,
    src: &mut File,
    tree: &mut Tree,
    out: &mut dyn Write,
) -> Result {
    match cmd {
        "tar" => tar_read(o, src, tree, out),
        "unzip" => zip_read(o, src, tree, out),
        _ => seven_read(o, src, tree, out),
    }
}
