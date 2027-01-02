"""S249–252. Supply official zstd.exe, lz4.exe and brotli.exe paths."""

import lzma
import os
from pathlib import Path
import random
import statistics
import subprocess as sp
import sys
import tempfile

from gzip28 import run as measure

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"
TAR = Path(os.environ["SystemRoot"]) / "System32/tar.exe"
ENV = dict(os.environ, LC_ALL="C", PATH="")


def run(exe, *args, data=b"", bad=False):
    p = sp.run([exe, *args], input=data, capture_output=True, env=ENV, timeout=60)
    assert bool(p.returncode) == bad, (exe, args, p.returncode, p.stderr[:300])
    return p.stdout


def snapshot(d):
    return {
        p.relative_to(d): None if p.is_dir() else p.read_bytes() for p in d.rglob("*")
    }


def exercise(refs):
    src = Path("source")
    (src / "中文 目录" / "empty").mkdir(parents=True)
    samples = {
        "html": b"<html><p>streaming test</p></html>\r\n" * 4096,
        "json": '{"城市":"武汉","姓名":"张三"}\n'.encode() * 4096,
        "repeat": b"hello\0world\n" * 20000,
        "random": random.Random(251).randbytes(256 * 1024),
    }
    for label, data in samples.items():
        (src / "中文 目录" / label).write_bytes(data)
    ours = BIN / "tar.exe"
    local_tar = run(ours, "-cf", "-", "source")
    system_tar = run(TAR, "-cf", "-", "source")
    for fmt, flag in [("gz", "-czf"), ("xz", "-cJf"), ("bz2", "-cjf"), ("lzma", None)]:
        target = Path("system-" + fmt)
        target.mkdir()
        other = Path("ours-" + fmt)
        if flag:
            stream = run(TAR, flag, "-", "source")
            encoded = run(ours, flag, "-", "source")
        else:
            stream = lzma.compress(system_tar, format=lzma.FORMAT_ALONE)
            stream = run(BIN / "lzcat.exe", data=stream)
            encoded = lzma.decompress(
                run(BIN / "lzma.exe", "-c", data=local_tar), format=lzma.FORMAT_ALONE
            )
        run(ours, "-xf", "-", "-C", other, data=stream)
        run(TAR, "-xf", "-", "-C", target, data=encoded)
        assert (
            snapshot(src) == snapshot(target / "source") == snapshot(other / "source")
        )
    print("gzip/xz/bzip2/LZMA tar snapshots passed")
    for n, ref in zip(["zstd", "lz4", "brotli"], refs, strict=True):
        exe = BIN / (n + ".exe")
        assert not exe.samefile(ref)
        enc = ["-q", "5", "-c"] if n == "brotli" else ["-c"]
        for label, data in [("empty", b""), *samples.items()]:
            assert run(ref, "-dc", data=run(exe, *enc, data=data)) == data
            assert run(exe, "-dc", data=run(ref, *enc, data=data)) == data
            measurements = [measure(exe, enc, data) for _ in range(3)]
            print(
                n,
                label,
                len(data),
                len(measurements[0][0]),
                round(statistics.median(x[1] for x in measurements), 2),
                max(x[2] for x in measurements),
            )
        dest = Path("ref-" + n)
        dest.mkdir()
        if n == "zstd":
            run(TAR, "--zstd", "-cf", "sys.tar.zst", "source")
            run(ours, "-xf", "sys.tar.zst", "-C", "out-" + n)
            run(ours, "-cf", "new.tar.zst", "source")
            run(TAR, "-xf", "new.tar.zst", "-C", dest)
            dictionary = Path("字典")
            data = samples["random"][:32768]
            dictionary.write_bytes(data)
            for encoder, decoder in [(ref, exe), (exe, ref)]:
                blob = run(encoder, "-D", dictionary, "-c", data=data)
                assert len(blob) < 1000
                assert run(decoder, "-D", dictionary, "-dc", data=blob) == data
                run(decoder, "-dc", data=blob, bad=True)
        else:
            packed = run(ref, *enc, data=system_tar)
            run(ours, "-xf", "-", "-C", "out-" + n, data=run(exe, "-dc", data=packed))
            packed = run(exe, *enc, data=local_tar)
            run(TAR, "-xf", "-", "-C", dest, data=run(ref, "-dc", data=packed))
        assert (
            snapshot(src)
            == snapshot(dest / "source")
            == snapshot(Path("out-" + n) / "source")
        )
        if n == "lz4":
            raw = random.Random(250).randbytes(32 << 20)
            for encoder, decoder in [(exe, ref), (ref, exe)]:
                blob, elapsed, peak = measure(encoder, ["-c"], raw)
                unpacked, ms, peak2 = measure(decoder, ["-dc"], blob)
                assert unpacked == raw
                print(encoder, round(elapsed, 2), peak, decoder, round(ms, 2), peak2)
            frame = run(ref, "-BD", "-BX", "-c", data=raw)
            damaged = bytearray(frame)
            damaged[128] ^= 1
            run(exe, "-t", data=damaged, bad=True)
            assert run(exe, "-dc", data=frame) == raw
            run(exe, "-t", data=frame[:-5], bad=True)
        if n == "brotli":
            for level, window in [(0, 10), (11, 24)]:
                data = samples["json"]
                opts = ["-q", str(level), "-w", str(window), "-c"]
                blob, ms, peak = measure(exe, opts, data)
                assert run(ref, "-dc", data=blob) == data
                assert run(exe, "-dc", data=run(ref, *opts, data=data)) == data
                print("Brotli JSON", level, window, len(blob), round(ms, 2), peak)
        print(n, "upstream round trips and directory snapshots passed", flush=True)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 4:
        raise SystemExit(__doc__)
    refs = [Path(p).resolve(strict=True) for p in sys.argv[1:]]
    initial = Path.cwd()
    with tempfile.TemporaryDirectory(prefix="更多压缩 ") as tmp:
        try:
            os.chdir(tmp)
            exercise(refs)
        finally:
            os.chdir(initial)
