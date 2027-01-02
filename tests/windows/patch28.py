"""Apply unified diffs inside fresh roots. Supply GNU patch and diffy oracle."""

import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"


def run(exe, *args, data=b"", rc=0):
    p = sp.run(
        [exe, *args],
        input=data,
        capture_output=True,
        timeout=10,
        env=dict(os.environ, PATH="", LC_ALL="C", HOME=str(Path.cwd())),
    )
    assert p.returncode == rc, (exe, args, p.returncode, p.stdout, p.stderr)
    return p.stdout


def snap():
    return {
        p: (p.read_bytes(), p.stat().st_mtime_ns)
        for p in Path(".").glob("*")
        if p.is_file()
    }


def exercise(gnu, diffy):
    patch = BIN / "patch.exe"
    for old, new in [
        (b"a\nb\n", b"x\nb\n"),
        (b"a\r\n", b"b\r\n"),
        (b"a", b"b"),
        (b"a\n", b"b"),
        (b"a", b"b\n"),
    ]:
        src = Path("before")
        src.write_bytes(old)
        Path("after").write_bytes(new)
        delta = run(
            BIN / "diff.exe",
            "-u",
            "-L",
            "before",
            "-L",
            "before",
            "before",
            "after",
            rc=1,
        )
        assert run(diffy, "apply", data=delta) == new
        for exe, flags in [(gnu, ["--binary", "--batch"]), (patch, [])]:
            initial = snap()
            run(exe, *flags, "--dry-run", "-p0", data=delta)
            assert snap() == initial
            run(exe, *flags, "-p0", data=delta)
            assert src.read_bytes() == new, (exe, old, new, src.read_bytes(), delta)
            run(exe, *flags, "-R", "-p0", data=delta)
            assert src.read_bytes() == old
    p = Path("中文 文件")
    add = "--- /dev/null\n+++ b/中文 文件\n@@ -0,0 +1 @@\n+first\n".encode()
    run(patch, "-p1", "--dry-run", data=add)
    assert not p.exists()
    run(patch, "-p1", data=add)
    assert p.read_bytes() == b"first\n"
    run(patch, "-p1", data=add, rc=1)
    run(patch, "-p1", "-R", data=add)
    assert not p.exists()
    p.write_bytes(b"head\nold\n")
    d = "--- a/中文 文件\n+++ b/中文 文件\n@@ -1 +1 @@\n-old\n+new\n".encode()
    Path("patch.txt").write_bytes(d)
    assert b"offset 1" in run(patch, "-p", "1", "-b", "-i", "patch.txt")
    assert Path(str(p) + ".orig").read_bytes() == b"head\nold\n"
    assert p.read_bytes() == b"head\nnew\n"
    run(patch, "-p1", "-R", data=d)
    second = Path("two")
    second.write_bytes(b"wrong\n")
    pair = d + b"--- a/two\n+++ b/two\n@@ -1 +1 @@\n-old\n+two\n"
    initial = snap()
    run(patch, "--dry-run", "-p1", "-r", "all.rej", data=pair, rc=1)
    assert snap() == initial
    run(patch, "-p1", "-r", "all.rej", data=pair, rc=1)
    assert Path("all.rej").read_bytes() == pair and snap().items() >= initial.items()
    second.write_bytes(b"old\n")
    # Block replacement of the second target after successful preflight.
    with second.open("rb"):
        assert ("applied " + str(p)).encode() in run(patch, "-p1", data=pair, rc=1)
    assert second.read_bytes() == b"old\n" and p.read_bytes() == b"head\nnew\n"
    run(patch, "-p1", "-R", data=d)
    run(patch, "-p1", data=pair)
    run(patch, "-p1", "-R", data=pair)
    outside = Path("../guard")
    outside.mkdir()
    sentinel = outside / "two"
    sentinel.write_bytes(b"old\n")
    sp.run(
        [
            str(Path(os.environ["SystemRoot"]) / "System32/cmd.exe"),
            "/d",
            "/c",
            "mklink",
            "/J",
            "jump",
            str(outside.resolve()),
        ],
        check=True,
        capture_output=True,
    )
    try:
        initial = snap()
        for path in [
            "../guard/two",
            "jump/two",
            "/two",
            "C:/two",
            r"\\host\share",
            "NUL",
            "two:x",
            "two.",
        ]:
            diff = f"--- {path}\n+++ {path}\n@@ -1 +1 @@\n-old\n+bad\n".encode()
            run(patch, data=diff, rc=1)
        assert snap() == initial and sentinel.read_bytes() == b"old\n"
    finally:
        Path("jump").rmdir()
    print(
        "GNU patch + diffy, dry run, reverse, backup, reject, locked second file and containment passed"
    )


if __name__ == "__main__":
    assert __debug__ and len(sys.argv) == 3
    refs = [Path(v).resolve(strict=True) for v in sys.argv[1:]]
    start = Path.cwd()
    with tempfile.TemporaryDirectory() as td:
        try:
            os.chdir(td)
            Path("work").mkdir()
            os.chdir("work")
            exercise(*refs)
        finally:
            os.chdir(start)
