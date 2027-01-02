"""S237–S240 fixtures, called from optional28.py with an isolated working directory."""

import base64
import bz2
import gzip
import io
import lzma
import os
from pathlib import Path
import zipfile


def exercise(compare, run, ref):
    for args, src, out in [
        (["-t"], "中文\tx\ne\u0301 y\n", "中文  x\ne\u0301     y\n"),
        (["-t", "-s", ","], "a,,c\nx,y,\n", "a     c\nx  y  \n"),
        (["-t", "-s", ",", "-o", "|"], "x,1\nbb,2\n", "x |1\nbb|2\n"),
        (
            ["-t", "-s", ","],
            "\x1b[31m中\x1b[0m,1\ne\u0301,2\n",
            "\x1b[31m中\x1b[0m  1\ne\u0301   2\n",
        ),
        (["-c", "6"], "a\nb\nc\nd\n", "a\nb\nc\nd\n"),
        (["-c", "18"], "a\nb\nc\nd\n", "a\tc\nb\td\n"),
    ]:
        compare("column", args, src.encode(), expected=out.encode(), locale="C.UTF-8")
    assert run("column", ["-t", "-s", ","], b"a\tb,1\r\nab,2\r\n") == (
        0,
        b"a       b  1\nab         2\n",
        b"",
    )
    data = bytes(range(256)) + b"  FF"
    for args in [
        [],
        ["-g", "1"],
        ["-g", "0"],
        ["-g3", "-c5"],
        ["-u"],
        ["-p"],
        ["-p", "-c", "0"],
    ]:
        dump = compare("xxd", args, data)
        reverse = ["-r"] + (["-p"] if "-p" in args else [])
        if "-c5" in args:
            reverse += ["-c5"]
        compare("xxd", reverse, dump, expected=data)
    for args in [[], ["-r"], ["-r", "-p"]]:
        compare("xxd", args, expected=b"")
    compare("xxd", ["-s", "0x10", "-l", "8", "-o", "32"], data)
    target = Path("中文 file")
    for folder in [None, ref] if ref else [None]:
        target.write_bytes(b"123456")
        kw = {"folder": folder} if folder else {}
        assert not run("xxd", ["-r", "-", str(target)], b"00000002: 4142\n", **kw)[0]
        assert target.read_bytes() == b"12AB56"
    for args, bad in [
        (["-r"], b"0: 01\n1: zz\n"),
        (["-rp"], b"abc"),
        (["-rp"], b"abz"),
    ]:
        assert run("xxd", args + ["-", str(target)], bad)[0]
        assert target.read_bytes() == b"12AB56"
    alias = Path("alias")
    os.link(target, alias)
    assert run("xxd", [str(target), str(alias)])[0] and target.read_bytes() == b"12AB56"
    assert run("xxd", ["-s", "-2", "-p", str(target)]) == (0, b"3536\n", b"")
    assert run("xxd", ["-r", "-s", "-2"], b"0002: 4142\n") == (0, b"AB", b"")
    for src in ("utf-8", "utf-16le", "utf-16be", "gbk"):
        for dst in ("utf-8", "utf-16le", "utf-16be", "gbk"):
            text = "A中文\r\n\0" + ("\ufeff😺" if "gbk" not in (src, dst) else "")
            compare(
                "iconv",
                ["-f", src, "-t", dst],
                text.encode(src),
                expected=text.encode(dst),
            )
    for src in ("utf-8", "utf-16le", "utf-16be"):
        compare(
            "iconv",
            ["-f", src, "-t", "utf-8"],
            "\ufeff中".encode(src),
            expected="\ufeff中".encode(),
        )
    for alias_name in ("cp936", "windows-936", "GBK"):
        assert run("iconv", ["-f", alias_name], "中".encode("gbk")) == (
            0,
            "中".encode(),
            b"",
        )
    for args, data, pos in [
        ([], b"a\xff", 1),
        ([], b"a" * 65535 + b"\xe4\xb8", 65535),
        (["-f", "UTF16BE"], b"\0a\xd8\0", 2),
        (["-f", "UTF16LE"], b"a\0\xff", 2),
        (["-f", "GBK"], b"x" * 65535 + b"\x81", 65535),
        (["-f", "GBK"], b"x\x810\x810", 1),
        (["-t", "GBK"], "中😺".encode(), 3),
    ]:
        code, out, err = run("iconv", args, data)
        assert code and f"byte {pos}".encode() in err and b"\xef\xbf\xbd" not in out, (
            args,
            err,
        )
    for src, prefix in [
        ("UTF-8", 65535),
        ("GBK", 65535),
        ("UTF-16LE", 32767),
        ("UTF-16BE", 32767),
    ]:
        text = "a" * prefix + ("中" if src == "GBK" else "😺")
        target.write_bytes(text.encode(src))
        assert run("iconv", ["-f", src, str(target)]) == (0, text.encode(), b"")
    assert run("iconv", ["-t", "GBK//IGNORE"], b"x")[0]
    archive = io.BytesIO()
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("a.txt", b"abc")
    png = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    )
    for blob, mime in [
        (png, "image/png"),
        (b"GIF89a\x01\0\x01\0" + bytes(24), "image/gif"),
        (b"\xff\xd8\xff\xe0\0\x10JFIF\0" + bytes(48), "image/jpeg"),
        (archive.getvalue(), "application/zip"),
        (gzip.compress(b"abc"), "application/gzip"),
        (bz2.compress(b"abc"), "application/x-bzip2"),
        (lzma.compress(b"abc"), "application/x-xz"),
        ("中文\n".encode(), "text/plain"),
        (b"\0\xff\0" + bytes(23), "application/octet-stream"),
    ]:
        compare(
            "file", ["-b", "--mime-type", "-"], blob, expected=(mime + "\n").encode()
        )
    Path("false.exe").write_bytes(png)
    assert run("file", ["-b", "--mime-type", "false.exe"]) == (0, b"image/png\n", b"")
    for blob, charset in [
        (b"abc", "us-ascii"),
        (b"\xff\xfeA\0", "utf-16le"),
        (b"\xfe\xff\0A", "utf-16be"),
        (b"\xef\xbb\xbfA", "utf-8"),
        (b"MZ" + bytes(70), "binary"),
        (b"\xff\xfeA", "binary"),
        (b"a" * 65535 + "中".encode(), "utf-8"),
    ]:
        assert run("file", ["-b", "--mime-encoding", "-"], blob) == (
            0,
            (charset + "\n").encode(),
            b"",
        )
    assert run("file", ["-b", "-"]) == (0, b"empty\n", b"")
    assert run("file", ["-b", "-"], b"MZ" + bytes(70)) == (0, b"data\n", b"")
    assert run("file", ["missing"])[0]
    if os.name == "nt":
        exe = Path(__file__).resolve().parents[1] / "target/test-all/fsh.exe"
        assert run("file", ["-b", str(exe)])[1].startswith(b"PE32")
        if ref:
            assert b"PE32" in run("file", ["-b", str(exe)], folder=ref)[1]
