//! Windows LF record consumers only. Never rewrite a producer, byte stream or file.
use std::io::{self, Read};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Text,
    // cat FILE | grep passes the file handle directly instead of making a pipe.
    FusedCat,
    Legacy,
    Strict,
}

impl Mode {
    pub fn for_shell(sh: &crate::shell::Shell, temps: &[(String, String)]) -> Self {
        if !cfg!(windows) || sh.opts.strict_line_endings {
            return Self::Strict;
        }
        let value = temps
            .iter()
            .rev()
            .find(|(k, _)| k == "FLASH_SH_PIPE_TEXT")
            .map(|(_, v)| v.clone())
            .or_else(|| sh.get_str("FLASH_SH_PIPE_TEXT"));
        if value.as_deref() == Some("legacy") {
            Self::Legacy
        } else {
            Self::Text
        }
    }
}

thread_local! {
    static MODE: std::cell::Cell<Mode> = const { std::cell::Cell::new(Mode::Text) };
}

pub fn scoped<T>(mode: Mode, run: impl FnOnce() -> T) -> T {
    let old = MODE.replace(mode);
    let result = run();
    MODE.set(old);
    result
}

pub fn active(file: &std::fs::File) -> bool {
    cfg!(windows) && MODE.get() != Mode::Strict && crate::shell::is_pipe(file)
}

pub fn text() -> bool {
    cfg!(windows) && MODE.get() == Mode::Text
}

pub fn grep_pipe(fd: &std::fs::File) -> bool {
    cfg!(windows) && (MODE.get() == Mode::FusedCat || (text() && crate::shell::is_pipe(fd)))
}

pub fn memory(input: &[u8], lf: bool) -> std::borrow::Cow<'_, [u8]> {
    if !lf || !text() || !input.contains(&b'\r') {
        return std::borrow::Cow::Borrowed(input);
    }
    let mut bytes = Vec::with_capacity(input.len());
    Lines::wrap(input, true)
        .read_to_end(&mut bytes)
        .expect("slice reader");
    std::borrow::Cow::Owned(bytes)
}

pub struct Lines<R = std::fs::File> {
    pub inner: R,
    convert: bool,
    pending: bool,
    spare: Option<u8>,
    repeated: bool,
    legacy: bool,
}

impl Lines {
    pub fn new(file: std::fs::File, lf: bool) -> Self {
        let convert = lf && active(&file);
        Self::wrap(file, convert)
    }
}

impl<R> Lines<R> {
    pub fn wrap(inner: R, convert: bool) -> Self {
        Self {
            inner,
            convert,
            pending: false,
            spare: None,
            repeated: false,
            legacy: MODE.get() == Mode::Legacy,
        }
    }
}

// Repeated CRs before LF are ambiguous on an untagged byte pipe. Preserve
// the entire run in streaming filters, so applying another filter is lossless.
// A final read/mapfile/command substitution can then consume one terminator.
impl<R: Read> Read for Lines<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if !self.convert {
            return self.inner.read(buf);
        }
        if let Some(byte) = self.spare.take() {
            buf[0] = byte;
            return Ok(1);
        }
        if buf.len() == 1 {
            let mut pair = [0; 2];
            let n = self.read(&mut pair)?;
            if n == 2 {
                self.spare = Some(pair[1]);
            }
            if n != 0 {
                buf[0] = pair[0];
            }
            return Ok(n.min(1));
        }
        loop {
            let start = usize::from(self.pending);
            if self.pending {
                buf[0] = b'\r';
            }
            let n = self.inner.read(&mut buf[start..])?;
            self.pending = false;
            if n == 0 {
                return Ok(start);
            }
            let end = start + n;
            let Some(mut out) = memchr::memchr(b'\r', &buf[..end]) else {
                return Ok(end);
            };
            for i in out..end {
                if buf[i] == b'\r' {
                    if i + 1 == end {
                        self.pending = true;
                        break;
                    }
                    let strip = buf[i + 1] == b'\n' && !self.repeated;
                    self.repeated = !self.legacy && buf[i + 1] == b'\r';
                    if strip {
                        continue;
                    }
                }
                buf[out] = buf[i];
                out += 1;
            }
            if out > 0 {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_stable_across_buffers() {
        let data = b"\r\nx\r\n\xff\rZ\n\r\r\n\r\r\r\nlast\r";
        let expected = b"\nx\n\xff\rZ\n\r\r\n\r\r\r\nlast\r";
        for size in 1..=data.len() {
            for input in [data.as_slice(), expected.as_slice()] {
                let mut r = Lines::wrap(input, true);
                let mut got = Vec::new();
                let mut buf = vec![0; size];
                loop {
                    let n = r.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                assert_eq!(got, expected, "buffer size {size}");
            }
        }
    }
}
