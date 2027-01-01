"""Offline Windows project regressions for S201-S208. See README.md."""

from __future__ import annotations

import argparse
import base64
import ctypes as c
import getpass
import hashlib
import os
import platform
import random
import shutil
import socket
import subprocess as sp
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def wait_until(predicate, seconds=6):
    deadline = time.monotonic() + seconds
    while not predicate():
        if time.monotonic() >= deadline:
            raise TimeoutError(predicate)
        time.sleep(0.015)


def thread_count(pid):
    class Process(c.Structure):
        _fields_ = [
            ("size", c.c_ulong),
            ("usage", c.c_ulong),
            ("pid", c.c_ulong),
            ("heap", c.c_size_t),
            ("module", c.c_ulong),
            ("threads", c.c_ulong),
            ("parent", c.c_ulong),
            ("priority", c.c_long),
            ("flags", c.c_ulong),
            ("name", c.c_wchar * 260),
        ]

    kernel = c.windll.kernel32
    kernel.CreateToolhelp32Snapshot.restype = c.c_void_p
    snapshot = c.c_void_p(kernel.CreateToolhelp32Snapshot(2, 0))
    row = Process()
    row.size = c.sizeof(row)
    try:
        more = kernel.Process32FirstW(snapshot, c.byref(row))
        while more:
            if row.pid == pid:
                return row.threads
            more = kernel.Process32NextW(snapshot, c.byref(row))
        return 0
    finally:
        kernel.CloseHandle(snapshot)


def peak_ws(process):
    # PROCESS_MEMORY_COUNTERS.PeakWorkingSetSize
    class Counters(c.Structure):
        _fields_ = [
            ("size", c.c_ulong),
            ("page_faults", c.c_ulong),
            ("peak_working_set", c.c_size_t),
            ("other_fields", c.c_size_t * 7),
        ]

    counters = Counters()
    counters.size = c.sizeof(counters)
    if not c.windll.psapi.GetProcessMemoryInfo(
        c.c_void_p(int(process._handle)), c.byref(counters), c.sizeof(counters)
    ):
        raise c.WinError()
    return counters.peak_working_set


