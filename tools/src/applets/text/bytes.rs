use super::*;

// ========================================================================= base64

/// Zero-pipe / zero-thread in-memory `base64` for stdin-only `$(echo/printf ... | base64 ...)`.
/// Returns `None` on file operands or option errors (caller falls back to `base64`).
pub fn base64_in_mem(args: &[String], input: &[u8], io: &Io) -> Option<(Vec<u8>, i32)> {
    const ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut decode, mut ignore_garbage) = (false, false);
    let mut wrap = 76usize;
    let mut done = false;
    let mut i = 0usize;
    let parse_wrap = |v: &str| -> Option<usize> {
        let t = v.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let (neg, digits) = if let Some(r) = t.strip_prefix('+') {
            (false, r)
        } else if let Some(r) = t.strip_prefix('-') {
            (true, r)
        } else {
            (false, t)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = digits.parse::<usize>().ok()?;
        if neg && n != 0 { return None; }
        Some(n)
    };
    let mut seen_stdin = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--decode" { decode = true; }
            else if a == "--ignore-garbage" { ignore_garbage = true; }
            else if a == "--wrap" {
                i += 1;
                wrap = parse_wrap(args.get(i)?)?;
            } else if let Some(v) = a.strip_prefix("--wrap=") {
                wrap = parse_wrap(v)?;
            } else if !a.starts_with("--") {
                let mut chars = a[1..].chars();
                while let Some(c) = chars.next() {
                    match c {
                        'd' | 'D' => decode = true,
                        'i' => ignore_garbage = true,
                        'w' => {
                            let v = if !chars.as_str().is_empty() {
                                chars.as_str()
                            } else {
                                i += 1;
                                args.get(i)?.as_str()
                            };
                            wrap = parse_wrap(v)?;
                            break;
                        }
                        _ => return None,
                    }
                }
            } else {
                return None;
            }
        } else if !done && a.starts_with('+') && a.len() > 1 {
            return None;
        } else if is_dev_stdin(a) && !seen_stdin {
            seen_stdin = true;
        } else {
            return None;
        }
        i += 1;
    }
    if !decode {
        let est = ((input.len() + 2) / 3) * 4 + if wrap > 0 { ((input.len() + 2) / 3) * 4 / wrap + 2 } else { 0 };
        let mut out = Vec::with_capacity(est);
        let mut col = 0usize;
        let push_ch = |b: u8, out: &mut Vec<u8>, col: &mut usize| {
            out.push(b);
            if wrap > 0 {
                *col += 1;
                if *col == wrap {
                    out.push(b'\n');
                    *col = 0;
                }
            }
        };
        let it = input.chunks_exact(3);
        let rem = it.remainder();
        for ch in it {
            let n = ((ch[0] as usize) << 16) | ((ch[1] as usize) << 8) | (ch[2] as usize);
            push_ch(ENC[(n >> 18) & 63], &mut out, &mut col);
            push_ch(ENC[(n >> 12) & 63], &mut out, &mut col);
            push_ch(ENC[(n >> 6) & 63], &mut out, &mut col);
            push_ch(ENC[n & 63], &mut out, &mut col);
        }
        if !rem.is_empty() {
            let b0 = rem[0] as usize;
            let b1 = if rem.len() > 1 { rem[1] as usize } else { 0 };
            let n = (b0 << 16) | (b1 << 8);
            push_ch(ENC[(n >> 18) & 63], &mut out, &mut col);
            push_ch(ENC[(n >> 12) & 63], &mut out, &mut col);
            push_ch(if rem.len() > 1 { ENC[(n >> 6) & 63] } else { b'=' }, &mut out, &mut col);
            push_ch(b'=', &mut out, &mut col);
        }
        if wrap > 0 && col > 0 {
            out.push(b'\n');
        }
        return Some((out, 0));
    }
    let mut dec_tbl = [255u8; 256];
    for (idx, &c) in ENC.iter().enumerate() { dec_tbl[c as usize] = idx as u8; }
    let mut out = Vec::with_capacity((input.len() / 4) * 3 + 4);
    let mut q = [0u8; 4];
    let mut qlen = 0usize;
    let mut pad_need = 0u8;
    let mut invalid = false;
    for &b in input {
        if b == b'\n' { continue; }
        if pad_need > 0 {
            if b == b'=' {
                pad_need -= 1;
                if pad_need == 0 { qlen = 0; }
                continue;
            }
            if ignore_garbage && dec_tbl[b as usize] >= 64 { continue; }
            invalid = true;
            break;
        }
        if b == b'=' {
            if qlen == 2 {
                if (q[1] & 0x0f) != 0 { invalid = true; break; }
                pad_need = 1;
            } else if qlen == 3 {
                if (q[2] & 0x03) != 0 { invalid = true; break; }
                qlen = 0;
            } else {
                invalid = true;
                break;
            }
            continue;
        }
        let v = dec_tbl[b as usize];
        if v < 64 {
            q[qlen] = v;
            qlen += 1;
            match qlen {
                2 => out.push((q[0] << 2) | (q[1] >> 4)),
                3 => out.push((q[1] << 4) | (q[2] >> 2)),
                4 => { out.push((q[2] << 6) | q[3]); qlen = 0; }
                _ => {}
            }
        } else if !ignore_garbage {
            invalid = true;
            break;
        }
    }
    if !invalid && (qlen != 0 || pad_need != 0) {
        invalid = true;
    }
    if invalid {
        io.err("base64: invalid input\n");
        return Some((out, 1));
    }
    Some((out, 0))
}

