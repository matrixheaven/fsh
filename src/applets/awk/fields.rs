use super::*;

impl<'a> Interp<'a> {
    pub(super) fn set_record(&mut self, s: String) {
        // keep the old field strings: the next split reuses their buffers
        if self.fields.is_empty() {
            self.fields.push(s);
        } else {
            self.fields[0] = s;
        }
        self.invalidate_fields();
        self.record_valid = true;
    }

    #[cold]
    #[inline(never)]
    fn split_alt_mode(&mut self, rec: &str) -> Option<Vec<String>> {
        if self.field_mode == 1 {
            let fpat = self.sget_slot(self.sp.fpat);
            if fpat.is_empty() {
                return None;
            }
            if rec.is_empty() {
                return Some(Vec::new());
            }
            let Ok(r) = self.regex(&fpat) else {
                return Some(vec![rec.to_string()]);
            };
            let mut out = Vec::new();
            let mut pos = 0usize;
            while pos <= rec.len() {
                match r.find_at_posix(rec, pos) {
                    Some((ms, me)) => {
                        out.push(rec[ms..me].to_string());
                        if me > ms {
                            pos = me;
                        } else if pos < rec.len() {
                            pos += rec[pos..].chars().next().map_or(1, char::len_utf8);
                        } else {
                            break;
                        }
                    }
                    None => break,
                }
            }
            return Some(out);
        }
        let fw = self.sget_slot(self.sp.fieldwidths);
        if fw.trim().is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        let mut chars = rec.chars();
        for tok in fw.split_whitespace() {
            if chars.as_str().is_empty() {
                break;
            }
            let (skip_s, width_s) = match tok.split_once(':') {
                Some((s, w)) => (Some(s), w),
                None => (None, tok),
            };
            if let Some(ss) = skip_s {
                let skip: usize = ss.parse().unwrap_or(0);
                for _ in 0..skip {
                    if chars.next().is_none() {
                        break;
                    }
                }
                if chars.as_str().is_empty() {
                    break;
                }
            }
            if width_s == "*" {
                parts.push(chars.as_str().to_string());
                break;
            }
            let w: usize = match width_s.parse() {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let start = chars.as_str();
            let mut consumed = 0usize;
            for _ in 0..w {
                match chars.next() {
                    Some(ch) => consumed += ch.len_utf8(),
                    None => break,
                }
            }
            parts.push(start[..consumed].to_string());
        }
        Some(parts)
    }

    #[inline]
    fn get_cached_fpat(&mut self, fpat: &str, ic: bool) -> Option<(Rc<AwkRegex>, Option<(u8, u8, bool)>)> {
        if let Some((ref cf, cic, ref re, csv)) = self.fpat_cache {
            if cic == ic && cf == fpat {
                return Some((re.clone(), csv));
            }
        }
        let re = self.regex(fpat).ok()?;
        let csv = parse_csv_fpat(fpat, ic);
        self.fpat_cache = Some((fpat.to_string(), ic, re.clone(), csv));
        Some((re, csv))
    }

    #[inline]
    pub(super) fn get_cached_fs(&mut self, fs: &str, ic: bool) -> Option<(Rc<AwkRegex>, bool)> {
        if let Some((ref cf, cic, ref re, ref lut)) = self.fs_cache {
            if cic == ic && cf == fs {
                return Some((re.clone(), lut.is_some()));
            }
        }
        let re = self.regex(fs).ok()?;
        let lut = parse_ascii_class_sep(fs, ic);
        let has_lut = lut.is_some();
        self.fs_cache = Some((fs.to_string(), ic, re.clone(), lut));
        Some((re, has_lut))
    }

    #[inline]
    pub(super) fn get_cached_patsplit(&mut self, pat: &str, ic: bool) -> EResult<(Rc<AwkRegex>, bool)> {
        if let Some((ref cp, cic, ref re, ref lut)) = self.patsplit_cache {
            if cic == ic && cp == pat {
                return Ok((re.clone(), lut.is_some()));
            }
        }
        let re = self.regex(pat)?;
        let lut = parse_ascii_class_plus(pat, ic);
        let has_lut = lut.is_some();
        self.patsplit_cache = Some((pat.to_string(), ic, re.clone(), lut));
        Ok((re, has_lut))
    }

    #[inline]
    pub(super) fn get_cached_rs(&mut self, rs: &str, ic: bool) -> Option<Rc<Regex>> {
        if let Some((ref cr, cic, ref re)) = self.rs_cache {
            if cic == ic && cr == rs {
                return Some(re.clone());
            }
        }
        let re = Rc::new(compile_re(rs, ic).ok()?);
        self.rs_cache = Some((rs.to_string(), ic, re.clone()));
        Some(re)
    }

    #[inline]
    fn ensure_fw_cache(&mut self, fw: &str) -> bool {
        if self.fw_cache.as_ref().is_some_and(|(s, _)| s == fw) {
            return !self.fw_cache.as_ref().unwrap().1.is_empty();
        }
        let mut specs: Vec<(usize, Option<usize>)> = Vec::new();
        for tok in fw.split_whitespace() {
            let (skip_s, width_s) = match tok.split_once(':') {
                Some((s, w)) => (Some(s), w),
                None => (None, tok),
            };
            let skip = skip_s.map_or(0, |ss| ss.parse::<usize>().unwrap_or(0));
            if width_s == "*" {
                specs.push((skip, None));
                break;
            }
            match width_s.parse::<usize>() {
                Ok(n) if n > 0 => specs.push((skip, Some(n))),
                _ => break,
            }
        }
        let non_empty = !specs.is_empty();
        self.fw_cache = Some((fw.to_string(), specs));
        non_empty
    }

    /// Fast zero-copy field count when only `NF` is read (avoids copying `$1..$NF` into `self.fields`).
    /// Leaves `self.fields_valid == false` so subsequent `$k` accesses still split lazily.
    pub(super) fn count_nf(&mut self) -> usize {
        if self.fields_valid {
            return self.nf;
        }
        if !self.csv && self.field_mode == 0 {
            let rs_empty = match &self.globals.vals[self.sp.rs] {
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => s.is_empty(),
                _ => self.sget_slot(self.sp.rs).is_empty(),
            };
            if !rs_empty {
                let fs_rc: Option<Rc<String>> = match &self.globals.vals[self.sp.fs] {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(s.clone()),
                    _ => None,
                };
                let fs_owned;
                let fs: &str = match &fs_rc {
                    Some(rc) => rc.as_str(),
                    None => {
                        fs_owned = self.sget_slot(self.sp.fs);
                        &fs_owned
                    }
                };
                let bs = self.fields[0].as_bytes();
                if fs == " " {
                    if bs.is_empty() {
                        return 0;
                    }
                    let mut n = 0usize;
                    let mut i = 0usize;
                    while i < bs.len() {
                        while i < bs.len() && matches!(bs[i], b' ' | b'\t' | b'\n') {
                            i += 1;
                        }
                        if i >= bs.len() {
                            break;
                        }
                        n += 1;
                        match memchr::memchr3(b' ', b'\t', b'\n', &bs[i..]) {
                            Some(rel) => i += rel + 1,
                            None => break,
                        }
                    }
                    return n;
                }
                if !self.icase() && fs.len() == 1 && !"^$.[]|()*+?{}\\ ".contains(fs) {
                    if bs.is_empty() {
                        return 0;
                    }
                    return memchr::memchr_iter(fs.as_bytes()[0], bs).count() + 1;
                }
            }
        }
        self.split_fields();
        self.nf
    }

    pub(super) fn split_fields(&mut self) {
        if self.fields_valid {
            return;
        }
        if self.csv {
            self.fields.truncate(1);
            let parts = csv_fields(&self.fields[0]);
            self.nf = parts.len();
            self.fields.extend(parts);
            self.fields_valid = true;
            return;
        }
        let rec = std::mem::take(&mut self.fields[0]);
        if self.field_mode == 1 {
            let ic = self.icase();
            let fpat_rc: Option<Rc<String>> = match &self.globals.vals[self.sp.fpat] {
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(s.clone()),
                _ => None,
            };
            let fpat_owned;
            let fpat: &str = match &fpat_rc {
                Some(rc) => rc.as_str(),
                None => {
                    fpat_owned = self.sget_slot(self.sp.fpat);
                    &fpat_owned
                }
            };
            if !fpat.is_empty() {
                let mut n = 0usize;
                if !rec.is_empty() {
                    if let Some((r, csv_fast)) = self.get_cached_fpat(fpat, ic) {
                        let fields = &mut self.fields;
                        if let Some((sep, quote, allow_empty)) = csv_fast {
                            let bs = rec.as_bytes();
                            let mut pos = 0usize;
                            let mut prev_nonempty = false;
                            while pos < bs.len() {
                                let b = bs[pos];
                                if b == sep {
                                    if allow_empty {
                                        if prev_nonempty {
                                            prev_nonempty = false;
                                        } else {
                                            n += 1;
                                            if n < fields.len() {
                                                fields[n].clear();
                                            } else {
                                                fields.push(String::new());
                                            }
                                        }
                                    } else {
                                        prev_nonempty = false;
                                    }
                                    pos += 1;
                                    continue;
                                }
                                let unq_end = memchr::memchr(sep, &bs[pos..]).map_or(bs.len(), |r| pos + r);
                                let q_end = if b == quote && pos + 1 < bs.len() && bs[pos + 1] != quote {
                                    memchr::memchr(quote, &bs[pos + 1..]).map_or(0, |r| pos + 1 + r + 1)
                                } else {
                                    0
                                };
                                let end = unq_end.max(q_end);
                                n += 1;
                                let part = &rec[pos..end];
                                if n < fields.len() {
                                    let f = &mut fields[n];
                                    f.clear();
                                    f.push_str(part);
                                } else {
                                    fields.push(part.to_string());
                                }
                                prev_nonempty = end > pos;
                                pos = end;
                            }
                            if allow_empty && !prev_nonempty {
                                n += 1;
                                if n < fields.len() {
                                    fields[n].clear();
                                } else {
                                    fields.push(String::new());
                                }
                            }
                        } else {
                            let mut pos = 0usize;
                            let mut prev_nonempty = false;
                            let mut last_end = 0usize;
                            while pos <= rec.len() {
                                match r.find_at_posix(&rec, pos) {
                                    Some((ms, me)) => {
                                        if ms == me && prev_nonempty && ms == last_end {
                                            prev_nonempty = false;
                                            if pos < rec.len() {
                                                pos += rec[pos..].chars().next().map_or(1, char::len_utf8);
                                                continue;
                                            } else {
                                                break;
                                            }
                                        }
                                        n += 1;
                                        let part = &rec[ms..me];
                                        if n < fields.len() {
                                            let f = &mut fields[n];
                                            f.clear();
                                            f.push_str(part);
                                        } else {
                                            fields.push(part.to_string());
                                        }
                                        prev_nonempty = me > ms;
                                        last_end = me;
                                        if me > ms {
                                            pos = me;
                                        } else if pos < rec.len() {
                                            pos += rec[pos..].chars().next().map_or(1, char::len_utf8);
                                        } else {
                                            break;
                                        }
                                    }
                                    None => break,
                                }
                            }
                        }
                    } else {
                        n = 1;
                        if 1 < self.fields.len() {
                            self.fields[1].clear();
                            self.fields[1].push_str(&rec);
                        } else {
                            self.fields.push(rec.clone());
                        }
                    }
                }
                self.fields.truncate(n + 1);
                self.fields[0] = rec;
                self.nf = n;
                self.fields_valid = true;
                return;
            }
        } else if self.field_mode == 2 {
            let fw_rc: Option<Rc<String>> = match &self.globals.vals[self.sp.fieldwidths] {
                Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(s.clone()),
                _ => None,
            };
            let fw_owned;
            let fw: &str = match &fw_rc {
                Some(rc) => rc.as_str(),
                None => {
                    fw_owned = self.sget_slot(self.sp.fieldwidths);
                    &fw_owned
                }
            };
            if !fw.trim().is_empty() && self.ensure_fw_cache(fw) {
                let specs = &self.fw_cache.as_ref().unwrap().1;
                let fields = &mut self.fields;
                let mut n = 0usize;
                if rec.is_ascii() {
                    let len = rec.len();
                    let mut pos = 0usize;
                    for &(skip, width) in specs {
                        pos = pos.saturating_add(skip);
                        if pos >= len {
                            break;
                        }
                        let end = match width {
                            None => len,
                            Some(w) => pos.saturating_add(w).min(len),
                        };
                        n += 1;
                        let part = &rec[pos..end];
                        if n < fields.len() {
                            let f = &mut fields[n];
                            f.clear();
                            f.push_str(part);
                        } else {
                            fields.push(part.to_string());
                        }
                        pos = end;
                        if width.is_none() {
                            break;
                        }
                    }
                } else {
                    let mut chars = rec.chars();
                    for &(skip, width) in specs {
                        if chars.as_str().is_empty() {
                            break;
                        }
                        for _ in 0..skip {
                            if chars.next().is_none() {
                                break;
                            }
                        }
                        if chars.as_str().is_empty() {
                            break;
                        }
                        let part = match width {
                            None => {
                                let rem = chars.as_str();
                                n += 1;
                                if n < fields.len() {
                                    let f = &mut fields[n];
                                    f.clear();
                                    f.push_str(rem);
                                } else {
                                    fields.push(rem.to_string());
                                }
                                break;
                            }
                            Some(w) => {
                                let start = chars.as_str();
                                let mut consumed = 0usize;
                                for _ in 0..w {
                                    match chars.next() {
                                        Some(ch) => consumed += ch.len_utf8(),
                                        None => break,
                                    }
                                }
                                &start[..consumed]
                            }
                        };
                        n += 1;
                        if n < fields.len() {
                            let f = &mut fields[n];
                            f.clear();
                            f.push_str(part);
                        } else {
                            fields.push(part.to_string());
                        }
                    }
                }
                self.fields.truncate(n + 1);
                self.fields[0] = rec;
                self.nf = n;
                self.fields_valid = true;
                return;
            }
        } else if self.field_mode != 0 {
            if let Some(parts) = self.split_alt_mode(&rec) {
                self.fields[0] = rec;
                self.fields.truncate(1);
                self.nf = parts.len();
                self.fields.extend(parts);
                self.fields_valid = true;
                return;
            }
        }
        let fs_rc: Option<Rc<String>> = match &self.globals.vals[self.sp.fs] {
            Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => Some(s.clone()),
            _ => None,
        };
        let fs_owned;
        let fs: &str = match &fs_rc {
            Some(rc) => rc.as_str(),
            None => {
                fs_owned = self.sget_slot(self.sp.fs);
                &fs_owned
            }
        };
        let rs_empty = match &self.globals.vals[self.sp.rs] {
            Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => s.is_empty(),
            _ => self.sget_slot(self.sp.rs).is_empty(),
        };
        let ic = self.icase();
        if !rs_empty && (fs == " " || (fs.len() == 1 && fs.as_bytes()[0] < 0x80)) {
            // common cases (default blanks, one plain character): split into the existing
            // field strings, reusing their buffers instead of allocating every field
            let mut n = 0;
            let fields = &mut self.fields;
            let mut put = |part: &str| {
                n += 1;
                if n < fields.len() {
                    let f = &mut fields[n];
                    f.clear();
                    f.push_str(part);
                } else {
                    fields.push(part.to_string());
                }
            };
            if !rec.is_empty() {
                let bs = rec.as_bytes();
                if fs == " " {
                    let mut i = 0usize;
                    while i < bs.len() {
                        while i < bs.len() && matches!(bs[i], b' ' | b'\t' | b'\n') {
                            i += 1;
                        }
                        if i >= bs.len() {
                            break;
                        }
                        let start = i;
                        match memchr::memchr3(b' ', b'\t', b'\n', &bs[start..]) {
                            Some(rel) => {
                                put(&rec[start..start + rel]);
                                i = start + rel + 1;
                            }
                            None => {
                                put(&rec[start..]);
                                break;
                            }
                        }
                    }
                } else {
                    let sep = fs.as_bytes()[0];
                    let mut start = 0usize;
                    for pos in memchr::memchr_iter(sep, bs) {
                        put(&rec[start..pos]);
                        start = pos + 1;
                    }
                    put(&rec[start..]);
                }
            }
            self.fields.truncate(n + 1);
            self.fields[0] = rec;
            self.nf = n;
            self.fields_valid = true;
            return;
        }
        // Multi-char regex FS with non-empty RS: reuse field buffers in-place (with ASCII LUT fastpath for `[...]+`).
        if !rs_empty && fs.chars().count() > 1 {
            if let Some((r, has_lut)) = self.get_cached_fs(fs, ic) {
                let mut n = 0usize;
                if !rec.is_empty() {
                    if has_lut {
                        let (lut, is_plus) = {
                            let (ref b, ip) = self.fs_cache.as_ref().unwrap().3.as_ref().unwrap();
                            (b.as_ref(), *ip)
                        };
                        let fields = &mut self.fields;
                        let bs = rec.as_bytes();
                        let mut i = 0usize;
                        let mut start = 0usize;
                        while i < bs.len() {
                            if lut[bs[i] as usize] {
                                n += 1;
                                let part = &rec[start..i];
                                if n < fields.len() {
                                    let f = &mut fields[n];
                                    f.clear();
                                    f.push_str(part);
                                } else {
                                    fields.push(part.to_string());
                                }
                                if is_plus {
                                    while i < bs.len() && lut[bs[i] as usize] {
                                        i += 1;
                                    }
                                } else {
                                    i += 1;
                                }
                                start = i;
                            } else {
                                i += 1;
                            }
                        }
                        n += 1;
                        let part = &rec[start..];
                        if n < fields.len() {
                            let f = &mut fields[n];
                            f.clear();
                            f.push_str(part);
                        } else {
                            fields.push(part.to_string());
                        }
                    } else {
                        let fields = &mut self.fields;
                        let mut last = 0usize;
                        let mut pos = 0usize;
                        while pos < rec.len() {
                            let hit = if r.posix_alts.is_some() {
                                r.find_at_posix(&rec, pos)
                            } else {
                                r.re.find_at(&rec, pos).map(|m| (m.start(), m.end()))
                            };
                            let Some((ms, me)) = hit else {
                                break;
                            };
                            if ms == me {
                                pos = next_char_boundary(&rec, me);
                                continue;
                            }
                            n += 1;
                            let part = &rec[last..ms];
                            if n < fields.len() {
                                let f = &mut fields[n];
                                f.clear();
                                f.push_str(part);
                            } else {
                                fields.push(part.to_string());
                            }
                            last = me;
                            pos = me;
                        }
                        n += 1;
                        let part = &rec[last..];
                        if n < fields.len() {
                            let f = &mut fields[n];
                            f.clear();
                            f.push_str(part);
                        } else {
                            fields.push(part.to_string());
                        }
                    }
                }
                self.fields.truncate(n + 1);
                self.fields[0] = rec;
                self.nf = n;
                self.fields_valid = true;
                return;
            }
        }
        let parts = self.split_with(&rec, fs, rs_empty);
        self.fields[0] = rec;
        self.fields.truncate(1);
        self.nf = parts.len();
        self.fields.extend(parts);
        self.fields_valid = true;
    }

    fn split_with(&mut self, s: &str, fs: &str, paragraph: bool) -> Vec<String> {
        self.split_with_seps(s, fs, paragraph, None)
    }

    pub(super) fn split_regex_parts(r: &AwkRegex, s: &str, mut seps: Option<&mut Vec<(usize, String)>>) -> Vec<String> {
        let mut parts = Vec::new();
        let mut last = 0usize;
        let mut pos = 0usize;
        while pos < s.len() {
            let hit = if r.posix_alts.is_some() {
                r.find_at_posix(s, pos)
            } else {
                r.re.find_at(s, pos).map(|m| (m.start(), m.end()))
            };
            let Some((ms, me)) = hit else {
                break;
            };
            // POSIX/gawk: zero-length regex matches never split a non-empty FS regex.
            if ms == me {
                pos = next_char_boundary(s, me);
                continue;
            }
            parts.push(s[last..ms].to_string());
            if let Some(ref mut sev) = seps {
                sev.push((parts.len(), s[ms..me].to_string()));
            }
            last = me;
            pos = me;
        }
        parts.push(s[last..].to_string());
        parts
    }

    pub(super) fn split_with_seps(&mut self, s: &str, fs: &str, paragraph: bool, mut seps: Option<&mut Vec<(usize, String)>>) -> Vec<String> {
        if s.is_empty() {
            return vec![];
        }
        if fs.is_empty() {
            let parts: Vec<String> = s.chars().map(|c| c.to_string()).collect();
            if let Some(se) = seps {
                for idx in 1..parts.len() {
                    se.push((idx, String::new()));
                }
            }
            return parts;
        }
        if fs == " " {
            if let Some(se) = seps {
                let mut parts = Vec::new();
                let bytes = s.as_bytes();
                let mut p = 0usize;
                let is_ws = |b: u8| matches!(b, b' ' | b'\t' | b'\n');
                let ws0 = p;
                while p < bytes.len() && is_ws(bytes[p]) { p += 1; }
                if p > ws0 {
                    se.push((0, s[ws0..p].to_string()));
                }
                while p < bytes.len() {
                    let fs_start = p;
                    while p < bytes.len() && !is_ws(bytes[p]) { p += 1; }
                    parts.push(s[fs_start..p].to_string());
                    let ws_start = p;
                    while p < bytes.len() && is_ws(bytes[p]) { p += 1; }
                    if p > ws_start {
                        se.push((parts.len(), s[ws_start..p].to_string()));
                    }
                }
                return parts;
            }
            return s.split(|c: char| c == ' ' || c == '\t' || c == '\n').filter(|x| !x.is_empty()).map(String::from).collect();
        }
        let mut v: Vec<String> = if fs.chars().count() == 1 {
            let c = fs.chars().next().unwrap();
            let parts: Vec<String> = s.split(c).map(String::from).collect();
            if let Some(se) = seps {
                for idx in 1..parts.len() {
                    se.push((idx, fs.to_string()));
                }
            }
            parts
        } else {
            match self.regex(fs) {
                Ok(r) => Self::split_regex_parts(&r, s, seps.as_deref_mut()),
                Err(_) => vec![s.to_string()],
            }
        };
        if paragraph && fs != " " {
            // in paragraph mode newline is always a separator too
            v = v.into_iter().flat_map(|x| x.split('\n').map(String::from).collect::<Vec<_>>()).collect();
        }
        v
    }

    #[inline]
    pub(super) fn ensure_record(&mut self) {
        if !self.record_valid {
            self.rebuild_record();
        }
    }

    pub(super) fn rebuild_record(&mut self) {
        let ofs = self.sget_slot(self.sp.ofs);
        if self.fields.is_empty() {
            self.fields.push(String::new());
        }
        let mut dst = std::mem::take(&mut self.fields[0]);
        dst.clear();
        for i in 1..=self.nf {
            if i > 1 {
                dst.push_str(&ofs);
            }
            dst.push_str(&self.fields[i]);
        }
        self.fields[0] = dst;
        self.record_valid = true;
    }

    pub(super) fn get_field(&mut self, i: usize) -> Val {
        if i == 0 {
            self.ensure_record();
            return strnum(&self.fields[0]);
        }
        let s = self.field_str(i);
        if s.is_empty() {
            // gawk: a field past NF (or empty) is the null string, compared as a string
            // (`$9 == 0` is false, `$9 == ""` and `$9 < 1` are true)
            val_str_ref("")
        } else {
            strnum(s)
        }
    }

    fn set_field(&mut self, i: usize, s: String) {
        if i == 0 {
            self.set_record(s);
            return;
        }
        let i = i.min(1_000_000);
        self.split_fields();
        if i > self.nf {
            self.fields.resize(i + 1, String::new());
            self.nf = i;
        }
        self.fields[i] = s;
        self.record_valid = false;
    }

    /// Zero-alloc in-place `sub`/`gsub` directly on `$k` (`k > 0`) or a plain scalar `Expr::Var`.
    /// Returns `Ok(Some(n))` when applied in place, `Ok(None)` to fall back to general eval/assign.
    pub(super) fn try_sub_inplace(
        &mut self,
        target: &Expr,
        sr: Option<crate::applets::grep::SimpleRe<'_>>,
        re_opt: Option<&AwkRegex>,
        repl: &str,
        global: bool,
        ic: bool,
    ) -> EResult<Option<usize>> {
        match target {
            Expr::Field(fe) => {
                let k_opt = match &**fe {
                    Expr::Num(fk) if *fk >= 1.0 && fk.is_finite() => Some((*fk as usize).min(1_000_000)),
                    _ => {
                        let fk = self.eval_num(fe)?;
                        if fk >= 1.0 && fk.is_finite() {
                            Some((fk as usize).min(1_000_000))
                        } else {
                            return Ok(None);
                        }
                    }
                };
                if let Some(k) = k_opt {
                    self.split_fields();
                    if k <= self.nf {
                        let mut buf = std::mem::take(&mut self.fmt_buf);
                        buf.clear();
                        let res = if let Some(sre) = sr {
                            substitute_simple_into(sre, &self.fields[k], repl, global, ic, &mut buf)
                        } else if let Some(re) = re_opt {
                            Some(substitute_into(re, &self.fields[k], repl, global, ic, &mut buf))
                        } else {
                            None
                        };
                        if let Some(n) = res {
                            if n > 0 {
                                std::mem::swap(&mut self.fields[k], &mut buf);
                                self.record_valid = false;
                            }
                            buf.clear();
                            self.fmt_buf = buf;
                            return Ok(Some(n));
                        }
                        buf.clear();
                        self.fmt_buf = buf;
                    }
                }
                Ok(None)
            }
            Expr::Var(vn, vslot) if !special_scalar(vn) => {
                let raw = self.resolve_slot(vn, vslot);
                let mut buf = std::mem::take(&mut self.fmt_buf);
                buf.clear();
                let res = match self.cell_at(raw) {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => {
                        if let Some(sre) = sr {
                            substitute_simple_into(sre, s, repl, global, ic, &mut buf)
                        } else if let Some(re) = re_opt {
                            Some(substitute_into(re, s, repl, global, ic, &mut buf))
                        } else {
                            None
                        }
                    }
                    Cell::Untyped | Cell::Scalar(Val::Uninit) => {
                        if let Some(sre) = sr {
                            substitute_simple_into(sre, "", repl, global, ic, &mut buf)
                        } else if let Some(re) = re_opt {
                            Some(substitute_into(re, "", repl, global, ic, &mut buf))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(n) = res {
                    if n > 0 {
                        let cell = self.cell_at_mut(raw);
                        if let Cell::Scalar(v) = cell {
                            update_val_str(v, &buf);
                        } else {
                            *cell = Cell::Scalar(val_str_ref(&buf));
                        }
                    }
                    buf.clear();
                    self.fmt_buf = buf;
                    return Ok(Some(n));
                }
                buf.clear();
                self.fmt_buf = buf;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    // ---------------------------------------------------------------- lvalues

    pub(super) fn assign(&mut self, lv: &Expr, v: Val) -> EResult<Val> {
        match lv {
            Expr::Var(n, slot) => {
                if n == "NF" {
                    let raw = num_of(&v);
                    if !raw.is_finite() || raw < 0.0 || raw > 1_000_000.0 {
                        return Err(Ctl::Err(format!("NF set to invalid value {}", raw)));
                    }
                }
                self.set_var_at(n, slot, v.clone())?;
            }
            Expr::Field(e) => {
                let i = num_of(&self.eval(e)?);
                if !i.is_finite() || i < 0.0 || i > 1_000_000.0 {
                    return Err(Ctl::Err(format!("attempt to access field {}", i)));
                }
                let cf = self.convfmt();
                self.set_field(i as usize, str_of(&v, &cf));
            }
            Expr::Index(n, idx, slot) => {
                if let [e] = idx.as_slice() {
                    if let Expr::Field(fe) = e {
                        if let Expr::Num(kf) = **fe {
                            if kf >= 0.0 {
                                let a = self.get_array_at(n, slot)?;
                                let k = self.field_str(kf as usize);
                                a.borrow_mut().set_str(k, v.clone());
                                return Ok(v);
                            }
                        }
                    }
                    if let Some(di) = self.peek_dense_idx(e) {
                        let a = self.get_array_at(n, slot)?;
                        a.borrow_mut().set_int(di, v.clone());
                        return Ok(v);
                    }
                    let kv = self.eval(e)?;
                    if let Val::Num(f) = kv {
                        if f >= 0.0 && f.fract() == 0.0 && f < 16_777_216.0 {
                            let a = self.get_array_at(n, slot)?;
                            a.borrow_mut().set_int(f as usize, v.clone());
                            return Ok(v);
                        }
                    }
                    let cf = if matches!(kv, Val::Num(_)) { Some(self.convfmt()) } else { None };
                    let k = str_of(&kv, cf.as_deref().map_or("", String::as_str));
                    let a = self.get_array_at(n, slot)?;
                    a.borrow_mut().set(k, v.clone());
                    return Ok(v);
                }
                let mut key_buf = std::mem::take(&mut self.sub_buf);
                let r = self.fill_subscript(idx, &mut key_buf);
                if let Err(e) = r {
                    self.sub_buf = key_buf;
                    return Err(e);
                }
                let a = self.get_array_at(n, slot)?;
                a.borrow_mut().set_str(&key_buf, v.clone());
                self.sub_buf = key_buf;
            }
            Expr::Group(e) => return self.assign(e, v),
            _ => return Err(Ctl::Err("assignment to non-lvalue".into())),
        }
        Ok(v)
    }

    pub(super) fn fill_subscript(&mut self, idx: &[Expr], out: &mut String) -> EResult<()> {
        out.clear();
        if idx.len() == 1 {
            if let Expr::Field(fe) = &idx[0] {
                if let Expr::Num(k) = **fe {
                    if k >= 0.0 {
                        out.push_str(self.field_str(k as usize));
                        return Ok(());
                    }
                }
            }
            let v = self.eval(&idx[0])?;
            match &v {
                Val::Uninit => {}
                Val::Str(s) | Val::StrNum(s, _) => out.push_str(s),
                Val::Num(n) => {
                    let cf = self.convfmt();
                    out.push_str(&fmt_num(*n, &cf));
                }
            }
            return Ok(());
        }
        let sep_rc = self.sget_slot(self.sp.subsep);
        let cf = self.convfmt();
        for (i, e) in idx.iter().enumerate() {
            if i > 0 {
                out.push_str(&sep_rc);
            }
            self.push_expr_text(e, &cf, out)?;
        }
        Ok(())
    }

    pub(super) fn subscript(&mut self, idx: &[Expr]) -> EResult<String> {
        let mut s = String::new();
        self.fill_subscript(idx, &mut s)?;
        Ok(s)
    }

    // ---------------------------------------------------------------- expressions

    /// $i as text, without making a value ("" past NF).
    /// When fields haven't been split yet and FS/RS are simple, hops directly to field `i`
    /// in `$0` without splitting remaining fields or allocating `String`s.
    #[inline]
    pub(super) fn field_str(&mut self, i: usize) -> &str {
        if i == 0 {
            self.ensure_record();
            return &self.fields[0];
        }
        if !self.fields_valid {
            if let Some(fb) = self.span_fs {
                if let Some(&(s, e)) = self.field_spans.get(i - 1) {
                    return &self.fields[0][s as usize..e as usize];
                }
                if self.span_done {
                    return "";
                }
                if fb != b' ' && self.fields[0].len() <= u32::MAX as usize {
                    let b = self.fields[0].as_bytes();
                    if b.is_empty() {
                        self.span_done = true;
                        return "";
                    }
                    let mut p = self.span_cursor;
                    while self.field_spans.len() < i && !self.span_done {
                        if let Some(rel) = memchr::memchr(fb, &b[p..]) {
                            let e = p + rel;
                            self.field_spans.push((p as u32, e as u32));
                            p = e + 1;
                        } else {
                            self.field_spans.push((p as u32, b.len() as u32));
                            p = b.len();
                            self.span_done = true;
                        }
                    }
                    self.span_cursor = p;
                    if let Some(&(s, e)) = self.field_spans.get(i - 1) {
                        return &self.fields[0][s as usize..e as usize];
                    }
                    return "";
                }
            }
            return self.field_str_slow(i);
        }
        self.fields.get(i).map_or("", String::as_str)
    }

    /// Perform `arr[$kf] += delta` without cloning the array `Rc` or allocating the key.
    #[inline]
    pub(super) fn add_num_array_field(&mut self, name: &str, slot: &Slot, kf: usize, delta: f64) -> EResult<(f64, f64)> {
        let _ = self.field_str(kf);
        let raw = self.resolve_slot(name, slot);
        let key: &str = if kf == 0 {
            &self.fields[0]
        } else if !self.fields_valid && self.span_fs.is_some() {
            match self.field_spans.get(kf - 1) {
                Some(&(s, e)) => &self.fields[0][s as usize..e as usize],
                None => "",
            }
        } else if kf <= self.nf {
            &self.fields[kf]
        } else {
            ""
        };
        let c = if (raw & LOCAL_BIT) != 0 {
            &mut self.frames.last_mut().unwrap().cells[(raw & !LOCAL_BIT) as usize]
        } else {
            &mut self.globals.vals[raw as usize]
        };
        match c {
            Cell::Array(a) => Ok(a.borrow_mut().add_num(key, delta)),
            Cell::Untyped => {
                let a: Arr = Rc::new(RefCell::new(OrdMap::default()));
                let res = a.borrow_mut().add_num(key, delta);
                *c = Cell::Array(a);
                Ok(res)
            }
            Cell::Scalar(_) => Err(Ctl::Err(format!("fatal: attempt to use scalar `{}' as an array", name))),
        }
    }

    #[inline(never)]
    fn field_str_slow(&mut self, i: usize) -> &str {
        if !self.fields_valid {
            if !self.csv && self.field_mode == 0 {
                let rs_nonempty = match &self.globals.vals[self.sp.rs] {
                    Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) => !s.is_empty(),
                    _ => false,
                };
                if rs_nonempty {
                    let fs_byte = match &self.globals.vals[self.sp.fs] {
                        Cell::Scalar(Val::Str(s) | Val::StrNum(s, _)) if s.len() == 1 => {
                            let b = s.as_bytes()[0];
                            if b == b' ' || (b < 0x80 && !b"^$.[]|()*+?{\\".contains(&b)) {
                                Some(b)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(fb) = fs_byte {
                        let rec_len = self.fields[0].len();
                        if rec_len <= u32::MAX as usize {
                            if self.span_fs != Some(fb) {
                                self.field_spans.clear();
                                self.span_cursor = 0;
                                self.span_fs = Some(fb);
                                self.span_done = false;
                            }
                            if i > self.field_spans.len() && !self.span_done {
                                let b = self.fields[0].as_bytes();
                                if fb == b' ' {
                                    let mut p = self.span_cursor;
                                    while self.field_spans.len() < i {
                                        while p < b.len() && matches!(b[p], b' ' | b'\t' | b'\n') {
                                            p += 1;
                                        }
                                        if p >= b.len() {
                                            self.span_done = true;
                                            break;
                                        }
                                        let s = p;
                                        while p < b.len() && !matches!(b[p], b' ' | b'\t' | b'\n') {
                                            p += 1;
                                        }
                                        self.field_spans.push((s as u32, p as u32));
                                    }
                                    self.span_cursor = p;
                                } else if b.is_empty() {
                                    self.span_done = true;
                                } else {
                                    let mut p = self.span_cursor;
                                    while self.field_spans.len() < i && !self.span_done {
                                        if let Some(rel) = memchr::memchr(fb, &b[p..]) {
                                            let e = p + rel;
                                            self.field_spans.push((p as u32, e as u32));
                                            p = e + 1;
                                        } else {
                                            self.field_spans.push((p as u32, b.len() as u32));
                                            p = b.len();
                                            self.span_done = true;
                                        }
                                    }
                                    self.span_cursor = p;
                                }
                            }
                            if let Some(&(s, e)) = self.field_spans.get(i - 1) {
                                return &self.fields[0][s as usize..e as usize];
                            }
                            return "";
                        }
                        return field_slice_fast(&self.fields[0], i, fb);
                    }
                    // Multi-char `[...]` / `[...]+` ASCII class FS fast path: hop straight to field `i`.
                    let ic = self.icase();
                    let fs_rc: Option<Rc<String>> = match &self.globals.vals[self.sp.fs] {
                        Cell::Scalar(Val::Str(s) | Val::StrNum(s, _))
                            if s.len() >= 3 && s.starts_with('[') && (s.ends_with(']') || s.ends_with("]+")) =>
                        {
                            Some(s.clone())
                        }
                        _ => None,
                    };
                    if let Some(fs_rc) = fs_rc {
                        let cache_ok = self.fs_cache.as_ref().is_some_and(|(cf, cic, _, _)| *cic == ic && cf == fs_rc.as_str());
                        if !cache_ok {
                            let _ = self.get_cached_fs(&fs_rc, ic);
                        }
                        if let Some((_, _, _, Some((ref lut, is_plus)))) = self.fs_cache {
                            return field_slice_lut_fast(&self.fields[0], i, lut, is_plus);
                        }
                    }
                }
            }
            self.split_fields();
        }
        if i <= self.nf {
            &self.fields[i]
        } else {
            ""
        }
    }

}
