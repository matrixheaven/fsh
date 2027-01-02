"""S241-244 and S249-252. Exercise actual Windows cancellation, dangling reparse points and pipes."""

import _winapi
import statistics
import sys
import lzma
import bz2
import gzip
from gzip28 import run
import os
from pathlib import Path
import random
import subprocess as sp
import tempfile
import time
from conpty import Console

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"
ENV = dict(os.environ, PATH="", LC_ALL="C")


def exercise(d):
    src = d / "中文 stream"
    data = random.Random(244).randbytes(8 * 1024 * 1024)
    src.write_bytes(data)
    for n, suffix, cat in [
        ("xz", ".xz", "xzcat"),
        ("lzma", ".lzma", "lzcat"),
        ("bzip2", ".bz2", "bzcat"),
        ("gzip", ".gz", "zcat"),
        ("zstd", ".zst", "zstdcat"),
        ("lz4", ".lz4", "lz4"),
        ("brotli", ".br", "brotli"),
    ]:
        exe = str(BIN / (n + ".exe"))
        dst = d / (src.name + suffix)
        gone = d / "missing"
        gone.mkdir()
        _winapi.CreateJunction(str(gone), str(dst))
        gone.rmdir()
        try:
            p = sp.run(
                [exe, "-f", str(src)], cwd=d, env=ENV, capture_output=True, timeout=10
            )
            assert (
                p.returncode and p.stderr and dst.is_junction() and not gone.exists()
            ), (n, p)
        finally:
            dst.rmdir()
        dst.write_bytes(b"old")
        with Console.open([exe, "-f", str(src)], d, ENV) as tty:
            deadline = time.monotonic() + 5
            while not list(d.glob(".fsh-*")) and time.monotonic() < deadline:
                time.sleep(0.002)
            assert list(d.glob(".fsh-*")), n
            tty.keys(b"\x03")
            rc = tty.exit_code()
            assert rc in (130, 0xC000013A), (n, rc, tty.raw_output()[-100:])
        for _ in range(100):
            if not list(d.glob(".fsh-*")):
                break
            time.sleep(0.01)
        assert (
            src.read_bytes() == data
            and dst.read_bytes() == b"old"
            and not list(d.glob(".fsh-*"))
        ), (n, list(d.iterdir()), src.stat().st_size, dst.stat().st_size)
        dst.unlink()
        encode = "-k" if n == "lz4" else "-1k"
        flags = ["-dc"] if cat == n else []
        sp.run([exe, encode, str(src)], env=ENV, check=True, timeout=90)
        with sp.Popen(
            [BIN / (cat + ".exe"), *flags, dst], stdout=sp.PIPE, stderr=sp.PIPE, env=ENV
        ) as p:
            assert p.stdout.read(4096) == data[:4096]
            p.stdout.close()
            assert p.wait(timeout=10) == 141 and p.stderr.read(), (n, p.returncode)
        assert sp.check_output([BIN / (cat + ".exe"), *flags, dst], env=ENV, timeout=30) == data
        print(
            n,
            len(data),
            dst.stat().st_size,
            "junction, Ctrl+C, early pipe close, complete decode OK",
        )
        dst.unlink()


def sample():
    data = "中文,abc,42\n".encode() * 16384
    for n, fmt, decode in [
        ("xz", lzma.FORMAT_XZ, lzma.decompress),
        ("lzma", lzma.FORMAT_ALONE, lzma.decompress),
        ("bzip2", None, bz2.decompress),
        ("gzip", None, gzip.decompress),
    ]:
        if fmt is not None:
            ref = lzma.compress(data, format=fmt, preset=1)
        elif n == "bzip2":
            ref = bz2.compress(data, compresslevel=1)
        else:
            ref = gzip.compress(data, compresslevel=1)
        for args, raw in [(["-1c"], data), (["-dc"], ref)]:
            results = [run(BIN / (n + ".exe"), args, raw) for _ in range(4)]
            for blob, _, _ in results:
                assert (decode(blob) if raw is data else blob) == data
            print(
                n,
                args,
                len(blob),
                round(statistics.median(t for _, t, _ in results[1:]), 2),
                statistics.median(m for _, _, m in results[1:]),
            )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    with tempfile.TemporaryDirectory(prefix="fsh 压缩 ") as td:
        exercise(Path(td))
    if "--bench" in sys.argv:
        sample()
