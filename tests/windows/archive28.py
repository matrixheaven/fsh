"""S245–248. Pass an absolute upstream 7z.exe path to exercise solid/encrypted/split archives."""

import _winapi
import statistics
from gzip28 import run as measure
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time
import zipfile
from conpty import Console

BIN = Path(__file__).resolve().parents[2] / "tools/target/test-all/bin"
ENV = dict(os.environ, LC_ALL="C", PATH="")
TAR = Path(os.environ["SystemRoot"]) / "System32/tar.exe"


def exercise(d, seven):
    def run(cmd, *args, bad=False):
        exe = BIN / (cmd + ".exe") if isinstance(cmd, str) else cmd
        p = sp.run([exe, *args], cwd=d, env=ENV, capture_output=True, timeout=30)
        assert bool(p.returncode) == bad, (exe, p.returncode, p.stderr)
        return p

    sentinel = d / "outside"
    sentinel.mkdir()
    original = sentinel / "saved"
    original.write_bytes(b"outside")
    dest = d / "dest"
    dest.mkdir()
    keep = dest / "saved"
    keep.write_bytes(b"original")
    junction = dest / "link"
    _winapi.CreateJunction(str(sentinel), str(junction))
    try:
        with zipfile.ZipFile(d / "test.zip", "w") as z:
            z.writestr("saved", b"updated")
            z.writestr("link/saved", b"unsafe")
        for path in ("dest", "dest/link"):
            run("unzip", "-o", "test.zip", "-d", path, bad=True)
            assert (
                original.read_bytes() == b"outside" and keep.read_bytes() == b"original"
            )
    finally:
        junction.rmdir()
    locked = dest / "locked"
    locked.write_bytes(b"protected")
    with zipfile.ZipFile(d / "test.zip", "w") as z:
        z.writestr("saved", b"updated")
        z.writestr("nested/file", b"x")
        z.writestr("locked", b"new")
    with locked.open("rb"):
        run("unzip", "-o", "test.zip", "-d", "dest", bad=True)
    assert (
        not (dest / "nested").exists()
        and keep.read_bytes() == b"original"
        and locked.read_bytes() == b"protected"
    )
    with zipfile.ZipFile(d / "test.zip", "w") as z:
        z.writestr("saved", b"updated")
    for key, expected in [(b"n", b"original"), (b"y", b"updated")]:
        with Console.open(
            [str(BIN / "unzip.exe"), "test.zip", "-d", "dest"], d, ENV
        ) as tty:
            tty.expect(rb"Replace", plain=True)
            tty.keys(key + b"\r")
            assert tty.exit_code() == 0
        assert keep.read_bytes() == expected
    with zipfile.ZipFile(d / "many.zip", "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("saved", b"x")
        for i in range(1000):
            z.writestr(str(i), bytes(8192))
    with Console.open(
        [str(BIN / "unzip.exe"), "-o", "many.zip", "-d", "dest"], d, ENV
    ) as tty:
        deadline = time.monotonic() + 5
        while not list(dest.glob(".fsh-archive-*/*")) and time.monotonic() < deadline:
            time.sleep(0.002)
        assert list(dest.glob(".fsh-archive-*/*"))
        tty.keys(b"\x03")
        assert tty.exit_code() == 130
    assert set(dest.iterdir()) == {keep, locked} and keep.read_bytes() == b"updated"
    print("junction, rollback, overwrite prompts and Ctrl+C passed")
    payload = d / "source"
    payload.mkdir()
    raw = os.urandom(8192)
    for n in ("a", "中文 file"):
        (payload / n).write_bytes(raw)
    run("zip", "-r", "our.zip", "source")
    if seven:
        run(seven, "t", "our.zip")
    run("unzip", "-t", "our.zip")
    for ext, flag in [
        ("tar", "-cf"),
        ("tar.gz", "-czf"),
        ("tar.xz", "-cJf"),
        ("tar.bz2", "-cjf"),
    ]:
        run(TAR, flag, "sys." + ext, "source")
        run("tar", "-xf", "sys." + ext, "-C", "local." + ext)
        run("tar", "-cf", "our." + ext, "source")
        (d / ("ref." + ext)).mkdir()
        run(TAR, "-xf", "our." + ext, "-C", "ref." + ext)
        for side in ["local.", "ref."]:
            assert (d / (side + ext) / "source/中文 file").read_bytes() == raw
    print("Windows tar interop in both directions passed")
    if not seven:
        print("SKIP external 7z")
        return
    run(seven, "a", "-ms=on", "solid.7z", "source")
    assert b"Solid = +" in run(seven, "l", "-slt", "solid.7z").stdout
    for action in ("l", "t", "x"):
        run("7z", action, "solid.7z", "-osolid")
    assert (d / "solid/source/中文 file").read_bytes() == raw
    run("7z", "a", "our.7z", "source")
    run(seven, "x", "our.7z", "-oref")
    assert (d / "ref/source/中文 file").read_bytes() == raw
    broken = bytearray((d / "solid.7z").read_bytes())
    broken[55] ^= 1
    (d / "bad.7z").write_bytes(broken)
    for action in ["x", "t"]:
        run("7z", action, "bad.7z", "-obad", bad=True)
    for ext, extra in [("zip", []), ("7z", []), ("7z", ["-mhe=on"])]:
        name = "private" + str(len(extra)) + "." + ext
        run(seven, "a", "-pTEST_ONLY", *extra, name, "source")
        p = (
            run("unzip", name, "-d", "bad", bad=True)
            if ext == "zip"
            else run("7z", "x", name, "-obad", bad=True)
        )
        assert b"TEST_ONLY" not in p.stdout + p.stderr
    run(seven, "a", "-v1k", "pieces.7z", "source")
    run("7z", "x", "pieces.7z.001", "-obad", bad=True)
    assert not (d / "bad").exists()
    print("solid, encrypted ZIP/7z, damaged and split 7z passed")
    # Same inputs for both providers, including process startup.
    for name, exe, args in [
        ("our.zip", seven, ["t"]),
        ("our.zip", BIN / "unzip.exe", ["-t"]),
        ("sys.tar", TAR, ["-tf"]),
        ("sys.tar", BIN / "tar.exe", ["-tf"]),
        ("solid.7z", seven, ["t"]),
        ("solid.7z", BIN / "7z.exe", ["t"]),
    ]:
        samples = [measure(exe, [*args, str(d / name)], b"")[1:] for _ in range(5)]
        print(
            name,
            exe,
            round(statistics.median(s[0] for s in samples), 2),
            "ms",
            max(s[1] for s in samples),
            "peak bytes",
        )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="archive 中文 ") as t:
        exercise(Path(t), Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else None)
