"""S229-S232 and S237-S254. Run with Python 3.10+, optionally passing a GNU bin directory."""

import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/test-all/bin"
GNU = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else None
SUFFIX = ".exe" if os.name == "nt" else ""
ENV = dict(os.environ, LC_ALL="C", PATH="", MSYS="noglob")
CASES = {}


def run(name, args=(), data=b"", folder=BIN, locale="C"):
    p = sp.run(
        [folder / (name + SUFFIX), *args],
        input=data,
        capture_output=True,
        env=dict(ENV, LC_ALL=locale),
        timeout=15,
    )
    return p.returncode, p.stdout, p.stderr


def compare(name, args=(), data=b"", code=0, expected=None, locale="C"):
    rc, out, err = run(name, args, data, locale=locale)
    assert rc == code and (expected is None or out == expected), (
        name,
        args,
        rc,
        out[:120],
        err,
    )
    if GNU:
        ref, raw, diag = run(name, args, data, GNU, locale)
        assert (rc, out, bool(err)) == (ref, raw, bool(diag)), (
            name,
            args,
            rc,
            out[:150],
            err,
            ref,
            raw[:150],
            diag,
        )
    CASES[name] = CASES.get(name, 0) + 1
    return out


def check():
    for n in [0, 1, 2, 3, 4, 5, 6, 79, 256, 2**20 + 3]:
        raw = (bytes(range(256)) * (n // 256 + 1))[:n]
        encoded = compare(
            "base32", data=raw, expected=base64.encodebytes(raw) if not raw else None
        )
        assert encoded.replace(b"\n", b"") == base64.b32encode(raw)
        compare("base32", ["-d"], encoded, expected=raw)
        compare("cksum", data=raw)
    compare("base32", ["-w", "0"], b"foo", expected=b"MZXW6===")
    compare("base32", ["-w3"], b"bar baz")
    compare("base32", ["-d"], b"MZ======", expected=b"f")
    compare("base32", ["-di"], b"MZ!XW6===")
    for bad in [b"========", b"A=======", b"X", b"QQ=QQQQQ"]:
        compare("base32", ["-d"], bad, 1)
    compare("cksum", data=b"123456789", expected=b"930766865 9\n")
    compare("cksum", ["-"], b"abc")
    Path("a").write_bytes(b"abc")
    Path("b").write_bytes(b"\0\xff\n")
    compare("cksum", ["a", "missing", "b"], code=1)
    compare("cksum", ["-a", "crc", "a", "b"])
    Path("中文 目录").mkdir()
    fn = str(Path("中文 目录") / "file")
    Path(fn).write_bytes(b"\x00a\r\n")
    for n in ["sha1sum", "sha512sum"]:
        for flag in [[], ["-t"], ["-b"], ["--tag"], ["-z"]]:
            compare(n, flag, b"abc")
        sums = compare(n, ["a", "b"])
        compare(n, ["-c"], sums, expected=b"a: OK\nb: OK\n")
        compare(n, ["-c", "--strict", "-w"], sums + b"malformed\n", 1)
        compare(n, ["-c"], sums.replace(b"b\n", b"missing\n"), 1)
        compare(n, ["-c", "--ignore-missing"], sums.replace(b"b\n", b"missing\n"))
        compare(n, ["-c"], b"bad\n", 1)
        compare(n, ["-c", "--status"], sums.replace(b"b\n", b"a\n"), 1)
        rc, escaped, err = run(n, [fn])
        assert (
            not rc
            and not err
            and hashlib.new(n[:-3], Path(fn).read_bytes()).hexdigest().encode()
            in escaped
        )
        assert run(n, ["-c"], escaped.replace(b"\n", b"\r\n"))[0] == 0
    for unit in ("si", "iec", "iec-i"):
        compare(
            "numfmt",
            [
                "--to=" + unit,
                "--",
                "0",
                "999",
                "1000",
                "1001",
                "1024",
                "1025",
                "9999",
                "10000",
                "999999",
                "1048575",
                "-1501",
            ],
        )
    for mode in ["nearest", "down", "up", "from-zero", "towards-zero"]:
        compare(
            "numfmt",
            ["--round=" + mode, "--to=si", "--", "1550", "-1550", "1010", "-1010"],
        )
    compare("numfmt", ["--from=auto", "1.5Ki", "1.5K", "1M"])
    compare("numfmt", ["--field=2", "-d", ",", "--to=iec-i"], b"x,1536\ny,1024\n")
    for policy, code in [("abort", 2), ("fail", 2), ("warn", 0), ("ignore", 0)]:
        compare(
            "numfmt", ["--invalid=" + policy, "--to=si"], b"1000\nbad\n2000\n", code
        )
    assert run("numfmt", ["--from=si", "1,5K"], locale="de_DE.UTF-8")[:2] == (
        0,
        b"1500\n",
    )
    for flags in [
        [],
        ["-a"],
        ["-t4"],
        ["-t", "4,8"],
        ["-t", "4,8,+4"],
        ["--first-only", "-t4"],
    ]:
        compare(
            "unexpand",
            flags,
            b"        a       b\r\n  \t   abc      z\nab              c\n",
        )
    cn = "中文    字\r\n".encode()
    rc, out, err = run("unexpand", ["-a"], cn, locale="zh_CN.UTF-8")
    assert rc == 0 and out == "中文\t字\r\n".encode(), out
    assert run("expand", [], out, locale="zh_CN.UTF-8")[:2] == (0, cn)
    for size in ["5", "+1K", "-1023", "%8", "/4", "<5", ">20", "0"]:
        src = Path("resize")
        src.write_bytes(b"abcd")
        rc, out, err = run("truncate", ["-s", size, "resize"])
        assert not rc and not out and not err
        content = src.read_bytes()
        if GNU:
            src.write_bytes(b"abcd")
            assert (
                run("truncate", ["-s", size, "resize"], folder=GNU)[0] == 0
                and src.read_bytes() == content
            )
        CASES["truncate"] = CASES.get("truncate", 0) + 1
    compare("truncate", ["-c", "-s", "1", "absent"])
    assert not Path("absent").exists()
    for bad in ["999Q", "%0", "/0", "1.1", "9223372036854775808"]:
        old = hashlib.sha256(Path("a").read_bytes()).digest()
        assert (
            run("truncate", ["-s", bad, "a"])[0]
            and old == hashlib.sha256(Path("a").read_bytes()).digest()
        )
    Path("lines").write_bytes(b"one\nA\ntwo\nA\nthree")
    for opts, pats in [
        ([], ["2", "4"]),
        (["-n", "3"], ["/^A/", "{*}"]),
        (["-s"], ["%A%"]),
        ([], ["/ZZ/"]),
        (["-k"], ["2", "/ZZ/"]),
    ]:

        def parts(folder):
            rc, out, err = run(
                "csplit", [*opts, "-f", "part", "lines", *pats], folder=folder
            )
            data = {p.name: p.read_bytes() for p in Path().glob("part*")}
            for p in data:
                Path(p).unlink()
            return rc, out, bool(err), data

        actual = parts(BIN)
        assert actual[0] == int("/ZZ/" in pats) and bool(actual[3]) == (
            "/ZZ/" not in pats or "-k" in opts
        ), actual
        if GNU:
            other = parts(GNU)
            assert actual == other, (pats, actual, other)
        CASES["csplit"] = CASES.get("csplit", 0) + 1
    Path("xx01").write_bytes(b"protected")
    assert (
        run("csplit", ["lines", "2"])[0]
        and not Path("xx00").exists()
        and Path("xx01").read_bytes() == b"protected"
    )
    assert run("csplit", ["lines", "2", "/[/"])[0] and not Path("xx00").exists()
    from text28 import exercise
    exercise(compare, run, GNU)
    from compress28 import exercise as streams
    streams(run, GNU, CASES)
    from archive28 import exercise as archives
    archives(run, CASES)
    from modern28 import exercise as modern
    modern(run, CASES)
    target = Path("change.txt")
    target.write_bytes(b"old\r\n")
    delta = b"--- a/change.txt\n+++ b/change.txt\n@@ -1 +1 @@\n-old\r\n+new\r\n"
    for args, status, expected in [
        (["--dry-run", "-p1"], 0, b"old\r\n"),
        (["-p1"], 0, b"new\r\n"),
        (["-p1"], 1, b"new\r\n"),
        (["-R", "-p1"], 0, b"old\r\n"),
    ]:
        assert run("patch", args, delta)[0] == status
        assert target.read_bytes() == expected
    distinct = delta.replace(b"b/change.txt", b"b/reference.txt")
    Path("reference.txt").write_bytes(b"new\r\n")
    assert run("patch", ["-p1"], distinct)[0] == 0
    assert run("patch", ["-p1", "-R"], distinct)[0] == 0
    assert target.read_bytes() == b"old\r\n" and Path("reference.txt").read_bytes() == b"new\r\n"
    CASES["patch"] = 6
    for group in json.loads((ROOT / "components.json").read_text("utf8")):
        if group["default"] or group.get("platform") == "windows":
            continue
        for name in group["commands"]:
            assert name in CASES
            assert run(name, ["--unknown"])[0] != 0
            for locale, phrase in [("C", "Examples"), ("zh_CN.UTF-8", "示例")]:
                rc, out, err = run(name, ["-h"], locale=locale)
                assert not rc and not err and phrase.encode() in out
    print("cases", CASES, "GNU" if GNU else "local")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    old = Path.cwd()
    with tempfile.TemporaryDirectory(prefix="fsh 中文 ") as td:
        try:
            os.chdir(td)
            check()
        finally:
            os.chdir(old)
