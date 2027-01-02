"""Read-only Windows snapshots and real pager interaction (S233-S236)."""

import ctypes as c
from datetime import datetime
import os
from pathlib import Path
import statistics
import subprocess as sp
import sys
import tempfile
import time

from conpty import Console

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"
K = c.windll.kernel32
ENV = {
    k: v
    for k, v in os.environ.items()
    if k.upper() in {"SYSTEMROOT", "WINDIR", "TEMP", "TMP", "COMSPEC"}
}
ENV.update(PATH="", LC_ALL="C", LESSHISTFILE="-")


def run(name, *args, rc=0, data=b""):
    p = sp.run(
        [BIN / (name + ".exe"), *map(str, args)],
        env=ENV,
        input=data,
        capture_output=True,
        timeout=6,
    )
    assert p.returncode == rc, (name, p.returncode, p.stderr[:200])
    if rc == 0:
        assert not p.stderr, (name, p.stderr[:200])
    return p.stdout


def processes():
    marker = "测试 child"
    start = time.time()
    child = sp.Popen(
        [sys.executable, "-c", "import time; time.sleep(20)", marker], env=ENV
    )
    try:
        row = (
            run(
                "ps",
                "--ppid",
                os.getpid(),
                "-p",
                child.pid,
                "--no-headers",
                "-o",
                "pid,ppid,start,comm,args",
            )
            .decode()
            .strip()
            .split("\t")
        )
        assert (
            row[:2] == [str(child.pid), str(os.getpid())]
            and row[3].lower() == Path(sys.executable).name.lower()
        )
        assert (
            start - 1
            <= datetime.fromisoformat(row[2].replace("Z", "+00:00")).timestamp()
            <= time.time()
        )
        assert marker in row[4]
        assert not run("ps", "-p", child.pid, "--ppid", "0", "--no-headers", rc=1)
        assert (
            run("ps", "-p0", "-o", "pid,start,args", "--no-headers").strip()
            == b"0\t?\t?"
        )
    finally:
        child.terminate()
        child.wait()
    assert not run("ps", "--no-headers", "-p", child.pid, rc=1)
    for _ in range(8):
        with sp.Popen([sys.executable, "-S", "-c", "pass"], env=ENV) as p:
            q = sp.run(
                [BIN / "ps.exe", "-p", str(p.pid), "-f", "--no-headers"],
                env=ENV,
                capture_output=True,
                timeout=4,
            )
            assert q.returncode in (0, 1) and not q.stderr
            assert (
                q.stdout.startswith(str(p.pid).encode() + b"\t")
                if not q.returncode
                else not q.stdout
            )
    print("ps parent, child, UTC, protected PID and exit races passed")


def disks(tmp):
    sample = tmp / "有 空格"
    sample.touch()

    def query(path):
        line = run("df", "-b", "--", path).decode().splitlines()[1].split("\t")
        size, used, avail, free = map(int, line[:4])
        assert size == used + avail
        values = [c.c_uint64() for _ in range(3)]
        assert K.GetDiskFreeSpaceExW(line[5], *[c.byref(x) for x in values])
        a, b, f = [x.value for x in values]
        assert (
            size == b and abs(a - avail) < 128 * 2**20 and abs(f - free) < 128 * 2**20
        )
        return line[5].casefold()

    assert query(tmp.drive) == query(sample) == query(tmp)
    assert query(tmp.anchor) == tmp.anchor.casefold()
    # A mounted folder or share can be supplied without creating or modifying it.
    for key in ["FSH_TEST_MOUNT", "FSH_TEST_REMOVABLE", "FSH_TEST_UNC"]:
        if os.getenv(key):
            query(os.environ[key])
        else:
            print("not supplied:", key)
    for row in run("df", "-h").decode().splitlines()[1:]:
        assert K.GetDriveTypeW(row.split("\t")[-1]) == 3
    assert not run("df", tmp / "missing", rc=1).splitlines()[1:]
    assert not run("df", r"\\localhost\fsh_missing_28_4a9b", rc=1).splitlines()[1:]
    print("df local drives, files, roots and unavailable UNC passed")


def memory():
    class Info(c.Structure):
        _fields_ = [
            ("cb", c.c_uint32),
            ("pages", c.c_size_t * 10),
            ("counts", c.c_uint32 * 3),
        ]

    def sample():
        a = Info()
        assert K.K32GetPerformanceInfo(c.byref(a), c.sizeof(a))
        page = a.pages[9]
        m = (c.c_size_t * 22)()
        idle = None
        if c.windll.ntdll.NtQuerySystemInformation(80, m, c.sizeof(m), None) == 0:
            idle = (m[0] + m[1]) * page
        return [
            a.pages[3] * page,
            None,
            idle,
            a.pages[4] * page,
            a.pages[0] * page,
            a.pages[1] * page,
        ]

    before = sample()
    result = run("free", "-b").splitlines()[1].split()
    after = sample()
    for i, (lo, hi) in enumerate(zip(before, after)):
        if i == 1:
            continue
        if lo is None or hi is None:
            assert result[i] == b"N/A"
            continue
        tol = 0 if i == 0 else 128 * 2**20
        assert min(lo, hi) - tol <= int(result[i]) <= max(lo, hi) + tol, (
            i,
            result,
            lo,
            hi,
        )
    assert int(result[0]) == int(result[1]) + int(result[3])
    for n, opt in enumerate(["-k", "-m", "-g"], 1):
        assert int(run("free", opt).splitlines()[1].split()[0]) == before[0] >> (10 * n)
    assert b"Total(Human)" in run("free", "-h")
    t = time.monotonic()
    assert (
        len(run("free", "-s", ".05", "-c3").splitlines()) == 4
        and time.monotonic() - t >= 0.09
    )
    for arg in ["-s0", "-sNaN", "-c0", "-c-1"]:
        run("free", arg, rc=1)
    with Console.open([str(BIN / "free.exe"), "-s", "0.1"], Path.cwd(), ENV) as tty:
        tty.expect(rb"Available")
        tty.keys(b"\x03")
        assert tty.exit_code() in (130, 0xC000013A)
    print("free simultaneous page counts, units, sampling and Ctrl+C passed")