/// AVX2 base64 encoder. Encodes 24 input bytes into 32 output bytes per
/// iteration, then finishes with scalar 3-byte groups.
///
/// With `raw_line == 0` the output is contiguous (no newlines) and the number
/// of input bytes consumed is a multiple of 3 (caller handles the <3 remainder).
/// With `raw_line > 0` (a multiple of 3), each complete line of `raw_line` bytes
/// is encoded to `raw_line / 3 * 4` characters followed by '\n'; the number of
/// bytes consumed is a multiple of `raw_line`.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn base64_encode_avx2(src: &[u8], dst: &mut [u8], raw_line: usize) -> usize {
    use std::arch::x86_64::*;
    const ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    // Per 128-bit lane: reverse each 3-byte group into a big-endian 24-bit value in a dword.
    let shuf = _mm256_setr_epi8(
        2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1,
        2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1,
    );
    let mask6 = _mm256_set1_epi32(0x3f);
    let c25 = _mm256_set1_epi8(25);
    let c51 = _mm256_set1_epi8(51);
    let c61 = _mm256_set1_epi8(61);
    let off_upper = _mm256_set1_epi8(65);
    let off_lower = _mm256_set1_epi8(71);
    let off_digit = _mm256_set1_epi8(-4);
    let off_special = _mm256_set1_epi8(51);
    let mut i = 0usize;
    let mut o = 0usize;
    loop {
        let end = if raw_line == 0 { src.len() } else { i + raw_line };
        if raw_line != 0 && end > src.len() {
            break;
        }
        while i + 32 <= end {
            let lo = _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i);
            let hi = _mm_loadu_si128(src.as_ptr().add(i + 12) as *const __m128i);
            let v = _mm256_inserti128_si256(_mm256_castsi128_si256(lo), hi, 1);
            let n = _mm256_shuffle_epi8(v, shuf);
            let d0 = _mm256_and_si256(_mm256_srli_epi32(n, 18), mask6);
            let d1 = _mm256_and_si256(_mm256_srli_epi32(n, 12), mask6);
            let d2 = _mm256_and_si256(_mm256_srli_epi32(n, 6), mask6);
            let d3 = _mm256_and_si256(n, mask6);
            let idx = _mm256_or_si256(
                _mm256_or_si256(d0, _mm256_slli_epi32(d1, 8)),
                _mm256_or_si256(_mm256_slli_epi32(d2, 16), _mm256_slli_epi32(d3, 24)),
            );
            // 0..25 -> 'A'+i, 26..51 -> 'a'+(i-26), 52..61 -> '0'+(i-52), 62 -> '+', 63 -> '/'
            let mut out = _mm256_add_epi8(idx, off_upper);
            let lower = _mm256_add_epi8(idx, off_lower);
            out = _mm256_blendv_epi8(out, lower, _mm256_cmpgt_epi8(idx, c25));
            let digit = _mm256_add_epi8(idx, off_digit);
            out = _mm256_blendv_epi8(out, digit, _mm256_cmpgt_epi8(idx, c51));
            // For 62/63: 4*i + 51 (mod 256) yields 43 ('+') and 47 ('/').
            let special = _mm256_add_epi8(_mm256_slli_epi16(idx, 2), off_special);
            out = _mm256_blendv_epi8(out, special, _mm256_cmpgt_epi8(idx, c61));
            _mm256_storeu_si256(dst.as_mut_ptr().add(o) as *mut __m256i, out);
            i += 24;
            o += 32;
        }
        while i + 3 <= end {
            let n = ((src[i] as usize) << 16) | ((src[i + 1] as usize) << 8) | (src[i + 2] as usize);
            dst[o] = ENC[(n >> 18) & 63];
            dst[o + 1] = ENC[(n >> 12) & 63];
            dst[o + 2] = ENC[(n >> 6) & 63];
            dst[o + 3] = ENC[n & 63];
            i += 3;
            o += 4;
        }
        if raw_line == 0 {
            break;
        }
        debug_assert_eq!(i, end);
        dst[o] = b'\n';
        o += 1;
    }
    i
}

/// AVX2 RFC 4648 base64 decoder (32 base64 bytes -> 24 raw bytes per iteration with exact
/// 256-byte nibble-table validation). Stops before any non-alphabet byte (`\n`, `=`, invalid).
/// Returns `(consumed_src_bytes, written_dst_bytes)`.
/// Caller must guarantee `dst.len() >= (src.len() / 4) * 3 + 32`.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(super) unsafe fn base64_decode_avx2(src: &[u8], dst: &mut [u8]) -> (usize, usize) {
    use std::arch::x86_64::*;
    let mask_0f = _mm256_set1_epi8(0x0f);
    let slash_v = _mm256_set1_epi8(b'/' as i8);
    // Validation tables: (lut_lo[lo] & lut_hi[hi]) != 0 iff byte is NOT in [A-Za-z0-9+/].
    // Bit 0 (0x01): hi in {0,1,8..15}
    // Bit 1 (0x02): hi == 2 && lo not in {11 ('+'), 15 ('/')}
    // Bit 2 (0x04): hi == 3 && lo >= 10
    // Bit 3 (0x08): hi in {4,6} && lo == 0
    // Bit 4 (0x10): hi in {5,7} && lo >= 11
    let lut_lo = _mm256_setr_epi8(
        0x01 | 0x02 | 0x08, // 0
        0x01 | 0x02,        // 1
        0x01 | 0x02,        // 2
        0x01 | 0x02,        // 3
        0x01 | 0x02,        // 4
        0x01 | 0x02,        // 5
        0x01 | 0x02,        // 6
        0x01 | 0x02,        // 7
        0x01 | 0x02,        // 8
        0x01 | 0x02,        // 9
        0x01 | 0x02 | 0x04, // 10
        0x01 | 0x04 | 0x10, // 11 ('+' = 0x2B valid for hi=2)
        0x01 | 0x02 | 0x04 | 0x10, // 12
        0x01 | 0x02 | 0x04 | 0x10, // 13
        0x01 | 0x02 | 0x04 | 0x10, // 14
        0x01 | 0x04 | 0x10, // 15 ('/' = 0x2F valid for hi=2)
        0x01 | 0x02 | 0x08,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02,
        0x01 | 0x02 | 0x04,
        0x01 | 0x04 | 0x10,
        0x01 | 0x02 | 0x04 | 0x10,
        0x01 | 0x02 | 0x04 | 0x10,
        0x01 | 0x02 | 0x04 | 0x10,
        0x01 | 0x04 | 0x10,
    );
    let lut_hi = _mm256_setr_epi8(
        0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x08, 0x10,
        0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
        0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x08, 0x10,
        0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    );
    // Offset table indexed by (hi + (v == '/' ? -1 : 0)):
    // 1 ('/'): +16, 2 ('+'): +19, 3 ('0'-'9'): +4, 4..5 ('A'-'Z'): -65, 6..7 ('a'-'z'): -71
    let lut_roll = _mm256_setr_epi8(
        0, 16, 19, 4, -65, -65, -71, -71, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 16, 19, 4, -65, -65, -71, -71, 0, 0, 0, 0, 0, 0, 0, 0,
    );
    let mult1 = _mm256_set1_epi32(0x0140_0140u32 as i32);
    let mult2 = _mm256_set1_epi32(0x0001_1000u32 as i32);
    let pack_shuf = _mm256_setr_epi8(
        2, 1, 0, 6, 5, 4, 10, 9, 8, 14, 13, 12, -1, -1, -1, -1,
        2, 1, 0, 6, 5, 4, 10, 9, 8, 14, 13, 12, -1, -1, -1, -1,
    );
    let mut i = 0usize;
    let mut o = 0usize;
    while i + 32 <= src.len() {
        let v = _mm256_loadu_si256(src.as_ptr().add(i) as *const __m256i);
        let lo = _mm256_and_si256(v, mask_0f);
        let hi = _mm256_and_si256(_mm256_srli_epi32(v, 4), mask_0f);
        let err = _mm256_and_si256(
            _mm256_shuffle_epi8(lut_lo, lo),
            _mm256_shuffle_epi8(lut_hi, hi),
        );
        if _mm256_testz_si256(err, err) == 0 {
            break;
        }
        let eq_slash = _mm256_cmpeq_epi8(v, slash_v);
        let roll_idx = _mm256_add_epi8(hi, eq_slash);
        let sextets = _mm256_add_epi8(v, _mm256_shuffle_epi8(lut_roll, roll_idx));
        let m1 = _mm256_maddubs_epi16(sextets, mult1);
        let m2 = _mm256_madd_epi16(m1, mult2);
        let packed = _mm256_shuffle_epi8(m2, pack_shuf);
        let lane0 = _mm256_castsi256_si128(packed);
        let lane1 = _mm256_extracti128_si256(packed, 1);
        _mm_storeu_si128(dst.as_mut_ptr().add(o) as *mut __m128i, lane0);
        _mm_storeu_si128(dst.as_mut_ptr().add(o + 12) as *mut __m128i, lane1);
        i += 32;
        o += 24;
    }
    (i, o)
}

