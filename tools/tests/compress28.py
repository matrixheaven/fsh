"""S241-S244, run via optional28.py with an empty PATH."""

import os
from pathlib import Path
import bz2
import gzip
import lzma
import random


def exercise(run, ref, cases):
    raw = (
        "中文\r\n".encode()
        + bytes(range(256)) * 1024
        + random.Random(28).randbytes(130000)
    )

    def check(n, args=(), data=b"", expected=None, fail=False, folder=None):
        code, out, err = run(n, args, data, **({"folder": folder} if folder else {}))
        if fail:
            assert code and err, (n, args, code, err, out[:80])
            if fail is not True:
                assert code == fail, (n, args, code, err)
        else:
            assert code == 0 and not err, (n, args, code, err)
            if expected is not None:
                assert out == expected, (n, args, len(out), out[:80])
        cases[n] = cases.get(n, 0) + 1
        return out

    for name, alias, cat, suffix, encode, decode in [
        ("xz", "unxz", "xzcat", ".xz", lzma.compress, lzma.decompress),
        (
            "lzma",
            "unlzma",
            "lzcat",
            ".lzma",
            lambda b: lzma.compress(b, format=lzma.FORMAT_ALONE),
            lambda b: lzma.decompress(b, format=lzma.FORMAT_ALONE),
        ),
        ("bzip2", "bunzip2", "bzcat", ".bz2", bz2.compress, bz2.decompress),
        ("gzip", "gunzip", "zcat", ".gz", gzip.compress, gzip.decompress),
    ]:
        for sample in (b"", raw):
            blob = check(name, ["-c"], sample)
            assert decode(blob) == sample
            other = encode(sample)
            check(name, ["-t"], other, b"")
            check(name, ["-dc"], other, sample)
            check(alias, ["-c"], other, sample)
            check(cat, [], other, sample)
            if ref and name in ("bzip2", "gzip"):
                check(name, ["-dc"], blob, sample, folder=ref)
                check(cat, [], check(name, ["-c"], sample, folder=ref), sample)
        rc = 2 if name == "bzip2" else 1
        if name != "lzma":
            check(cat, [], other + encode(b"two"), raw + b"two")
            check(name, ["-t"], other + encode(b"two"), b"")
        else:
            check(cat, [], other + encode(b"two"), fail=1)
            check(cat, [], other + b"x", fail=1)
        if name == "xz":
            check(cat, [], other + b"\0" * 4 + other, raw * 2)
            check(cat, [], other + b"\0", fail=1)
            assert blob.startswith(b"\xfd7zXZ\0")
            for checksum in (lzma.CHECK_CRC32, lzma.CHECK_CRC64, lzma.CHECK_SHA256):
                check(cat, [], lzma.compress(raw, check=checksum), raw)
        if name in ("xz", "lzma"):
            check(name, ["-t", "-M1MiB"], other, fail=1)
            check(name, ["-t", "--memlimit=16MiB"], other, b"")
            check(name, ["-c", "-M", "1KiB"], b"input", fail=1)
            check(name, ["--memlimit=2GiB"], fail=1)
            check(name, ["-9c"], b"input", fail=1)
            assert decode(check(name, ["-0c"], raw)) == raw
            if name == "lzma":
                assert (
                    blob[0] == 0x5D and int.from_bytes(blob[1:5], "little") == 8388608
                )
                check(name, ["-t"], other[:1] + b"\xff" * 4 + other[5:], fail=1)
        if name == "bzip2":
            for level in range(1, 10):
                stream = check(name, [f"-{level}c"], raw)
                assert (
                    stream.startswith(f"BZh{level}".encode())
                    and bz2.decompress(stream) == raw
                )
            check(name, ["-0c"], fail=1)
        for bad in (b"", b"not a stream", other[:-2]):
            check(cat, [], bad, fail=rc)
            check(name, ["-t"], bad, fail=rc)
        if name != "lzma":
            broken = bytearray(other)
            broken[{"xz": -16, "gzip": -8, "bzip2": 10}[name]] ^= 1
            check(cat, [], broken, fail=rc)
            check(name, ["-t"], broken, fail=rc)
            check(cat, [], other + broken, fail=rc)
        if name != "gzip":
            wrong = Path("wrong.dat")
            wrong.write_bytes(other)
            check(alias, [str(wrong)], fail=1)
            assert wrong.read_bytes() == other
            wrong.unlink()
            check(cat, ["-z"], other, fail=1)
        src = Path("中文 文件")
        dst = Path(str(src) + suffix)
        src.write_bytes(raw)
        os.utime(src, (1700000000, 1700000000))
        check(name, ["-k", str(src)], expected=b"")
        assert src.read_bytes() == raw and decode(dst.read_bytes()) == raw
        assert int(dst.stat().st_mtime) == 1700000000
        check(cat, [str(dst), str(dst)], expected=raw * 2)
        check(name, ["-t", str(dst)], expected=b"")
        if name != "gzip":
            check(name, [str(dst)], fail=1)
            assert not Path(str(dst) + suffix).exists()
        old = dst.read_bytes()
        check(name, [str(src)], fail=True)
        assert dst.read_bytes() == old and src.read_bytes() == raw
        dst.write_bytes(other[:-2])
        check(alias, ["-f", str(dst)], fail=rc)
        assert src.read_bytes() == raw and dst.read_bytes() == other[:-2]
        dst.unlink()
        os.link(src, dst)
        check(name, ["-f", str(src)], fail=True)
        assert dst.samefile(src) and src.read_bytes() == raw
        dst.unlink()
        try:
            dst.symlink_to("absent")
        except OSError as e:
            if getattr(e, "winerror", None) != 1314:
                raise
            print(name, "file symlink unavailable: 1314")
        else:
            check(name, ["-f", str(src)], fail=True)
            assert dst.is_symlink() and not Path("absent").exists()
            dst.unlink()
        if name != "gzip":
            protected = Path("linked")
            protected.write_bytes(b"protected")
            os.link(protected, dst)
            check(name, ["-f", str(src)], fail=1)
            assert dst.samefile(protected) and dst.read_bytes() == b"protected"
            protected.unlink()
            dst.unlink()
        dst.write_bytes(b"old")
        check(name, ["-f", str(src)], expected=b"")
        assert not src.exists() and decode(dst.read_bytes()) == raw
        check(alias, [str(dst)], expected=b"")
        assert src.read_bytes() == raw and not dst.exists()
        src.unlink()
        assert not list(Path.cwd().glob(".fsh-*"))
