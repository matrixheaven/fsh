//! Lean, zero-extra-dep, in-process text & utility applets:
//! `cat`, `head`, `tail`, `wc`, `sort`, `uniq`, `cut`, `tr`, `tee`, `tac`, `paste`, `comm`,
//! `nl`, `fold`, `join`, `split`, `shuf`, `base64`, `od`, `seq`, `expr`, `basename`, `dirname`, `yes`, `expand`.
use crate::applets::grep::{bre_to_ere, ere_to_rust};
use crate::path;
use crate::shell::{Fd, Io, Stream};
use std::cmp::Ordering;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(test)]
mod r2_unit_tests {
    use super::*;

    #[test]
    fn fold8_ascii_upper_exact_all_256() {
        for base in 0..=255u8 {
            let mut bytes = [0u8; 8];
            for lane in 0..8 {
                bytes[lane] = base.wrapping_add(lane as u8);
            }
            let got = fold8_ascii_upper(u64::from_ne_bytes(bytes)).to_ne_bytes();
            let want = bytes.map(|b| b.to_ascii_uppercase());
            assert_eq!(got, want, "mismatch for base={base}");
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn base64_decode_avx2_exact_all_256_lanes() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        const ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut dec_tbl = [255u8; 256];
        for (i, &c) in ENC.iter().enumerate() {
            dec_tbl[c as usize] = i as u8;
        }
        // Exhaustively verify every byte 0..=255 at every lane 0..31.
        let mut dst = [0u8; 64];
        for lane in 0..32 {
            for b in 0..=255u8 {
                let mut src = [b'A'; 32];
                src[lane] = b;
                let (ci, co) = unsafe { base64_decode_avx2(&src, &mut dst) };
                if dec_tbl[b as usize] < 64 {
                    assert_eq!((ci, co), (32, 24), "valid byte {b:#x} rejected at lane {lane}");
                    let mut exp = [0u8; 24];
                    for g in 0..8 {
                        let v0 = dec_tbl[src[g * 4] as usize];
                        let v1 = dec_tbl[src[g * 4 + 1] as usize];
                        let v2 = dec_tbl[src[g * 4 + 2] as usize];
                        let v3 = dec_tbl[src[g * 4 + 3] as usize];
                        exp[g * 3] = (v0 << 2) | (v1 >> 4);
                        exp[g * 3 + 1] = (v1 << 4) | (v2 >> 2);
                        exp[g * 3 + 2] = (v2 << 6) | v3;
                    }
                    assert_eq!(&dst[..24], &exp[..], "decode mismatch for byte {b:#x} at lane {lane}");
                } else {
                    assert_eq!((ci, co), (0, 0), "invalid byte {b:#x} accepted at lane {lane}");
                }
            }
        }
        // Verify multi-vector decode of all 64 alphabet chars mixed.
        let mut src2 = [0u8; 128];
        for i in 0..128 {
            src2[i] = ENC[(i * 7 + 3) & 63];
        }
        let mut dst2 = [0u8; 128];
        let (ci, co) = unsafe { base64_decode_avx2(&src2, &mut dst2) };
        assert_eq!((ci, co), (128, 96));
        for g in 0..32 {
            let v0 = dec_tbl[src2[g * 4] as usize];
            let v1 = dec_tbl[src2[g * 4 + 1] as usize];
            let v2 = dec_tbl[src2[g * 4 + 2] as usize];
            let v3 = dec_tbl[src2[g * 4 + 3] as usize];
            assert_eq!(dst2[g * 3], (v0 << 2) | (v1 >> 4));
            assert_eq!(dst2[g * 3 + 1], (v1 << 4) | (v2 >> 2));
            assert_eq!(dst2[g * 3 + 2], (v2 << 6) | v3);
        }
    }

    #[test]
    fn wc_utf8_chars_only_matches_std_from_utf8() {
        fn ref_count(data: &[u8]) -> u64 {
            let mut carry = [0u8; 4];
            let mut cl = 0usize;
            let (mut w, mut in_w, mut m, mut cur_l, mut max_l) = (0u64, false, 0u64, 0u64, 0u64);
            wc_utf8_chunk(data, &mut carry, &mut cl, false, false, false, true, false, &mut w, &mut in_w, &mut m, &mut cur_l, &mut max_l, true);
            m
        }
        fn fast_count_chunked(data: &[u8], chunk_sz: usize) -> u64 {
            let mut carry = [0u8; 4];
            let mut cl = 0usize;
            let mut m = 0u64;
            for ch in data.chunks(chunk_sz) {
                wc_utf8_chars_only(ch, &mut carry, &mut cl, &mut m, false);
            }
            if cl > 0 {
                wc_utf8_chars_only(&[], &mut carry, &mut cl, &mut m, true);
            }
            m
        }
        let samples: Vec<Vec<u8>> = vec![
            b"hello world 1234567890!".to_vec(),
            "hello 世界 🎉 alpha 测试 βγδ 1234567890\n".as_bytes().to_vec(),
            // Invalid sequences: overlong, surrogate, >U+10FFFF, lone continuations, truncated tails.
            vec![0x80, 0xBF, 0xC0, 0xAF, 0xC1, 0xBF, 0xC2, 0x80, 0xE0, 0x9F, 0x80, 0xE0, 0xA0, 0x80],
            vec![0xED, 0x9F, 0xBF, 0xED, 0xA0, 0x80, 0xED, 0xBF, 0xBF, 0xF0, 0x8F, 0x80, 0x80, 0xF0, 0x90, 0x80, 0x80],
            vec![0xF4, 0x8F, 0xBF, 0xBF, 0xF4, 0x90, 0x80, 0x80, 0xF5, 0x80, 0x80, 0x80, 0xFF, b'A'],
            vec![0xE4, 0xB8, b'A', 0xF0, 0x9F, 0x98, b'B', 0xE4, 0xB8],
            // Deterministic pseudo-random mix of valid UTF-8 + arbitrary bytes.
            {
                let mut v = Vec::new();
                let mut st = 0x1234_5678u32;
                for i in 0..400 {
                    st = st.wrapping_mul(1664525).wrapping_add(1013904223);
                    match i % 5 {
                        0 => v.extend_from_slice("世界".as_bytes()),
                        1 => v.extend_from_slice("🚀".as_bytes()),
                        2 => v.extend_from_slice(b"abcdefghij"),
                        3 => v.push((st >> 24) as u8),
                        _ => {
                            v.push((st >> 24) as u8);
                            v.push((st >> 16) as u8);
                        }
                    }
                }
                v
            },
        ];
        for (si, s) in samples.iter().enumerate() {
            let want = ref_count(s);
            for &csz in &[1usize, 2, 3, 4, 5, 7, 13, 64, 4096] {
                let got = fast_count_chunked(s, csz);
                assert_eq!(got, want, "sample {si} chunk_sz={csz} mismatch");
            }
        }
    }
}

mod records;
pub(crate) use records::*;
mod follow;
pub(crate) use follow::*;
mod count;
pub(crate) use count::*;
mod sort;
pub(crate) use sort::*;
mod fields;
pub(crate) use fields::*;
mod streams;
pub(crate) use streams::*;
mod join;
pub(crate) use join::*;
mod split;
pub(crate) use split::*;
mod bytes;
pub(crate) use bytes::*;
mod numbers;
pub(crate) use numbers::*;
mod expr;
pub(crate) use expr::*;
mod misc;
pub(crate) use misc::*;

pub(crate) fn display_width(c: char) -> u64 { char_display_width(c) }
