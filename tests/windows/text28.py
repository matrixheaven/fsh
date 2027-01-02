"""S237-S240. Real ConPTY and Windows NLS comparisons, optional local timing."""

import ctypes as c
import os
from pathlib import Path
import statistics
import subprocess as sp
import sys
import tempfile
import time
from conpty import Console

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"
ENV = dict(os.environ, PATH="", LC_ALL="C.UTF-8")


def terminal(d):
    for width, args, src, expected in [
        (
            16,
            ["-t", "-s", ","],
            "\x1b[31m中文\x1b[0m,X\ne\u0301,Y\n",
            "中文  X\r\ne\u0301     Y",
        ),
        (10, [], "abc\ndef\nghi\n", "abc\r\ndef\r\nghi"),
        (16, ["-t"], "中文\tX\na\tY\n", "中文  X\r\na     Y"),
    ]:
        source = d / "中文 表"
        source.write_bytes(src.encode())
        with Console.open(
            [str(BIN / "column.exe"), *args, str(source)], d, ENV, columns=width
        ) as tty:
            tty.expect(expected.encode(), plain=True)
            assert tty.exit_code() == 0
    for n, args in [
        ("column", []),
        ("iconv", []),
        ("file", ["-"]),
        ("xxd", ["-r", "-", "untouched"]),
    ]:
        with Console.open([str(BIN / (n + ".exe")), *args], d, ENV) as tty:
            time.sleep(0.2)
            tty.keys(b"\x03")
            status = tty.exit_code()
            assert status in (130, 0xC000013A), (n, status)
    assert not (d / "untouched").exists()
    print("ConPTY: aligned markers at column 7, narrow layout, Ctrl+C x4")


def nls():
    kernel = c.WinDLL("kernel32", use_last_error=True)
    exe = BIN / "iconv.exe"
    for text in ("中文 123\r\n", "€", "😺"):
        buf = c.create_string_buffer(128)
        used = c.c_int()
        size = kernel.WideCharToMultiByte(
            936, 0x400, text, -1, buf, 128, None, c.byref(used)
        )
        assert size
        p = sp.run(
            [exe, "-t", "GBK"], input=text.encode(), capture_output=True, env=ENV
        )
        assert bool(p.returncode) == bool(used.value)
        if not used.value:
            assert p.stdout == buf.raw[: size - 1], (p.stdout, buf.raw[: size - 1])
            wide = c.create_unicode_buffer(128)
            assert kernel.MultiByteToWideChar(
                936, 8, p.stdout, len(p.stdout), wide, 128
            )
            assert (
                wide.value
                == text
                == sp.check_output(
                    [exe, "-f", "CP936"], input=p.stdout, env=ENV
                ).decode()
            )
    assert not kernel.MultiByteToWideChar(936, 8, b"\x81", 1, None, 0)
    assert sp.run(
        [exe, "-f", "GBK"], input=b"\x81", env=ENV, capture_output=True
    ).returncode
    print("Windows CP936: round trips, euro, dangling lead byte, unrepresentable emoji")


def bench(d, ref):
    # PROCESS_MEMORY_COUNTERS: DWORD, DWORD, eight SIZE_T values.
    class Counters(c.Structure):
        _fields_ = [
            ("cb", c.c_uint32),
            ("faults", c.c_uint32),
            ("peak", c.c_size_t),
            ("rest", c.c_size_t * 7),
        ]

    info = Counters()
    sample = d / "sample"
    sample.write_bytes("中文,abc,42\n".encode() * 16384)
    for n, args in [
        ("column", ["-t", "-s", ","]),
        ("xxd", ["-p"]),
        ("iconv", ["-f", "UTF-8", "-t", "GBK"]),
        ("file", ["-b", "--mime-type"]),
    ]:
        for folder in (BIN, ref):
            path = folder / (n + ".exe")
            ms = []
            mem = []
            for i in range(12):
                start = time.perf_counter()
                with sp.Popen(
                    [path, *args, "sample"], cwd=d, env=ENV, stdout=sp.DEVNULL
                ) as p:
                    assert p.wait(timeout=15) == 0
                    ms.append((time.perf_counter() - start) * 1000)
                    assert c.windll.psapi.GetProcessMemoryInfo(
                        c.c_void_p(int(p._handle)), c.byref(info), c.sizeof(info)
                    )
                    mem.append(info.peak)
            print(
                n,
                "local" if folder == BIN else "reference",
                path.stat().st_size,
                round(statistics.median(ms[1:]), 2),
                int(statistics.median(mem[1:])),
            )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    with tempfile.TemporaryDirectory(prefix="文本 test ") as tmp:
        terminal(Path(tmp))
        nls()
        if len(sys.argv) > 1:
            bench(Path(tmp), Path(sys.argv[1]).resolve())
