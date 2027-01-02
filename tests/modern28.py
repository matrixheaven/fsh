"""S249–252. Local stream and file regressions. No reference programs needed."""

from pathlib import Path
import random


def exercise(run, cases):
    def check(cmd, opts, data=b"", bad=False):
        rc, out, err = run(cmd, opts, data)
        assert (rc != 0) == bad and bool(err) == bad, (cmd, opts, rc, err, len(data))
        cases[cmd] = cases.get(cmd, 0) + 1
        return out

    data = random.Random(249).randbytes(300000) + bytes(500000) + b"\r\n\0"
    for cmd, suffix in [("zstd", ".zst"), ("lz4", ".lz4"), ("brotli", ".br")]:
        check(cmd, ["-dc"], bad=True)
        empty = check(cmd, ["-c"])
        assert empty and check(cmd, ["-dc"], empty) == b""
        blob = check(cmd, ["-c"], data)
        assert check(cmd, ["-t"], blob) == b""
        assert check(cmd, ["-dc"], blob) == data
        for corrupt in (blob[:2], blob[:-1], blob + b"!", b"\xff" * 16):
            check(cmd, ["-t"], corrupt, True)
        if cmd != "brotli":
            assert check(cmd, ["-dc"], empty + blob + blob) == data * 2
            check(cmd, ["-dc"], blob + blob[:-2], True)
            check(cmd, ["-t"], blob[:-1] + bytes([blob[-1] ^ 1]), True)
            plain = check(cmd, ["--no-check", "-c"], data)
            assert check(cmd, ["-dc"], plain) == data
        else:
            check(cmd, ["-t"], blob + blob, True)
            for q, w in [(0, 10), (5, 20), (11, 24)]:
                small = '{"测试":"abc123"}'.encode() * 512
                stream = check(cmd, ["-q", str(q), "-w", str(w), "-c"], small)
                assert check(cmd, ["-dc"], stream) == small
        src = Path("有 空格 " + cmd)
        dst = Path(str(src) + suffix)
        src.write_bytes(data)
        check(cmd, [src])
        assert src.read_bytes() == data and dst.read_bytes() == blob
        check(cmd, [src], bad=True)
        src.write_bytes(b"protected")
        dst.write_bytes(blob[:-1])
        check(cmd, ["-df", dst], bad=True)
        assert src.read_bytes() == b"protected" and dst.read_bytes() == blob[:-1]
        dst.write_bytes(blob)
        check(cmd, ["-df", dst])
        assert src.read_bytes() == data and dst.read_bytes() == blob
        if cmd == "zstd":
            assert check("unzstd", ["-c", dst]) == data
            assert check("zstdcat", [dst, dst]) == data * 2
            check("zstdcat", [dst, "absent"], bad=True)
            check(cmd, ["-dc", "-M1KiB"], blob, True)
            d = Path("字典")
            d.write_bytes(data[:32768])
            compressed = check(cmd, ["-c", "-T1", "-D", d, "--long=20"], data[:32768])
            assert len(compressed) < 4096
            assert check("unzstd", ["-D", d], compressed) == data[:32768]
            check("zstdcat", [], compressed, True)
            check("unzstd", ["-D", "absent"], compressed, True)
            check(cmd, ["-19", "-c"], b"text")
    for n, args in [
        ("lz4", ["-9"]),
        ("brotli", ["-q12"]),
        ("brotli", ["-w25"]),
        ("brotli", ["-w9"]),
        ("zstd", ["-T0"]),
        ("zstd", ["-T2"]),
        ("zstd", ["--long=28"]),
        ("zstd", ["-20"]),
        ("zstd", ["-M256MiB"]),
    ]:
        check(n, args, b"test", True)
    check("lz4", ["-dc"], b"\x50hello", True)
    check("tar", ["-cf", "only.tar.zst", "字典"])
    assert check("tar", ["-tf", "only.tar.zst"]) == "字典\n".encode()
    check("tar", ["-xf", "only.tar.zst", "-C", "roundtrip"])
    assert Path("roundtrip/字典").read_bytes() == data[:32768]
    corrupt = Path("only.tar.zst").read_bytes()
    check(
        "tar",
        ["-xf", "-", "-C", "crc-failure"],
        corrupt[:-1] + bytes([corrupt[-1] ^ 1]),
        True,
    )
    assert not Path("crc-failure").exists()
    raw = check("tar", ["-cf", "-", "字典"])
    for cmd in ("gzip", "bzip2", "zstd"):
        frame = check(cmd, ["-c"], raw[:512]) + check(cmd, ["-c"], raw[512:])
        assert check("tar", ["-tf", "-"], frame + bytes(8192)) == "字典\n".encode()
        check("tar", ["-tf", "-"], frame + bytes(8192) + b"!", True)
        check("tar", ["-tf", "-"], frame[:-6], True)