def host(mode):
    def state():
        K.GetStdHandle.restype = c.c_void_p

        def flags(n):
            value = c.c_uint32()
            assert K.GetConsoleMode(c.c_void_p(K.GetStdHandle(n)), c.byref(value))
            return value.value

        return (flags(-10), flags(-11), K.GetConsoleCP(), K.GetConsoleOutputCP())

    before = state()
    cmd = [BIN / "less.exe"]
    path = Path("阅读 test.txt")
    if mode == "shell":
        sp.run(
            [BIN.parent / "fsh.exe", "-c", "cat '阅读 test.txt' | less"],
            env=dict(os.environ, PATH=str(BIN)),
            check=True,
        )
    elif mode == "pipe":
        sp.run(cmd, input=path.read_bytes(), check=True)
    else:
        sp.run(cmd + [path], check=True)
    assert state() == before, (before, state())
    print("MODES_OK", flush=True)


def pager(tmp):
    raw = "中文\r\n".encode() + b"\x00\x1a\xff\n"
    assert run("less", data=raw) == raw
    path = tmp / "阅读 test.txt"
    path.write_bytes("".join(f"ROW{i:04d} 中文测试\n" for i in range(10000)).encode())
    assert run("less", path) == path.read_bytes()
    for mode in ["file", "pipe", "shell"]:
        cmd = [sys.executable, "-B", str(Path(__file__).resolve()), mode]
        with Console.open(cmd, tmp, ENV, columns=40, rows=9) as tty:
            try:
                tty.expect("ROW0007 中文测试".encode(), plain=True)
                tty.keys(b" ")
                tty.expect(b"ROW0015")
                tty.keys(b"b")
                tty.expect(b"ROW0000")
                tty.keys(b"/ROW0280\r")
                tty.expect(b"ROW0287")
                tty.resize(14, 10)
                time.sleep(0.2)
                tty.keys(b"g\x0c")
                tty.expect(b"ROW0000")
                # With 8 ASCII cells and 4 CJK characters, each line takes
                # two rows at width 14. ConPTY can repaint the boundary glyph.
                tty.expect("ROW0004 中文测".encode(), plain=True)
                tty.keys(b" ")
                tty.expect(b"ROW0008")
                tty.discard_consumed()
                tty.resize(50, 12)
                time.sleep(0.2)
                tty.keys(b"g\x0c")
                tty.expect("ROW0010 中文测试".encode(), plain=True)
                tty.keys(b"q")
                tty.expect(b"MODES_OK")
                assert tty.exit_code() == 0
            except Exception:
                print(tty.raw_output()[-600:])
                raise
    print(
        "less file + pipe, paging, search, resize, UTF-8, console modes and binary passthrough passed"
    )


def bench():
    class Counters(c.Structure):
        _fields_ = [
            ("cb", c.c_uint32),
            ("faults", c.c_uint32),
            ("peak", c.c_size_t),
            ("rest", c.c_size_t * 7),
        ]

    def measure(label, argv):
        times = []
        peaks = []
        for _ in range(11):
            t = time.perf_counter()
            with sp.Popen(argv, stdout=sp.DEVNULL, stdin=sp.DEVNULL, env=ENV) as p:
                assert p.wait(timeout=5) == 0
                times.append((time.perf_counter() - t) * 1000)
                mem = Counters()
                assert K.K32GetProcessMemoryInfo(
                    c.c_void_p(int(p._handle)), c.byref(mem), c.sizeof(mem)
                )
                peaks.append(mem.peak)
        print(
            label,
            round(statistics.median(times), 2),
            "ms",
            statistics.median(peaks),
            "peak bytes",
        )

    for label, args in [
        ("ps filtered", ["-f", "-p", str(os.getpid())]),
        ("ps full", ["-f"]),
        ("df", []),
        ("free", []),
        ("less", ["--version"]),
    ]:
        measure(label, [BIN / (label.split()[0] + ".exe"), *args])
    if ref := os.getenv("FSH_TEST_SYSINFO"):
        measure("sysinfo filtered", [ref, str(os.getpid())])
        measure("sysinfo full", [ref])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    if len(sys.argv) > 1:
        host(sys.argv[1])
    else:
        with tempfile.TemporaryDirectory(prefix="fsh 系统 ") as td:
            tmp = Path(td)
            ENV.update(HOME=td, USERPROFILE=td)
            for name in ["ps", "df", "free"]:
                run(name, "--unknown", rc=1)
            processes()
            disks(tmp)
            memory()
            pager(tmp)
            bench()