#[inline(never)]
pub fn base64(args: &[String], io: &Io, cwd: &Path) -> i32 {
    const ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut decode, mut ignore_garbage) = (false, false);
    let mut wrap = 76usize;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    let parse_wrap = |v: &str| -> Result<usize, String> {
        let t = v.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let (neg, digits) = if let Some(r) = t.strip_prefix('+') {
            (false, r)
        } else if let Some(r) = t.strip_prefix('-') {
            (true, r)
        } else {
            (false, t)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("base64: invalid wrap size: '{}'\n", v));
        }
        let n = digits.parse::<usize>().map_err(|_| format!("base64: invalid wrap size: '{}'\n", v))?;
        if neg && n != 0 {
            return Err(format!("base64: invalid wrap size: '{}'\n", v));
        }
        Ok(n)
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "--decode" { decode = true; }
            else if a == "--ignore-garbage" { ignore_garbage = true; }
            else if a == "--wrap" {
                i += 1;
                let Some(v) = args.get(i) else {
                    io.err("base64: option '--wrap' requires an argument\n");
                    return 1;
                };
                match parse_wrap(v) {
                    Ok(w) => wrap = w,
                    Err(e) => { io.err(&e); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--wrap=") {
                match parse_wrap(v) {
                    Ok(w) => wrap = w,
                    Err(e) => { io.err(&e); return 1; }
                }
            } else if !a.starts_with("--") {
                let mut chars = a[1..].chars();
                while let Some(c) = chars.next() {
                    match c {
                        'd' | 'D' => decode = true,
                        'i' => ignore_garbage = true,
                        'w' => {
                            let v = if !chars.as_str().is_empty() {
                                chars.as_str()
                            } else {
                                i += 1;
                                match args.get(i) {
                                    Some(s) => s.as_str(),
                                    None => { io.err("base64: option requires an argument -- 'w'\n"); return 1; }
                                }
                            };
                            match parse_wrap(v) {
                                Ok(w) => wrap = w,
                                Err(e) => { io.err(&e); return 1; }
                            }
                            break;
                        }
                        _ => { crate::applets::err_invalid_opt(io, "base64", c); return 1; }
                    }
                }
            } else { crate::applets::err_unrec_opt(io, "base64", a); return 1; }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if files.len() > 1 {
        crate::applets::err_extra(io, "base64", &(files[1]));
        return 1;
    }
    let inp = files.first().map(|s| s.as_str()).unwrap_or("-");
    if !decode {
        let mut rd = match open_reader(inp, io, cwd, "base64") {
            Ok(r) => r,
            Err(_) => return 1,
        };
        let mut out_fd = match io.fds[1].as_deref() { Some(f) => f, None => return 1 };
        let aligned_wrap = wrap > 0 && wrap % 4 == 0 && wrap <= 65536;
        let raw_line = if aligned_wrap { (wrap / 4) * 3 } else { 0 };
        let chunk_cap = if aligned_wrap {
            (180 * 1024 / raw_line).max(1) * raw_line
        } else {
            180 * 1024
        };
        let mut in_buf = vec![0u8; chunk_cap];
        let mut out_buf = if aligned_wrap {
            vec![0u8; (chunk_cap / raw_line) * (wrap + 1)]
        } else if wrap == 0 {
            vec![0u8; (chunk_cap / 3) * 4]
        } else {
            Vec::with_capacity((chunk_cap / 3) * 4 + (chunk_cap * 4) / (3 * wrap) + 4)
        };
        #[cfg(target_arch = "x86_64")]
        let has_avx2 = std::is_x86_feature_detected!("avx2");
        let enc_block = |src: &[u8], dst: &mut [u8]| -> usize {
            let mut consumed = 0usize;
            #[cfg(target_arch = "x86_64")]
            if has_avx2 && src.len() >= 32 {
                consumed = unsafe { base64_encode_avx2(src, dst, 0) };
            }
            let mut pos = (consumed / 3) * 4;
            let it = src[consumed..].chunks_exact(3);
            let rem = it.remainder();
            for ch in it {
                let n = ((ch[0] as usize) << 16) | ((ch[1] as usize) << 8) | (ch[2] as usize);
                let d = &mut dst[pos..pos + 4];
                d[0] = ENC[(n >> 18) & 63];
                d[1] = ENC[(n >> 12) & 63];
                d[2] = ENC[(n >> 6) & 63];
                d[3] = ENC[n & 63];
                pos += 4;
            }
            if !rem.is_empty() {
                let b0 = rem[0] as usize;
                let b1 = if rem.len() > 1 { rem[1] as usize } else { 0 };
                let n = (b0 << 16) | (b1 << 8);
                let d = &mut dst[pos..pos + 4];
                d[0] = ENC[(n >> 18) & 63];
                d[1] = ENC[(n >> 12) & 63];
                d[2] = if rem.len() > 1 { ENC[(n >> 6) & 63] } else { b'=' };
                d[3] = b'=';
                pos += 4;
            }
            pos
        };
        let mut col = 0usize;
        let mut eof = false;
        while !eof {
            let mut filled = 0usize;
            while filled < in_buf.len() {
                match rd.read(&mut in_buf[filled..]) {
                    Ok(0) => { eof = true; break; }
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => { crate::applets::err_io(io, "base64", inp, &e); return 1; }
                }
            }
            if filled == 0 { break; }
            let src = &in_buf[..filled];
            let written = if aligned_wrap {
                #[cfg(target_arch = "x86_64")]
                let consumed = if has_avx2 && src.len() >= raw_line {
                    unsafe { base64_encode_avx2(src, &mut out_buf, raw_line) }
                } else {
                    0
                };
                #[cfg(not(target_arch = "x86_64"))]
                let consumed = 0usize;
                if consumed > 0 {
                    let mut pos = (consumed / raw_line) * (wrap + 1);
                    let rest = &src[consumed..];
                    if !rest.is_empty() {
                        pos += enc_block(rest, &mut out_buf[pos..]);
                        out_buf[pos] = b'\n';
                        pos += 1;
                    }
                    pos
                } else {
                    let mut pos = 0usize;
                    for chunk in src.chunks(raw_line) {
                        pos += enc_block(chunk, &mut out_buf[pos..]);
                        out_buf[pos] = b'\n';
                        pos += 1;
                    }
                    pos
                }
            } else if wrap == 0 {
                enc_block(src, &mut out_buf)
            } else {
                out_buf.clear();
                let mut tmp = [0u8; 4];
                for ch in src.chunks(3) {
                    let k = enc_block(ch, &mut tmp);
                    for &b in &tmp[..k] {
                        out_buf.push(b);
                        col += 1;
                        if col == wrap {
                            out_buf.push(b'\n');
                            col = 0;
                        }
                    }
                }
                out_buf.len()
            };
            if let Err(e) = out_fd.write_all(&out_buf[..written]) {
                return finish_w(Err(e), 0);
            }
        }
        if !aligned_wrap && wrap > 0 && col > 0 {
            if let Err(e) = out_fd.write_all(b"\n") {
                return finish_w(Err(e), 0);
            }
        }
        return 0;
    }

    let in_file = match open_in_file(inp, io, cwd, "base64") { Ok(f) => f, Err(()) => return 1 };
    let Some(mut out_f) = io.fds[1].as_deref() else { return 1 };

    let mut dec_tbl = [255u8; 256];
    for (idx, &c) in ENC.iter().enumerate() { dec_tbl[c as usize] = idx as u8; }
    #[cfg(target_arch = "x86_64")]
    let has_avx2 = std::is_x86_feature_detected!("avx2");
    let mut in_buf = vec![0u8; 256 * 1024];
    let mut decoded = vec![0u8; (256 * 1024 / 4) * 3 + 64];
    let mut q = [0u8; 4];
    let mut qlen = 0usize;
    let mut pad_need = 0u8;
    let mut invalid = false;
    let mut fr = in_file.as_file();
    loop {
        let n = match fr.read(&mut in_buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                crate::applets::err_io(io, "base64", inp, &e);
                return 1;
            }
        };
        let mut out_len = 0usize;
        let mut pos = 0usize;
        let buf = &in_buf[..n];
        while pos < n {
            // Fast AVX2 (32B->24B) + scalar 4-byte block decode loop when aligned (qlen == 0 && pad_need == 0).
            if qlen == 0 && pad_need == 0 {
                loop {
                    while pos < n && buf[pos] == b'\n' {
                        pos += 1;
                    }
                    #[cfg(target_arch = "x86_64")]
                    if has_avx2 && pos + 32 <= n {
                        let (c_in, c_out) = unsafe { base64_decode_avx2(&buf[pos..n], &mut decoded[out_len..]) };
                        if c_in > 0 {
                            pos += c_in;
                            out_len += c_out;
                            continue;
                        }
                    }
                    let mut advanced = false;
                    while pos + 4 <= n {
                        let b0 = buf[pos];
                        if b0 == b'\n' {
                            pos += 1;
                            advanced = true;
                            break;
                        }
                        let v0 = dec_tbl[b0 as usize];
                        let v1 = dec_tbl[buf[pos + 1] as usize];
                        let v2 = dec_tbl[buf[pos + 2] as usize];
                        let v3 = dec_tbl[buf[pos + 3] as usize];
                        if (v0 | v1 | v2 | v3) < 64 {
                            decoded[out_len] = (v0 << 2) | (v1 >> 4);
                            decoded[out_len + 1] = (v1 << 4) | (v2 >> 2);
                            decoded[out_len + 2] = (v2 << 6) | v3;
                            out_len += 3;
                            pos += 4;
                        } else {
                            break;
                        }
                    }
                    if !advanced {
                        break;
                    }
                }
                if pos >= n {
                    break;
                }
            }
            let b = buf[pos];
            pos += 1;
            if b == b'\n' { continue; }
            if pad_need > 0 {
                if b == b'=' {
                    pad_need -= 1;
                    if pad_need == 0 { qlen = 0; }
                    continue;
                }
                if ignore_garbage && dec_tbl[b as usize] >= 64 { continue; }
                invalid = true;
                break;
            }
            if b == b'=' {
                if qlen == 2 {
                    if (q[1] & 0x0f) != 0 {
                        invalid = true;
                        break;
                    }
                    pad_need = 1;
                } else if qlen == 3 {
                    if (q[2] & 0x03) != 0 {
                        invalid = true;
                        break;
                    }
                    qlen = 0;
                } else {
                    invalid = true;
                    break;
                }
                continue;
            }
            let v = dec_tbl[b as usize];
            if v < 64 {
                q[qlen] = v;
                qlen += 1;
                match qlen {
                    2 => { decoded[out_len] = (q[0] << 2) | (q[1] >> 4); out_len += 1; }
                    3 => { decoded[out_len] = (q[1] << 4) | (q[2] >> 2); out_len += 1; }
                    4 => { decoded[out_len] = (q[2] << 6) | q[3]; out_len += 1; qlen = 0; }
                    _ => {}
                }
            } else if !ignore_garbage {
                invalid = true;
                break;
            }
        }
        if out_len > 0 {
            if let Err(e) = out_f.write_all(&decoded[..out_len]) {
                return finish_w(Err(e), if invalid { 1 } else { 0 });
            }
        }
        if invalid {
            break;
        }
    }
    if !invalid && (qlen != 0 || pad_need != 0) {
        invalid = true;
    }
    if invalid {
        io.err("base64: invalid input\n");
        return 1;
    }
    0
}

