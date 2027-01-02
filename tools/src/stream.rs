//! Windows descriptors passed to the tools. Only an actual console is a text
//! sink. Keep pipe, file and device writes byte-for-byte, including invalid UTF-8.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_CHAR};
use windows_sys::Win32::System::Console::{GetConsoleMode, WriteConsoleW};

pub struct Stream {
    file: File,
    // Resolve on first write. Readers and child stdio handles stay untouched.
    console: OnceLock<Option<Mutex<Decoder>>>,
}

impl From<File> for Stream {
    fn from(file: File) -> Self {
        Self {
            file,
            console: OnceLock::new(),
        }
    }
}

impl std::ops::Deref for Stream {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&self.file).read(buf)
    }
}

impl Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let console = self.console.get_or_init(|| {
            let handle = self.file.as_raw_handle();
            let mut mode = 0;
            // A character device can also be NUL. Never change the shared
            // code page, or pass an anonymous pipe to WriteConsoleW.
            (unsafe {
                GetFileType(handle) == FILE_TYPE_CHAR && GetConsoleMode(handle, &mut mode) != 0
            })
            .then(Mutex::default)
        });
        let Some(lock) = console else {
            return (&self.file).write(bytes);
        };
        let mut decoder = lock.lock().unwrap_or_else(|e| e.into_inner());
        decoder.push(bytes, |text| write_wide(&self.file, text))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        (&self.file).flush()
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self).flush()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(Some(lock)) = self.console.get_mut() {
            let decoder = lock.get_mut().unwrap_or_else(|e| e.into_inner());
            if !decoder.tail.is_empty() {
                let _ = write_wide(&self.file, "\u{fffd}");
            }
        }
    }
}

#[derive(Default)]
struct Decoder {
    // Up to three bytes of a scalar split across reads or BufWriter flushes.
    tail: Vec<u8>,
}

impl Decoder {
    fn push(
        &mut self,
        mut bytes: &[u8],
        mut send: impl FnMut(&str) -> io::Result<()>,
    ) -> io::Result<()> {
        while !self.tail.is_empty() && !bytes.is_empty() {
            let mut first = std::mem::take(&mut self.tail);
            if bytes[0] & 0xc0 != 0x80 {
                send("\u{fffd}")?;
                break;
            }
            first.push(bytes[0]);
            bytes = &bytes[1..];
            match std::str::from_utf8(&first) {
                Ok(s) => send(s)?,
                Err(e) if e.error_len().is_none() => self.tail = first,
                Err(_) => send(&String::from_utf8_lossy(&first))?,
            }
        }
        let mut chunks = bytes.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            if !chunk.valid().is_empty() {
                send(chunk.valid())?;
            }
            let bad = chunk.invalid();
            if !bad.is_empty() {
                if chunks.peek().is_none()
                    && std::str::from_utf8(bad).is_err_and(|e| e.error_len().is_none())
                {
                    self.tail.extend_from_slice(bad);
                } else {
                    send("\u{fffd}")?;
                }
            }
        }
        Ok(())
    }
}

fn write_wide(file: &File, text: &str) -> io::Result<()> {
    let mut units = [0u16; 4096];
    let mut used = 0;
    let send = |mut data: &[u16]| {
        while !data.is_empty() {
            let mut n = 0;
            // SAFETY: file stays open and data is a live UTF-16 buffer of
            // at most 4096 units for the duration of this synchronous call.
            if unsafe {
                WriteConsoleW(
                    file.as_raw_handle(),
                    data.as_ptr(),
                    data.len() as u32,
                    &mut n,
                    std::ptr::null(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            data = &data[n as usize..];
        }
        Ok(())
    };
    for ch in text.chars() {
        if used + ch.len_utf16() > units.len() {
            send(&units[..used])?;
            used = 0;
        }
        used += ch.encode_utf16(&mut units[used..]).len();
    }
    send(&units[..used])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unicode_at_every_byte_boundary() {
        let text = "hello中文🚀e\u{301}字\n";
        for width in 1..=text.len() {
            let mut decoder = Decoder::default();
            let mut output = String::new();
            for part in text.as_bytes().chunks(width) {
                decoder
                    .push(part, |s| {
                        output.push_str(s);
                        Ok(())
                    })
                    .unwrap();
                assert!(decoder.tail.len() <= 3);
            }
            assert!(decoder.tail.is_empty());
            assert_eq!(output, text);
        }
    }

    #[test]
    fn invalid_console_bytes_do_not_swallow_following_text() {
        let mut decoder = Decoder::default();
        let mut output = String::new();
        for part in [b"\xff\xe4".as_slice(), b"\n\xf0\x9f", "正常".as_bytes()] {
            decoder
                .push(part, |s| {
                    output.push_str(s);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(output, "��\n�正常");
    }
}