class Workflows(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.install = tempfile.TemporaryDirectory(prefix="fsh 工具 ")
        cls.addClassCleanup(cls.install.cleanup)
        base = Path(cls.install.name)
        cls.shell = base / "fsh.exe"
        shutil.copy2(args.shell, cls.shell)
        cls.bin = base / "bin"
        cls.bin.mkdir()
        image = cls.bin / "fsh-tools.exe"
        shutil.copy2(args.image, image)
        for path in [cls.shell, image]:
            print(path.name, "sha256", hashlib.sha256(path.read_bytes()).hexdigest(), flush=True)
        for name in (ROOT / "tools.txt").read_text("utf8").split():
            (cls.bin / (name + ".exe")).hardlink_to(image)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="project 中文 ")
        self.addCleanup(tmp.cleanup)
        self.cwd = Path(tmp.name)
        self.env = {
            k: os.environ[k]
            for k in ("SystemRoot", "WINDIR", "PATHEXT", "COMSPEC", "COMPUTERNAME", "USERNAME")
            if k in os.environ
        }
        self.env.update(
            PATH=str(self.bin),
            LC_ALL="C.UTF-8",
            TZ="UTC",
            HOME=tmp.name,
            USERPROFILE=tmp.name,
            TEMP=tmp.name,
            TMP=tmp.name,
        )

    def command(self, spec):
        name, *argv = spec.split() if isinstance(spec, str) else spec
        program = self.shell if name == "fsh" else self.bin / (name + ".exe")
        return [str(program), *argv]

    def invoke(self, spec, data=b"", rc=0, **env):
        p = sp.run(
            self.command(spec),
            check=False,
            input=data,
            cwd=self.cwd,
            env=dict(self.env, **env),
            timeout=15,
            capture_output=True,
        )
        self.assertEqual(p.returncode, rc, (spec, p.stdout[:64], p.stderr[:300]))
        if rc == 0:
            self.assertEqual(p.stderr, b"", spec)
        return p.stdout

    def start(self, spec, **options):
        p = sp.Popen(self.command(spec), cwd=self.cwd, env=self.env, **options)

        def cleanup():
            if p.poll() is None:
                p.kill()
            p.wait(timeout=5)
            for stream in (p.stdin, p.stdout, p.stderr):
                if stream:
                    stream.close()

        self.addCleanup(cleanup)
        return p

    def test_s201_spill(self):
        directory = self.cwd / "runs"
        directory.mkdir()
        randomizer = random.Random(201)
        lines = [f"{randomizer.randrange(60)},{n}".encode() for n in range(9000)]
        expected = sorted(lines, key=lambda line: int(line.split(b",")[0]))
        for sep, z in [(b"\0", "-z"), (b"\n", "")]:
            data = sep.join(lines)
            options = f"sort {z} -s -t, -k1,1n --buffer-size=32K --temporary-directory=runs"
            self.assertEqual(self.invoke(options, data), sep.join(expected) + sep)
            self.assertEqual(
                self.invoke(options + " -u", data),
                sep.join(
                    [
                        row
                        for i, row in enumerate(expected)
                        if not i or row.split(b",")[0] != expected[i - 1].split(b",")[0]
                    ]
                )
                + sep,
            )
            self.assertEqual(list(directory.iterdir()), [])
        for name, rows in [("a", b"1\n3\n"), ("b", b"2\n4")]:
            (self.cwd / name).write_bytes(rows)
        self.assertEqual(self.invoke("sort -m -S1b -Truns a b"), b"1\n2\n3\n4\n")
        self.assertEqual(
            self.invoke("sort -sn -S1b", b"1,5\n1,2\n", LC_ALL="de_DE.UTF-8"), b"1,2\n1,5\n"
        )
        self.invoke("sort -cS1K", b"b\na", 1)
        self.invoke("sort -S1b -T missing -o a b", rc=2)
        self.assertEqual((self.cwd / "a").read_bytes(), b"1\n3\n")
        for option in [
            "--parallel=0",
            "--parallel=-1",
            "--parallelize=1",
            "--buffer-size=100%",
            "-S0",
            "-T",
        ]:
            self.invoke("sort " + option, rc=2)
        self.assertEqual(self.invoke("sort --files0-from=-"), b"")

    def test_s201_resources(self):
        directory = self.cwd / "runs"
        directory.mkdir()
        data = b"".join(f"{n * 214013 % 1000000:06}\n".encode() for n in range(500000))
        (self.cwd / "input").write_bytes(data)
        expected = b"".join(sorted(data.splitlines(keepends=True)))
        for option in ["--parallel=1", "--parallel=2", "--parallel=8", "-S1M -Truns"]:
            with (self.cwd / "output").open("wb") as dest:
                p = self.start("sort " + option + " input", stdout=dest)
                threads = 0
                observed = False
                deadline = time.monotonic() + 30
                while p.poll() is None and time.monotonic() < deadline:
                    threads = max(threads, thread_count(p.pid))
                    observed |= any(directory.iterdir())
                    time.sleep(0.002)
                self.assertEqual(p.wait(timeout=3), 0)
                print(option, "threads", threads, "peak WS", peak_ws(p), "spill", observed, flush=True)
                self.assertEqual(observed, option.startswith("-S"))
                self.assertEqual(list(directory.iterdir()), [])
            self.assertTrue((self.cwd / "output").read_bytes() == expected)
        p = self.start("sort -S128K -Truns input", stdout=sp.DEVNULL)
        wait_until(lambda: any(directory.iterdir()))
        p.kill()
        p.wait(timeout=5)
        wait_until(lambda: not any(directory.iterdir()))

    def test_s202_fields(self):
        source = "中文\te\u0301\r\n中a".encode()
        bad = b"\xffa\r\n\xffb"
        for locale in ["C", "C.UTF-8"]:

            def pipe(spec, b=source, rc=0, locale=locale):
                return self.invoke(spec, b, rc, LC_ALL=locale)

            utf = locale != "C"
            self.assertEqual(pipe("cut -b1"), b"\xe4\n" * 2)
            self.assertEqual(pipe("cut -c1"), ("中\n".encode() if utf else b"\xe4\n") * 2)
            self.assertEqual(pipe("uniq -w1"), source.split(b"\n")[0] + b"\n")
            self.assertEqual(pipe("tr a-z A-Z"), source.upper())
            self.assertEqual(pipe("wc -cmwL").split(), [b"3", b"9" if utf else b"16", b"16", b"9"])
            self.assertEqual(pipe("expand -t4"), source.replace(b"\t", b" " * (4 if utf else 2)))
            self.assertEqual(pipe("rev"), "e\u0301\t文中\r\na中".encode())
            self.assertEqual(pipe("fold -bw2", "中a".encode()), b"\xe4\xb8\n\xada")
            self.assertEqual(
                pipe("fold -w2", "中a".encode()), "中\na".encode() if utf else b"\xe4\xb8\n\xada"
            )
            self.assertEqual(pipe("cut -c1", bad), b"\xff\n" * 2)
            self.assertEqual(pipe("uniq -w1", bad), b"\xffa\r\n")
            self.assertEqual(pipe("tr a-z A-Z", bad), bad.upper())
            self.assertEqual(pipe("wc -m", bad).strip(), b"4" if utf else b"6")
            for cmd in ["fold -w2", "expand -t4"]:
                self.assertEqual(pipe(cmd, bad), bad)
            pipe("rev", bad, 1)
            self.assertEqual(pipe("wc -w", "a b 中文\nxyz".encode()).strip(), b"4")
        self.assertEqual(self.invoke("fold -w1", "e\u0301X".encode()), "e\u0301\nX".encode())
        prefix = b"x" * (128 * 1024 - 1)
        self.assertTrue(self.invoke("expand -t4", prefix + "中\t".encode()) == prefix + "中   ".encode())

    def test_s202_total(self):
        for name, content in [("a", b"123 456 789\n" * 3), ("b", b"x\n"), ("list", b"a\0b\0")]:
            (self.cwd / name).write_bytes(content)
        self.assertEqual(self.invoke("wc -w --files0-from=-", b"a\0b\0"), b"9 a\n1 b\n10 total\n")
        self.assertEqual(self.invoke("wc -w --files0-from=list"), b" 9 a\n 1 b\n10 total\n")
        outputs = [self.invoke("wc --total=only -w a b"), self.invoke("wc --total=only a b")]
        self.assertEqual(outputs, [b"10\n", b"4 10 38\n"])
        if not args.wc:
            self.skipTest("pass --wc <independent executable supporting --total=only>")
        for flags, expected in zip([["-w"], []], outputs):
            ref = sp.run(
                [args.wc, "--total=only", *flags, "a", "b"],
                cwd=self.cwd,
                env=self.env,
                capture_output=True,
                timeout=5,
                check=True,
            )
            self.assertEqual(ref.stdout, expected)

    def test_s203_streams(self):
        first = b"x" * (2**20) + b"\0y\n"
        second = b"z" * 4096 + b"\0\n"
        raw = first + second
        (self.cwd / "source").write_bytes(raw)
        self.assertTrue(self.invoke("head -z -n1", raw) == first[:-2])
        self.assertTrue(self.invoke("tail -z -n1", raw) == b"\n")
        for cmd, expected in [
            ("cat source", raw),
            ("head -n1 source", first),
            ("tail -n1 source", second),
            ("tac source", second + first),
            ("paste source", raw),
            ("nl -ba -w1 source", b"1\t" + first + b"2\t" + second),
        ]:
            p = self.start(cmd, stdout=sp.PIPE)
            # Let the producer fill its pipe before consuming in short reads.
            time.sleep(0.02)
            got = bytearray()
            while part := p.stdout.read(4093):
                got.extend(part)
                time.sleep(0.0002)
            self.assertEqual(p.wait(timeout=5), 0)
            self.assertTrue(got == expected, cmd)
            print(cmd, "peak WS", peak_ws(p), flush=True)
        p = self.start("split -b 100K source part", stdout=sp.PIPE)
        self.assertEqual(p.communicate(timeout=5)[0], b"")
        self.assertEqual(p.returncode, 0)
        print("split", "peak WS", peak_ws(p), flush=True)
        self.assertTrue(b"".join(p.read_bytes() for p in sorted(self.cwd.glob("part*"))) == raw)
        src = self.cwd / "source"
        for flag, code in [("-p", 0), ("", 141)]:
            with src.open("rb") as inp:
                p = self.start(f"tee {flag} copied", stdin=inp, stdout=sp.PIPE)
                p.stdout.read(1)
                p.stdout.close()
                self.assertEqual(p.wait(timeout=5), code)
                if flag:
                    self.assertTrue((self.cwd / "copied").read_bytes() == raw)
                print("tee", flag, "peak WS", peak_ws(p), flush=True)

    def test_s203_follow(self):
        for option in ["-f", "-F"]:
            log = self.cwd / ("fd" if option == "-f" else "name")
            log.write_bytes(b"original\n")
            out = self.cwd / ("out" + option)
            with out.open("wb") as writer:
                p = self.start(
                    f"tail {option} --sleep-interval=0.03 {log.name}", stdout=writer, stderr=sp.PIPE
                )

                def expect(want, out=out):
                    wait_until(lambda: out.read_bytes() == want)

                expect(b"original\n")
                log.write_bytes(b"x\n")
                expect(b"original\nx\n")
                old = log.rename(log.with_suffix(".old"))
                log.write_bytes(b"replaced\n")
                if option == "-F":
                    expect(b"original\nx\nreplaced\n")
                    log.unlink()
                    time.sleep(0.16)
                    log.write_bytes(b"new\n")
                    expect(b"original\nx\nreplaced\nnew\n")
                else:
                    with old.open("ab") as handle:
                        handle.write(b"same\n")
                    expect(b"original\nx\nsame\n")
                p.kill()
                p.wait(timeout=5)

    def test_s204_compare(self):
        left, right = b"a\nb\nc\n", b"a\nb\nd\n"
        for file, data in [("a", left), ("b", right), ("bad", b"d\nc\nb\na\n")]:
            (self.cwd / file).write_bytes(data)
        self.invoke("cmp a a")
        self.invoke("cmp -s a b", rc=1)
        self.invoke("cmp a missing", rc=2)
        self.assertEqual(self.invoke("comm -12 a b"), b"a\nb\n")
        self.assertEqual(self.invoke("join -o 0,1.1,2.1 a b"), b"a a a\nb b b\n")
        for cmd in ["join", "comm"]:
            self.invoke(cmd + " --check-order bad b", rc=1)
        self.invoke("diff a a")
        self.invoke("diff a missing", rc=2)
        patch = self.invoke("diff -u a b", rc=1).splitlines(keepends=True)
        self.assertEqual(patch[2], b"@@ -1,3 +1,3 @@\n")
        for prefix, content in [(b"-", left), (b"+", right)]:
            self.assertEqual(
                b"".join(row[1:] for row in patch[3:] if row[:1] in (prefix, b" ")), content
            )

    def test_s204_bytes_and_generation(self):
        raw = bytes(range(256))
        (self.cwd / "raw").write_bytes(raw)
        self.assertEqual(self.invoke("base64 -w0", raw), base64.b64encode(raw))
        self.assertEqual(self.invoke("base64 -d", base64.b64encode(raw)), raw)
        self.invoke("base64 -d", b"!???", 1)
        for cmd in ["md5sum", "sha256sum"]:
            digest = hashlib.new(cmd.removesuffix("sum"), raw).hexdigest().encode()
            listing = self.invoke(cmd + " raw")
            self.assertEqual(listing.split(), [digest, b"*raw"])
            self.assertIn(b"OK", self.invoke(cmd + " -c", listing))
            self.assertIn(
                b"FAILED", self.invoke(cmd + " -c", listing.replace(digest, b"0" * len(digest)), 1)
            )
            self.invoke(cmd + " -c --strict", listing + b"oops\n", 1)
        for order, expected in [("big", b"1234"), ("little", b"3412")]:
            self.assertEqual(self.invoke("od -An -tx2 --endian=" + order, b"\x12\x34").strip(), expected)
        self.assertEqual(self.invoke("seq -w 8 10"), b"08\n09\n10\n")
        self.invoke("seq 1 0 2", rc=1)
        self.assertEqual(self.invoke("expr 6 * 7"), b"42\n")
        self.invoke("expr 1 / 0", rc=2)
        values = list(map(int, self.invoke("shuf -n 10 -i 3-25").split()))
        self.assertEqual(len(set(values)), 10)
        self.assertTrue(all(3 <= n <= 25 for n in values))
        p = self.start("yes hello", stdout=sp.PIPE)
        self.assertEqual(p.stdout.readline(), b"hello\n")
        p.stdout.close()
        self.assertEqual(p.wait(timeout=5), 141)

    def test_s205_metadata(self):
        sub = self.cwd / "sub"
        sub.mkdir()
        file = sub / "data"
        file.write_bytes(b"content")
        (sub / "alias").hardlink_to(file)
        os.utime(file, (1700000000, 1700000000))
        os.utime(sub, (1600000000, 1600000000))
        ids = self.invoke("ls -i sub").splitlines()
        self.assertEqual([row.split()[0] for row in ids], [str(file.stat().st_ino).encode()] * 2)
        self.assertEqual(self.invoke("ls --inode -d sub").split()[0], str(sub.stat().st_ino).encode())
        self.assertEqual(self.invoke("ls -lh sub/data").split()[1:5], [b"2", b"?", b"?", b"7"])
        props = self.invoke("stat -c %i:%h:%U:%G:%a sub/data").strip().split(b":")
        self.assertEqual(props[:2], [str(file.stat().st_ino).encode(), b"2"])
        self.assertTrue(all(props[2:4]))
        self.assertEqual(props[-1], b"666")
        self.invoke(["fsh", "-c", "test -f sub/data && test sub/data -ef sub/alias"])
        self.invoke(["fsh", "-c", 'test ! -x sub/data && test -x "$1"', "sh", str(self.bin / "ls.exe")])
        self.assertEqual(self.invoke("du --time -bs sub"), b"7\t2023-11-14 22:13\tsub\n")
        self.assertEqual(self.invoke("du --time=mtime -bls sub"), b"14\t2023-11-14 22:13\tsub\n")
        for color in ["--color", "--color=always"]:
            self.assertIn(b"\x1b[", self.invoke(f"ls {color} -d sub"))
        for color in ["--color=auto", "--color=never"]:
            self.assertEqual(self.invoke(f"ls {color} -d sub"), b"sub\n")
        self.invoke("ls --color=bad sub", rc=2)
        self.invoke("du --time=unsupported sub", rc=1)
        long = sub / ("long" * 40) / ("path" * 40)
        native = Path("\\\\?\\" + str(long))
        native.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, native)
        (native / "marker").write_bytes(b"ok")
        rel = long.relative_to(self.cwd).as_posix()
        self.assertEqual(self.invoke(["ls", rel]), b"marker\n")
        self.assertEqual(self.invoke(["du", "-bs", rel]).split()[0], b"2")

    def test_s205_restricted(self):
        blocked = self.cwd / "blocked"
        blocked.mkdir()
        exe = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
        grant = sp.run([exe, blocked, "/deny", "*S-1-1-0:(RD)"], check=False, capture_output=True)
        if grant.returncode:
            self.skipTest("temporary directory ACL changes unavailable")
        try:
            self.invoke("du blocked", rc=1)
            self.invoke("ls blocked", rc=2)
        finally:
            sp.run([exe, blocked, "/remove:d", "*S-1-1-0"], capture_output=True, check=True)

    def test_s205_sparse(self):
        target = self.cwd / "sparse"
        target.touch()
        exe = Path(os.environ["SystemRoot"]) / "System32/fsutil.exe"
        if sp.run([exe, "sparse", "setflag", target], check=False, capture_output=True).returncode:
            self.skipTest("sparse files unavailable")
        with target.open("r+b") as f:
            f.seek(8 * 1024**2)
            f.write(b"x")
        self.assertEqual(int(self.invoke("du -b sparse").split()[0]), target.stat().st_size)
        self.assertLess(int(self.invoke("du -B1 sparse").split()[0]), target.stat().st_size)

    def test_s205_unc(self):
        if not args.unc:
            self.skipTest("supply --unc with a trusted share for a read-only check")
        self.assertTrue(args.unc.startswith("\\\\"))
        self.assertTrue(Path(args.unc).is_dir())
        ident = str(Path(args.unc).stat().st_ino).encode()
        self.assertEqual(self.invoke(["ls", "-id", args.unc]).split()[0], ident)
        self.assertEqual(self.invoke(["stat", "-c", "%i:%F", args.unc]).strip(), ident + b":directory")

    def test_s206_convert(self):
        for cmd, ending in [("dos2unix", b"\n"), ("unix2dos", b"\r\n")]:
            source = b"\xef\xbb\xbfhello\r\n" + "你好\nlast".encode()
            expected = b"\xef\xbb\xbfhello" + ending + "你好".encode() + ending + b"last"
            original = self.cwd / "input"
            original.write_bytes(source)
            self.assertEqual(self.invoke(cmd + " --stdout input"), expected)
            output = self.cwd / (cmd + ".new")
            self.invoke(f"{cmd} -n input {output.name}")
            self.assertEqual(output.read_bytes(), expected)
            output.write_bytes(b"keep")
            for options in [
                f"-n input {output.name}",
                "-n input input",
                "--stdout -n input new",
                "-n input",
                "input",
            ]:
                self.invoke(cmd + " " + options, rc=1)
            self.assertEqual(output.read_bytes(), b"keep")
            self.assertEqual(original.read_bytes(), source)
            for suffix in [b"\0", b"\xff"]:
                (self.cwd / "bad").write_bytes(source + suffix)
                self.invoke(cmd + " --newfile bad new", rc=1)
                self.assertFalse((self.cwd / "new").exists())
            self.assertFalse(list(self.cwd.glob(".fsh-convert-*")))

    def test_s206_paths(self):
        self.assertEqual(self.invoke("basename -z x/y"), b"y\0")
        self.assertEqual(self.invoke("dirname -z x/y"), b"x\0")
        self.assertEqual(self.invoke("realpath -mz --relative-to=. missing/sub"), b"missing/sub\0")
        self.invoke("realpath -e missing/sub", rc=1)
        self.invoke("readlink -e missing/sub", rc=1)
        self.assertTrue(self.invoke("readlink -mz missing/sub").endswith(b"/missing/sub\0"))
        for unix, windows in [("/c/a:/d/b", r"C:\a;D:\b"), ("//server/share/x", r"\\server\share\x")]:
            flags = ["-p"] if ":" in unix else []
            self.assertEqual(self.invoke(["winpath", *flags, unix]).decode().strip(), windows)
            self.assertEqual(self.invoke(["unixpath", *flags, windows]).decode().strip(), unix)
            self.assertEqual(self.invoke(["cygpath", "-w", *flags, unix]).decode().strip(), windows)
        import _winapi

        loop = self.cwd / "loop"
        _winapi.CreateJunction(str(self.cwd), str(loop))
        try:
            self.assertEqual(self.invoke("realpath -e loop/loop"), self.invoke("realpath -e ."))
            self.invoke("du -L .", rc=1)
        finally:
            loop.rmdir()

    def test_s206_broken_junction(self):
        import _winapi

        target, junction = self.cwd / "dir", self.cwd / "junction"
        target.mkdir()
        _winapi.CreateJunction(str(target), str(junction))
        try:
            self.invoke("touch -h -d @1600000000 junction")
            self.assertEqual(junction.lstat().st_mtime, 1600000000)
            self.assertNotEqual(target.stat().st_mtime, 1600000000)
            target.rmdir()
            self.assertFalse(junction.exists())
            self.invoke("touch -h -d @1700000000 junction")
            self.assertEqual(junction.lstat().st_mtime, 1700000000)
            self.assertFalse(target.exists())
            self.invoke("realpath -e junction", rc=1)
        finally:
            junction.rmdir()

    def test_s206_symlink(self):
        link = self.cwd / "link"
        link.write_bytes(b"keep")
        try:
            (self.cwd / "permission").symlink_to("target")
        except OSError as e:
            if e.winerror != 1314:
                raise
            p = sp.run(
                self.command("ln -sf missing link"),
                check=False,
                cwd=self.cwd,
                env=self.env,
                capture_output=True,
                timeout=3,
            )
            self.assertEqual(p.returncode, 1)
            self.assertIn(b"Developer Mode", p.stderr)
            self.assertEqual(link.read_bytes(), b"keep")
            self.assertFalse(link.is_symlink())
            self.skipTest(
                "WinError 1314 verified with preserved target. Link creation and touch -h untested."
            )
        self.invoke("ln -sf missing link")
        self.assertTrue(link.is_symlink())
        self.assertFalse(link.exists())
        self.assertEqual(self.invoke("readlink -z link"), b"missing\0")
        self.invoke("touch -h -d @1600000000 link")
        self.assertEqual(link.lstat().st_mtime, 1600000000)
        self.assertTrue(link.is_symlink())
        self.assertFalse(os.path.lexists(self.cwd / "missing"))
        self.invoke("realpath -e link", rc=1)
        self.invoke("readlink -e link", rc=1)

        # Check both sides of a live link, then remove its target and repeat.
        source = self.cwd / "source"
        source.write_bytes(b"keep")
        os.utime(source, (1500000000, 1500000000))
        self.invoke("ln -s source live")
        live = self.cwd / "live"
        self.assertTrue(live.is_symlink())
        self.assertTrue(live.samefile(source))
        self.invoke("touch -h -d @1600000000 live")
        self.assertEqual(live.lstat().st_mtime, 1600000000)
        self.assertEqual(source.stat().st_mtime, 1500000000)
        self.assertEqual(source.read_bytes(), b"keep")
        source.unlink()
        self.invoke("touch -h -d @1700000000 live")
        self.assertEqual(live.lstat().st_mtime, 1700000000)
        self.assertEqual(self.invoke("readlink -z live"), b"source\0")
        self.assertFalse(os.path.lexists(source))

        self.invoke("ln -s cycle cycle")
        self.assertTrue((self.cwd / "cycle").is_symlink())
        self.assertEqual(self.invoke("readlink -z cycle"), b"cycle\0")
        self.invoke("realpath -e cycle", rc=1)
        self.invoke("readlink -e cycle", rc=1)

    def test_s207_system(self):
        for stamp, expected in [
            (1710053999, b"2024-03-10 01:59:59 -0500\n"),
            (1710054000, b"2024-03-10 03:00:00 -0400\n"),
        ]:
            self.assertEqual(
                self.invoke(["date", "-d", f"@{stamp}", "+%F %T %z"], TZ="America/New_York"), expected
            )
        self.assertEqual(
            self.invoke("hostname").decode().strip().lower(), socket.gethostname().split(".")[0].lower()
        )
        self.assertEqual(self.invoke("whoami").decode().strip().lower(), getpass.getuser().lower())
        self.assertEqual(self.invoke("whoami", USERNAME="fixture"), b"fixture\n")
        self.assertEqual(
            self.invoke("uname -m").decode().strip(),
            {"AMD64": "x86_64", "ARM64": "aarch64"}.get(platform.machine(), platform.machine()),
        )
        self.assertEqual(int(self.invoke("nproc --all")), os.cpu_count())
        self.assertEqual(self.invoke("nproc", OMP_NUM_THREADS="4", OMP_THREAD_LIMIT="2"), b"2\n")
        self.assertEqual(self.invoke("nproc --ignore=9999"), b"1\n")
        self.assertTrue((self.cwd / self.invoke("mktemp -d dir.XXXXXX").decode().strip()).is_dir())
        self.assertTrue((self.cwd / self.invoke("mktemp file.XXXXXX").decode().strip()).is_file())
        self.invoke("mktemp missing/file.XXXXXX", rc=1)
        start = time.monotonic()
        self.invoke("sleep 0.05")
        self.assertGreaterEqual(time.monotonic() - start, 0.045)
        self.invoke("sleep invalid", rc=1)

    def test_s207_env(self):
        self.assertEqual(self.invoke("env -i NAME=abc"), b"NAME=abc\n")
        self.assertEqual(
            self.invoke(["env", "-i", "NAME=abc", str(self.bin / "printenv.exe"), "NAME"]), b"abc\n"
        )
        self.invoke("env -i NAME=abc printenv NAME", rc=127)
        self.assertEqual(self.invoke(["envsubst", "$A"], b"$A:$B", A="a", B="b"), b"a:$B")
        self.assertEqual(self.invoke("printenv PATH").decode().strip(), str(self.bin))
        script = 'echo "$SystemRoot|$SYSTEMROOT"; export SystemRoot=first SYSTEMROOT=second; echo "$SystemRoot|$SYSTEMROOT"; printenv SystemRoot SYSTEMROOT'
        lines = self.invoke(["fsh", "-c", script]).decode().splitlines()
        system = self.env["SystemRoot"]
        self.assertEqual(lines, [system + "|" + system, "first|second", "second", "second"])
        # The packaged printenv receives the original shell strings. Check
        # native conversion with a real external process on the isolated PATH.
        (self.cwd / "native.py").write_text(
            "import os,sys;sys.stdout.buffer.write(os.environ['PATH'].encode())", encoding="utf8"
        )
        script = 'PATH="$PWD/bin:$PATH"; export PATH; "$1" -I -S native.py'
        native = self.invoke(["fsh", "-c", script, "shell", sys.executable]).decode().strip()
        self.assertEqual([Path(s) for s in native.split(";")], [self.cwd / "bin", self.bin])

    def test_s208_timeout(self):
        self.invoke(["timeout", "--foreground", "1", "bash", "-c", "echo BAD > started"], rc=125)
        self.assertFalse((self.cwd / "started").exists())
        self.invoke("timeout 1 missing-command-S208", rc=127)
        self.invoke("timeout --preserve-status 0.12 sleep 4", rc=143)
        self.invoke("timeout -s KILL 0.12 sleep 4", rc=137)
        spec = ["timeout", "-v", "-k", "0.15", "0.3", "bash", "-c", 'trap "" TERM; while :; do :; done']
        p = sp.run(
            self.command(spec), check=False, cwd=self.cwd, env=self.env, capture_output=True, timeout=5
        )
        self.assertEqual(p.returncode, 137)
        self.assertEqual(p.stderr.count(b"TERM"), 1)
        self.assertEqual(p.stderr.count(b"KILL"), 1)
        self.assertEqual(self.invoke(["nohup", "sh", "-c", "echo done; exit 23"], rc=23), b"done\n")
        self.assertFalse((self.cwd / "nohup.out").exists())

    def test_s208_jobs(self):
        if not args.jobs:
            self.skipTest("pass --jobs for interactive, cooperative and native job checks")
        env = dict(
            os.environ, FSH_TEST_BIN=str(self.bin), PATH=str(self.bin) + os.pathsep + os.environ["PATH"]
        )
        for suite in ["interactive_v14", "interactive_v21", "partial_v22"]:
            with self.subTest(suite=suite):
                flags = [] if suite == "interactive_v14" else ["jobs"]
                sp.run(
                    [
                        sys.executable,
                        "-B",
                        "-X",
                        "utf8",
                        args.jobs / (suite + ".py"),
                        self.shell,
                        *flags,
                    ],
                    cwd=self.cwd,
                    env=env,
                    timeout=120,
                    check=True,
                )

    def test_s208_tree(self):
        if not args.jobs:
            self.skipTest("pass --jobs for independent sentinel and handle checks")
        import _winapi
        import json

        from job_control import HELPER, close_process, sentinel, signalled

        with sentinel():
            for spec in [["timeout", "1.3"], ["nohup"]]:
                for marker in ["release", "pids", "leaf.ready"]:
                    (self.cwd / marker).unlink(missing_ok=True)
                p = self.start(
                    [*spec, *HELPER, "root", "out-err"], stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.PIPE
                )
                wait_until(lambda: (self.cwd / "pids").exists())
                ids = json.loads((self.cwd / "pids").read_text())
                handles = []
                for pid in ids:
                    h = _winapi.OpenProcess(0x100001, False, pid)
                    handles.append(h)
                    self.addCleanup(close_process, h)
                    self.assertFalse(signalled(h))
                if spec[0] == "nohup":
                    (self.cwd / "release").touch()
                self.assertEqual(p.wait(timeout=5), 124 if spec[0] == "timeout" else 23)
                self.assertTrue(all(signalled(handle, 500) for handle in handles))
                self.assertEqual(p.stdout.read(), b"leaf-out\nroot-out\n")
                self.assertEqual(p.stderr.read(), b"leaf-err\nroot-err\n")

    def test_s203_s205_s207_s208_terminal(self):
        if not args.jobs:
            self.skipTest("pass --jobs for real ConPTY interaction")
        from conpty import Console

        (self.cwd / "sub").mkdir()
        with Console.open(self.command("ls --color=auto -d sub"), self.cwd, self.env) as tty:
            tty.expect(rb"\x1b\[[0-9;]*34m")
            tty.expect(b"sub", plain=True)
            self.assertEqual(tty.exit_code(), 0)
        for spec, log in [
            ("tee default", "default"),
            ("tee -i ignored", "ignored"),
            ("tee --ignore-interrupts long", "long"),
        ]:
            with Console.open(self.command(spec), self.cwd, self.env) as tty:
                tty.keys(b"before\r")
                wait_until(
                    lambda log=log: (
                        (self.cwd / log).is_file() and (self.cwd / log).read_bytes() == b"before\r\n"
                    )
                )
                tty.interrupt()
                if log == "default":
                    tty.exit_code(2)
                else:
                    time.sleep(0.18)
                    tty.keys(b"after\r")
                    wait_until(lambda log=log: (self.cwd / log).read_bytes() == b"before\r\nafter\r\n")
        with Console.open(self.command("sleep 20"), self.cwd, self.env) as tty:
            time.sleep(0.15)
            tty.interrupt()
            self.assertNotEqual(tty.exit_code(2), 0)
        log = self.cwd / "nohup.out"
        with Console.open(
            self.command(["nohup", "bash", "-c", "echo ready; sleep 0.4; echo done >&2"]),
            self.cwd,
            self.env,
        ) as tty:
            wait_until(lambda: log.exists() and b"ready" in log.read_bytes())
            tty.close_host()
            self.assertEqual(tty.exit_code(), 0)
        self.assertEqual(log.read_bytes(), b"ready\ndone\n")


if __name__ == "__main__":
    if os.name != "nt":
        raise SystemExit("These workflow checks need Windows and NTFS")
    parser = argparse.ArgumentParser()
    parser.add_argument("shell", type=Path)
    parser.add_argument("image", type=Path)
    parser.add_argument("--wc", type=Path)
    parser.add_argument("--jobs", type=Path, help="path to fsh/tests/windows")
    parser.add_argument("--unc", help="optional trusted UNC directory to list, read-only")
    args, rest = parser.parse_known_args()
    for key in ("shell", "image", "wc", "jobs"):
        if value := getattr(args, key):
            setattr(args, key, value.resolve(strict=True))
    if args.jobs:
        sys.path.insert(0, str(args.jobs))
    unittest.main(argv=[sys.argv[0], *rest])