// ========================================================================= od

fn parse_od_offset(s: &str) -> Option<u64> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let s = s.strip_prefix('+').unwrap_or(s);
    if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
        return None;
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return u64::from_str_radix(&s[1..], 8).ok();
    }
    parse_size_u64(s)
}

fn od_named_char(b: u8) -> &'static str {
    const NAMES: [&str; 33] = [
        "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel",
        "bs", "ht", "nl", "vt", "ff", "cr", "so", "si",
        "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb",
        "can", "em", "sub", "esc", "fs", "gs", "rs", "us", "sp",
    ];
    let c = b & 0x7f;
    if c <= 32 { NAMES[c as usize] } else if c == 127 { "del" } else { "" }
}

fn gcd_usize(mut a: usize, mut b: usize) -> usize {
    while b != 0 { let t = b; b = a % b; a = t; }
    a.max(1)
}

fn lcm_usize(a: usize, b: usize) -> usize {
    a / gcd_usize(a, b) * b
}

#[inline(never)]
fn od_fmt_float(fv: f64, f32_bits: Option<u32>) -> String {
    if fv.is_nan() { return if fv.is_sign_negative() { "-nan" } else { "nan" }.into(); }
    if fv.is_infinite() { return if fv.is_sign_negative() { "-inf" } else { "inf" }.into(); }
    if fv == 0.0 { return if fv.is_sign_negative() { "-0" } else { "0" }.into(); }
    let neg = fv.is_sign_negative();
    let abs = fv.abs();
    let max_p = if f32_bits.is_some() { 9 } else { 17 };
    for p in 1..=max_p {
        let mut s = crate::builtins::c_general(abs, p, false, false);
        if neg { s.insert(0, '-'); }
        if let Ok(x) = s.parse::<f64>() {
            let matched = match f32_bits {
                Some(b) => (x as f32).to_bits() == b,
                None => x.to_bits() == fv.to_bits(),
            };
            if matched { return s; }
        }
    }
    let mut s = crate::builtins::c_general(abs, max_p, false, false);
    if neg { s.insert(0, '-'); }
    s
}

#[inline(never)]
pub fn od(args: &[String], io: &Io, cwd: &Path) -> i32 {
    let mut addr_radix = 'o'; // o, d, x, n
    let mut fmts: Vec<(char, usize, bool)> = Vec::new(); // (type: c, a, x, o, u, d, f; size bytes; z ascii trailer)
    let mut limit: Option<u64> = None;
    let mut skip: u64 = 0;
    let mut width: usize = 16;
    let mut width_explicit = false;
    let mut verbose = false;
    let mut big_endian = false;
    let mut strings_min: Option<usize> = None;
    let mut files = Vec::new();
    let mut done = false;
    let mut i = 0;
    let parse_type = |s: &str, fmts: &mut Vec<(char, usize, bool)>| -> Result<(), String> {
        let cs: Vec<char> = s.chars().collect();
        if cs.is_empty() {
            return Err(format!("od: invalid type string '{}'\n", s));
        }
        let mut k = 0;
        while k < cs.len() {
            let t = cs[k];
            k += 1;
            let sz = match t {
                'a' | 'c' => 1,
                'd' | 'o' | 'u' | 'x' => {
                    let s_sz = if k < cs.len() && cs[k].is_ascii_digit() {
                        let st = k;
                        while k < cs.len() && cs[k].is_ascii_digit() { k += 1; }
                        cs[st..k].iter().collect::<String>().parse::<usize>().unwrap_or(0)
                    } else if k < cs.len() && matches!(cs[k], 'C' | 'S' | 'I' | 'L') {
                        let v = match cs[k] { 'C' => 1, 'S' => 2, 'I' => 4, _ => 8 };
                        k += 1;
                        v
                    } else {
                        4
                    };
                    if !matches!(s_sz, 1 | 2 | 4 | 8) {
                        return Err(format!("od: invalid type string '{}';\nthis system doesn't provide a {}-byte integral type\n", s, s_sz));
                    }
                    s_sz
                }
                'f' => {
                    let s_sz = if k < cs.len() && cs[k].is_ascii_digit() {
                        let st = k;
                        while k < cs.len() && cs[k].is_ascii_digit() { k += 1; }
                        cs[st..k].iter().collect::<String>().parse::<usize>().unwrap_or(0)
                    } else if k < cs.len() && matches!(cs[k], 'F' | 'D' | 'L') {
                        let v = match cs[k] { 'F' => 4, _ => 8 };
                        k += 1;
                        v
                    } else {
                        8
                    };
                    if !matches!(s_sz, 4 | 8) {
                        return Err(format!("od: invalid type string '{}';\nthis system doesn't provide a {}-byte floating point type\n", s, s_sz));
                    }
                    s_sz
                }
                _ => return Err(format!("od: invalid type string '{}'\n", s)),
            };
            let z = if k < cs.len() && cs[k] == 'z' { k += 1; true } else { false };
            fmts.push((t, sz, z));
        }
        Ok(())
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !done && a == "--" { done = true; }
        else if !done && a.starts_with('-') && a != "-" {
            if a == "-v" || a == "--output-duplicates" { verbose = true; }
            else if a == "--endian=big" { big_endian = true; }
            else if a == "--endian=little" { big_endian = false; }
            else if a == "--endian" {
                i += 1;
                match args.get(i).map(|s| s.as_str()) {
                    Some("big") => big_endian = true,
                    Some("little") => big_endian = false,
                    Some(v) => { crate::applets::err_arg_for(io, "od", &(v), "--endian"); return 1; }
                    None => { io.err("od: option '--endian' requires an argument\n"); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--endian=") {
                crate::applets::err_arg_for(io, "od", &(v), "--endian");
                return 1;
            } else if a == "--strings" {
                strings_min = Some(3);
            } else if let Some(v) = a.strip_prefix("--strings=") {
                match parse_od_offset(v) {
                    Some(n) => strings_min = Some(n as usize),
                    None => { crate::applets::err_val(io, "od", "invalid -S argument", &(v)); return 1; }
                }
            } else if let Some(v) = if a == "-S" { i += 1; Some(args.get(i).map(|s| s.as_str()).unwrap_or("")) } else { a.strip_prefix("-S") } {
                match parse_od_offset(v) {
                    Some(n) => strings_min = Some(n as usize),
                    None => { crate::applets::err_val(io, "od", "invalid -S argument", &(v)); return 1; }
                }
            } else if a == "-c" { fmts.push(('c', 1, false)); }
            else if a == "-b" { fmts.push(('o', 1, false)); }
            else if a == "-x" || a == "-h" { fmts.push(('x', 2, false)); }
            else if a == "-H" || a == "-X" { fmts.push(('x', 4, false)); }
            else if a == "-o" { fmts.push(('o', 2, false)); }
            else if a == "-O" { fmts.push(('o', 4, false)); }
            else if a == "-d" { fmts.push(('u', 2, false)); }
            else if a == "-D" { fmts.push(('u', 4, false)); }
            else if a == "-s" { fmts.push(('d', 2, false)); }
            else if a == "-i" { fmts.push(('d', 4, false)); }
            else if a == "-l" || a == "-I" || a == "-L" { fmts.push(('d', 8, false)); }
            else if a == "-f" { fmts.push(('f', 4, false)); }
            else if a == "-F" { fmts.push(('f', 8, false)); }
            else if a == "-a" { fmts.push(('a', 1, false)); }
            else if let Some(v) = if a == "-A" || a == "--address-radix" { i += 1; Some(args.get(i).map(|s| s.as_str()).unwrap_or("")) } else { a.strip_prefix("--address-radix=").or_else(|| a.strip_prefix("-A")) } {
                match if v.len() == 1 { v.chars().next() } else { None } {
                    Some(c @ ('d' | 'o' | 'x' | 'n')) => addr_radix = c,
                    _ => { crate::applets::err_val(io, "od", "invalid output address radix", &(v)); return 1; }
                }
            } else if a == "-t" || a == "--format" {
                i += 1;
                match args.get(i) {
                    Some(v) => { if let Err(e) = parse_type(v, &mut fmts) { io.err(&e); return 1; } }
                    None => { io.err("od: option requires an argument -- 't'\n"); return 1; }
                }
            } else if let Some(v) = a.strip_prefix("--format=").or_else(|| a.strip_prefix("-t")) {
                if let Err(e) = parse_type(v, &mut fmts) { io.err(&e); return 1; }
            } else if let Some(v) = if a == "-N" || a == "--read-bytes" { i += 1; Some(args.get(i).map(|s| s.as_str()).unwrap_or("")) } else { a.strip_prefix("--read-bytes=").or_else(|| a.strip_prefix("-N")) } {
                match parse_od_offset(v) {
                    Some(x) => limit = Some(x),
                    None => { crate::applets::err_val(io, "od", "invalid -N argument", &(v)); return 1; }
                }
            } else if let Some(v) = if a == "-j" || a == "--skip-bytes" { i += 1; Some(args.get(i).map(|s| s.as_str()).unwrap_or("")) } else { a.strip_prefix("--skip-bytes=").or_else(|| a.strip_prefix("-j")) } {
                match parse_od_offset(v) {
                    Some(x) => skip = x,
                    None => { crate::applets::err_val(io, "od", "invalid -j argument", &(v)); return 1; }
                }
            } else if a == "--width" || a == "-w" {
                width = 32;
                width_explicit = true;
            } else if let Some(v) = a.strip_prefix("--width=").or_else(|| a.strip_prefix("-w")) {
                match v.parse::<usize>() {
                    Ok(n) if n > 0 => { width = n; width_explicit = true; }
                    _ => { crate::applets::err_val(io, "od", "invalid width", &(v)); return 1; }
                }
            } else if !a.starts_with("--") {
                let bs = a.as_bytes();
                let mut k = 1usize;
                while k < bs.len() {
                    let take = |i: &mut usize, k: usize| -> Option<&str> {
                        if k + 1 < bs.len() {
                            Some(&a[k + 1..])
                        } else {
                            *i += 1;
                            args.get(*i).map(|s| s.as_str())
                        }
                    };
                    match bs[k] {
                        b'c' => fmts.push(('c', 1, false)),
                        b'b' => fmts.push(('o', 1, false)),
                        b'x' | b'h' => fmts.push(('x', 2, false)),
                        b'H' | b'X' => fmts.push(('x', 4, false)),
                        b'o' => fmts.push(('o', 2, false)),
                        b'O' => fmts.push(('o', 4, false)),
                        b'd' => fmts.push(('u', 2, false)),
                        b'D' => fmts.push(('u', 4, false)),
                        b's' => fmts.push(('d', 2, false)),
                        b'i' => fmts.push(('d', 4, false)),
                        b'l' | b'I' | b'L' => fmts.push(('d', 8, false)),
                        b'f' => fmts.push(('f', 4, false)),
                        b'F' => fmts.push(('f', 8, false)),
                        b'a' => fmts.push(('a', 1, false)),
                        b'v' => verbose = true,
                        b'A' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("od: option requires an argument -- 'A'\n");
                                return 1;
                            };
                            match if v.len() == 1 { v.chars().next() } else { None } {
                                Some(c @ ('d' | 'o' | 'x' | 'n')) => addr_radix = c,
                                _ => { crate::applets::err_val(io, "od", "invalid output address radix", &(v)); return 1; }
                            }
                            break;
                        }
                        b't' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("od: option requires an argument -- 't'\n");
                                return 1;
                            };
                            if let Err(e) = parse_type(v, &mut fmts) { io.err(&e); return 1; }
                            break;
                        }
                        b'N' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("od: option requires an argument -- 'N'\n");
                                return 1;
                            };
                            match parse_od_offset(v) {
                                Some(x) => limit = Some(x),
                                None => { crate::applets::err_val(io, "od", "invalid -N argument", &(v)); return 1; }
                            }
                            break;
                        }
                        b'j' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("od: option requires an argument -- 'j'\n");
                                return 1;
                            };
                            match parse_od_offset(v) {
                                Some(x) => skip = x,
                                None => { crate::applets::err_val(io, "od", "invalid -j argument", &(v)); return 1; }
                            }
                            break;
                        }
                        b'S' => {
                            let Some(v) = take(&mut i, k) else {
                                io.err("od: option requires an argument -- 'S'\n");
                                return 1;
                            };
                            match parse_od_offset(v) {
                                Some(n) => strings_min = Some(n as usize),
                                None => { crate::applets::err_val(io, "od", "invalid -S argument", &(v)); return 1; }
                            }
                            break;
                        }
                        b'w' => {
                            if k + 1 < bs.len() {
                                let v = &a[k + 1..];
                                match v.parse::<usize>() {
                                    Ok(n) if n > 0 => { width = n; width_explicit = true; }
                                    _ => { crate::applets::err_val(io, "od", "invalid width", &(v)); return 1; }
                                }
                            } else {
                                width = 32;
                                width_explicit = true;
                            }
                            break;
                        }
                        c => { crate::applets::err_invalid_opt(io, "od", c as char); return 1; }
                    }
                    k += 1;
                }
            } else {
                crate::applets::err_unrec_opt(io, "od", a);
                return 1;
            }
        } else {
            files.push(a.to_string());
        }
        i += 1;
    }
    if strings_min.is_some() && !fmts.is_empty() {
        io.err("od: no type may be specified when dumping strings\n");
        return 1;
    }
    if fmts.is_empty() && strings_min.is_none() { fmts.push(('o', 2, false)); }
    if files.is_empty() { files.push("-".into()); }

    let lcm_sz = fmts.iter().map(|&(_, s, _)| s.max(1)).fold(1usize, lcm_usize);
    if width_explicit && width % lcm_sz != 0 {
        io.errf(format_args!("od: warning: invalid width {}; using {} instead\n", width, lcm_sz));
        width = lcm_sz;
    }

    // Stream across combined input operands without buffering entire files in RAM.
    let mut st = 0;
    let mut opened_any = false;
    let mut file_idx = 0usize;
    let mut cur_file: Option<InFile<'_>> = None;
    let mut rbuf = vec![0u8; 64 * 1024];
    let mut rpos = 0usize;
    let mut rlen = 0usize;

    fn od_open_next<'a>(
        files: &[String], file_idx: &mut usize, cur_file: &mut Option<InFile<'a>>,
        st: &mut i32, opened_any: &mut bool, io: &'a Io, cwd: &Path,
    ) -> bool {
        while *file_idx < files.len() {
            let f = &files[*file_idx];
            *file_idx += 1;
            match open_in_file(f, io, cwd, "od") {
                Ok(inf) => {
                    *opened_any = true;
                    *cur_file = Some(inf);
                    return true;
                }
                Err(()) => *st = 1,
            }
        }
        false
    }

    // Skip `skip` bytes across combined inputs (seeking on regular files when possible).
    let mut skipped = 0u64;
    while skipped < skip {
        if cur_file.is_none() && !od_open_next(&files, &mut file_idx, &mut cur_file, &mut st, &mut opened_any, io, cwd) {
            break;
        }
        let rem = skip - skipped;
        let f_ref = cur_file.as_ref().unwrap().as_file();
        if let Some((cur, len)) = is_seekable_file(f_ref) {
            let avail = len.saturating_sub(cur);
            if avail <= rem {
                let mut fr = f_ref;
                let _ = fr.seek(SeekFrom::Start(len));
                skipped += avail;
                cur_file = None;
                continue;
            }
            let mut fr = f_ref;
            if fr.seek(SeekFrom::Start(cur + rem)).is_ok() {
                skipped = skip;
                break;
            }
        }
        let want = (rbuf.len() as u64).min(rem) as usize;
        let mut fr = f_ref;
        match fr.read(&mut rbuf[..want]) {
            Ok(0) => cur_file = None,
            Ok(n) => skipped += n as u64,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                crate::applets::err_io(io, "od", &files[file_idx - 1], &e);
                st = 1;
                cur_file = None;
            }
        }
    }
    if skipped < skip {
        io.err("od: cannot skip past end of combined input\n");
        return 1;
    }
    if cur_file.is_none() && file_idx == 0 {
        od_open_next(&files, &mut file_idx, &mut cur_file, &mut st, &mut opened_any, io, cwd);
    }

    let mut rem_limit = limit;
    fn od_refill<'a>(
        files: &[String], file_idx: &mut usize, cur_file: &mut Option<InFile<'a>>, st: &mut i32,
        opened_any: &mut bool,
        rbuf: &mut [u8], rpos: &mut usize, rlen: &mut usize, rem_limit: &mut Option<u64>,
        io: &'a Io, cwd: &Path,
    ) -> bool {
        *rpos = 0;
        *rlen = 0;
        loop {
            if let Some(0) = *rem_limit { return false; }
            if cur_file.is_none() && !od_open_next(files, file_idx, cur_file, st, opened_any, io, cwd) {
                return false;
            }
            let want = match *rem_limit {
                Some(rem) => (rbuf.len() as u64).min(rem) as usize,
                None => rbuf.len(),
            };
            let mut fr = cur_file.as_ref().unwrap().as_file();
            match fr.read(&mut rbuf[..want]) {
                Ok(0) => *cur_file = None,
                Ok(n) => {
                    *rlen = n;
                    if let Some(rem) = rem_limit.as_mut() { *rem -= n as u64; }
                    return true;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    crate::applets::err_io(io, "od", &files[*file_idx - 1], &e);
                    *st = 1;
                    *cur_file = None;
                }
            }
        }
    }

    use std::fmt::Write as _;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    #[inline]
    fn push_od_hex(dst: &mut Vec<u8>, v: u64, digits: usize) {
        dst.push(b' ');
        for sh in (0..digits).rev() {
            dst.push(HEX[((v >> (sh * 4)) & 0xf) as usize]);
        }
    }
    #[inline]
    fn push_od_oct(dst: &mut Vec<u8>, v: u64, digits: usize) {
        dst.push(b' ');
        let mut buf = [b'0'; 24];
        let mut x = v;
        let mut i = digits;
        while i > 0 {
            i -= 1;
            buf[i] = b'0' + (x & 7) as u8;
            x >>= 3;
        }
        dst.extend_from_slice(&buf[..digits]);
    }
    #[inline]
    fn push_od_u64_w(dst: &mut Vec<u8>, v: u64, width: usize) {
        dst.push(b' ');
        let mut buf = [0u8; 24];
        let mut x = v;
        let mut p = buf.len();
        loop {
            p -= 1;
            buf[p] = b'0' + (x % 10) as u8;
            x /= 10;
            if x == 0 { break; }
        }
        let dlen = buf.len() - p;
        for _ in dlen..width { dst.push(b' '); }
        dst.extend_from_slice(&buf[p..]);
    }
    #[inline]
    fn push_od_i64_w(dst: &mut Vec<u8>, v: i64, width: usize) {
        dst.push(b' ');
        let mut buf = [0u8; 24];
        let s = fmt_i64(&mut buf, v);
        for _ in s.len()..width { dst.push(b' '); }
        dst.extend_from_slice(s);
    }
    let write_addr_bytes = |dst: &mut Vec<u8>, off: u64| match addr_radix {
        'n' => {}
        'd' => {
            let mut buf = [b'0'; 24];
            let mut x = off;
            let mut p = buf.len();
            loop {
                p -= 1;
                buf[p] = b'0' + (x % 10) as u8;
                x /= 10;
                if x == 0 { break; }
            }
            let start = p.min(buf.len() - 7);
            dst.extend_from_slice(&buf[start..]);
        }
        'x' => {
            let mut buf = [b'0'; 16];
            let mut x = off;
            let mut p = buf.len();
            loop {
                p -= 1;
                buf[p] = HEX[(x & 0xf) as usize];
                x >>= 4;
                if x == 0 { break; }
            }
            let start = p.min(buf.len() - 6);
            dst.extend_from_slice(&buf[start..]);
        }
        _ => {
            let mut buf = [b'0'; 24];
            let mut x = off;
            let mut p = buf.len();
            loop {
                p -= 1;
                buf[p] = b'0' + (x & 7) as u8;
                x >>= 3;
                if x == 0 { break; }
            }
            let start = p.min(buf.len() - 7);
            dst.extend_from_slice(&buf[start..]);
        }
    };
    let Some(mut out_w) = out_writer(io) else { return 1 };
    let mut out_b: Vec<u8> = Vec::with_capacity(68 * 1024);

    if let Some(min_len) = strings_min {
        let mut cur_str: Vec<u8> = Vec::new();
        let mut str_start = skip;
        let mut cur_off = skip;
        while rpos < rlen || od_refill(&files, &mut file_idx, &mut cur_file, &mut st, &mut opened_any, &mut rbuf, &mut rpos, &mut rlen, &mut rem_limit, io, cwd) {
            for &b in &rbuf[rpos..rlen] {
                if b == 0 {
                    if cur_str.len() >= min_len {
                        if addr_radix != 'n' {
                            write_addr_bytes(&mut out_b, str_start);
                            out_b.push(b' ');
                        }
                        if let Ok(s) = std::str::from_utf8(&cur_str) {
                            out_b.extend_from_slice(s.as_bytes());
                        }
                        out_b.push(b'\n');
                        if out_b.len() >= 64 * 1024 {
                            if let Err(e) = out_w.write_all(&out_b) { return finish_w(Err(e), st); }
                            out_b.clear();
                        }
                    }
                    cur_str.clear();
                    str_start = cur_off + 1;
                } else if (0x20..=0x7e).contains(&b) {
                    if cur_str.is_empty() { str_start = cur_off; }
                    cur_str.push(b);
                } else {
                    cur_str.clear();
                    str_start = cur_off + 1;
                }
                cur_off += 1;
            }
            rpos = rlen;
        }
        if rem_limit == Some(0) && cur_str.len() >= min_len {
            if addr_radix != 'n' {
                write_addr_bytes(&mut out_b, str_start);
                out_b.push(b' ');
            }
            if let Ok(s) = std::str::from_utf8(&cur_str) {
                out_b.extend_from_slice(s.as_bytes());
            }
            out_b.push(b'\n');
        }
        if !out_b.is_empty() {
            if let Err(e) = out_w.write_all(&out_b) { return finish_w(Err(e), st); }
        }
        return finish_w(out_w.flush(), st);
    }

    let addr_pad = match addr_radix { 'n' => b"" as &[u8], 'x' => b"      ", _ => b"       " };
    let base_field_w = |ft: char, step: usize| -> usize {
        match ft {
            'a' | 'c' => 4,
            'x' => step * 2 + 1,
            'o' => match step { 1 => 4, 2 => 7, 4 => 12, _ => 23 },
            'u' => match step { 1 => 4, 2 => 6, 4 => 11, _ => 21 },
            'd' => match step { 1 => 5, 2 => 7, 4 => 12, _ => 21 },
            'f' => if step == 4 { 16 } else { 25 },
            _ => 3,
        }
    };
    let max_line_w = fmts.iter()
        .map(|&(ft, sz, _)| (width / sz.max(1)) * base_field_w(ft, sz.max(1)))
        .max()
        .unwrap_or(0);

    let mut chunk: Vec<u8> = Vec::with_capacity(width);
    let mut prev_chunk: Vec<u8> = Vec::with_capacity(width);
    let mut has_prev = false;
    let mut starred = false;
    let mut off = 0u64;
    let mut fmt_tmp = String::with_capacity(32);
    let single_x1 = fmts.len() == 1 && fmts[0] == ('x', 1, false);
    let single_o2 = fmts.len() == 1 && fmts[0] == ('o', 2, false);
    loop {
        let line: &[u8] = if rlen - rpos >= width {
            let s = &rbuf[rpos..rpos + width];
            rpos += width;
            s
        } else {
            chunk.clear();
            while chunk.len() < width {
                if rpos == rlen && !od_refill(&files, &mut file_idx, &mut cur_file, &mut st, &mut opened_any, &mut rbuf, &mut rpos, &mut rlen, &mut rem_limit, io, cwd) {
                    break;
                }
                let take = (width - chunk.len()).min(rlen - rpos);
                chunk.extend_from_slice(&rbuf[rpos..rpos + take]);
                rpos += take;
            }
            if chunk.is_empty() { break; }
            chunk.as_slice()
        };
        if !verbose && has_prev && line.len() == width && prev_chunk.as_slice() == line {
            if !starred {
                out_b.extend_from_slice(b"*\n");
                starred = true;
                if out_b.len() >= 64 * 1024 {
                    if let Err(e) = out_w.write_all(&out_b) { return finish_w(Err(e), st); }
                    out_b.clear();
                }
            }
            off += line.len() as u64;
            continue;
        }
        starred = false;
        prev_chunk.clear();
        prev_chunk.extend_from_slice(line);
        has_prev = true;
        if single_x1 {
            write_addr_bytes(&mut out_b, skip + off);
            out_b.reserve(line.len() * 3 + 1);
            for &b in line {
                out_b.push(b' ');
                out_b.push(HEX[(b >> 4) as usize]);
                out_b.push(HEX[(b & 0xf) as usize]);
            }
            out_b.push(b'\n');
        } else if single_o2 && !big_endian {
            write_addr_bytes(&mut out_b, skip + off);
            let mut k = 0;
            while k < line.len() {
                let b0 = line[k] as u64;
                let b1 = if k + 1 < line.len() { line[k + 1] as u64 } else { 0 };
                push_od_oct(&mut out_b, b0 | (b1 << 8), 6);
                k += 2;
            }
            out_b.push(b'\n');
        } else {
            for (fi, &(ft, sz, show_z)) in fmts.iter().enumerate() {
                if fi == 0 {
                    write_addr_bytes(&mut out_b, skip + off);
                } else {
                    out_b.extend_from_slice(addr_pad);
                }
                let step = sz.max(1);
                let field_w = base_field_w(ft, step);
                let fields_per_line = (width / step).max(1);
                let pad_width = max_line_w.saturating_sub(fields_per_line * field_w);
                let mut pad_rem = pad_width;
                let mut field_rem = fields_per_line;
                let mut k = 0;
                while k < line.len() {
                    if pad_width != 0 {
                        let next_pad = (field_rem - 1) * pad_width / fields_per_line;
                        for _ in 0..(pad_rem - next_pad) { out_b.push(b' '); }
                        pad_rem = next_pad;
                    }
                    field_rem -= 1;
                    let part = &line[k..(k + step).min(line.len())];
                    let mut raw = [0u8; 8];
                    raw[..part.len()].copy_from_slice(part);
                    if big_endian && step > 1 { raw[..step].reverse(); }
                    let v = u64::from_le_bytes(raw);
                    match ft {
                        'a' => {
                            let name = od_named_char(part[0]);
                            if !name.is_empty() {
                                out_b.push(b' ');
                                for _ in name.len()..3 { out_b.push(b' '); }
                                out_b.extend_from_slice(name.as_bytes());
                            } else {
                                out_b.extend_from_slice(b"   ");
                                out_b.push(part[0] & 0x7f);
                            }
                        }
                        'c' => match part[0] {
                            0 => out_b.extend_from_slice(b"  \\0"),
                            0x07 => out_b.extend_from_slice(b"  \\a"),
                            0x08 => out_b.extend_from_slice(b"  \\b"),
                            0x09 => out_b.extend_from_slice(b"  \\t"),
                            0x0a => out_b.extend_from_slice(b"  \\n"),
                            0x0b => out_b.extend_from_slice(b"  \\v"),
                            0x0c => out_b.extend_from_slice(b"  \\f"),
                            0x0d => out_b.extend_from_slice(b"  \\r"),
                            0x20..=0x7e => { out_b.extend_from_slice(b"   "); out_b.push(part[0]); }
                            b => push_od_oct(&mut out_b, b as u64, 3),
                        },
                        'x' => push_od_hex(&mut out_b, v, step * 2),
                        'o' => {
                            let w = match step { 1 => 3, 2 => 6, 4 => 11, _ => 22 };
                            push_od_oct(&mut out_b, v, w);
                        }
                        'u' => {
                            let w = match step { 1 => 3, 2 => 5, 4 => 10, _ => 20 };
                            push_od_u64_w(&mut out_b, v, w);
                        }
                        'd' => {
                            let sv = match step { 1 => v as i8 as i64, 2 => v as i16 as i64, 4 => v as i32 as i64, _ => v as i64 };
                            let w = match step { 1 => 4, 2 => 6, 4 => 11, _ => 20 };
                            push_od_i64_w(&mut out_b, sv, w);
                        }
                        'f' => {
                            fmt_tmp.clear();
                            if step == 4 {
                                let fv = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                                let _ = write!(fmt_tmp, " {:>15}", od_fmt_float(fv as f64, Some(fv.to_bits())));
                            } else {
                                let fv = f64::from_le_bytes(raw);
                                let _ = write!(fmt_tmp, " {:>24}", od_fmt_float(fv, None));
                            }
                            out_b.extend_from_slice(fmt_tmp.as_bytes());
                        }
                        _ => push_od_hex(&mut out_b, part[0] as u64, 2),
                    }
                    k += step;
                }
                if show_z {
                    for _ in 0..(field_rem * field_w + pad_rem) { out_b.push(b' '); }
                    out_b.extend_from_slice(b"  >");
                    for &b in line {
                        out_b.push(if (0x20..=0x7e).contains(&b) { b } else { b'.' });
                    }
                    out_b.push(b'<');
                }
                out_b.push(b'\n');
            }
        }
        off += line.len() as u64;
        if out_b.len() >= 64 * 1024 {
            if let Err(e) = out_w.write_all(&out_b) { return finish_w(Err(e), st); }
            out_b.clear();
        }
    }
    if addr_radix != 'n' && opened_any {
        write_addr_bytes(&mut out_b, skip + off);
        out_b.push(b'\n');
    }
    if !out_b.is_empty() {
        if let Err(e) = out_w.write_all(&out_b) { return finish_w(Err(e), st); }
    }
    finish_w(out_w.flush(), st)
}
