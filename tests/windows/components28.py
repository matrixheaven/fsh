"""Offline selected-tool, source, PATH and shell entry regressions (S225–S264)."""

import hashlib
import time
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
from conpty import Console

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "packaging"))
from components import inventory, validate_asset

TOOLS = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "tools"
TREE = TOOLS / "target/test-all"
BIN = TREE / "bin"
EXE = TREE / "fsh.exe"


def sources(tmp):
    asset = tmp / "data"
    asset.write_bytes(b"fixture")
    notice = tmp / "license"
    notice.write_bytes(b"test only")
    row = dict(
        owner="Example",
        url="https://example.org",
        revision="1",
        license="MIT",
        notice="license",
        changes="none",
        source="included",
        path="data",
        sha256=hashlib.sha256(asset.read_bytes()).hexdigest(),
        distribution="test",
    )
    for kind in ["port", "native", "binary", "data"]:
        row["kind"] = kind
        validate_asset(row, tmp)
        for key, bad in [
            ("notice", ""),
            ("sha256", "0" * 64),
            ("source", ""),
            ("revision", ""),
        ]:
            try:
                validate_asset(dict(row, **{key: bad}), tmp)
            except ValueError:
                continue
            raise AssertionError(key)
    print("4 input classes, 16 negative attribution checks")
    from unittest.mock import patch
    import json
    sys.path.insert(0, str(TOOLS))
    import upstream
    fake = tmp / "offline"
    (fake / 'target').mkdir(parents=True)
    shutil.copyfile(TOOLS / "upstream.json", fake / "upstream.json")
    row = next(iter(json.loads((fake / "upstream.json").read_text("utf8")).values()))
    with patch.dict(os.environ, FSH_BUILD_OFFLINE="1"), patch.object(
        upstream, "urlopen", side_effect=AssertionError("offline fetch")
    ):
        for error in (FileNotFoundError, ValueError):
            try:
                upstream.stage(fake)
            except error:
                pass
            else:
                raise AssertionError(error)
            (fake / "target/upstream" / row["url"].split("/")[-1]).write_bytes(b"stale")
        assert not (fake / "target/release").exists()
    print("Missing and stale caches rejected offline")


def field(s):
    b = s.encode()
    return struct.pack("<I", len(b)) + b


def exercise(tmp):
    groups = inventory(TOOLS)
    commands = (TREE / "commands.txt").read_text("ascii").split()
    assert len(commands) == len(set(commands))
    assert commands == [n for g in groups for n in g["commands"]]
    names = [n for g in groups if not g["default"] for n in g["commands"]]
    expected = set()
    for g in groups:
        image = BIN / (g["payload"] + ".exe")
        expected.add(image)
        for n in g["commands"]:
            p = BIN / (n + ".exe")
            assert p.samefile(image)
            expected.add(p)
    assert set(BIN.glob("*.exe")) == expected
    env = {
        k: v
        for k, v in os.environ.items()
        if k.upper() in {"SYSTEMROOT", "COMSPEC", "WINDIR", "TEMP", "TMP", "PATHEXT"}
    }
    env.update(HOME=str(tmp), LC_ALL="C", PATH=str(BIN))
    for name in names:
        result = sp.check_output(
            [EXE, "--doctor", "--find", name], cwd=tmp, env=env
        ).splitlines()[0]
        provider = ("upstream-" + name + "-").encode() if name in {"rg","fd","bat"} else b"fsh-tools"
        assert provider in result and os.fsencode(str(BIN)) in result, result
        assert (
            sp.run(
                [EXE, "-c", name + " --help"],
                cwd=tmp,
                env=dict(env, PATH=""),
                capture_output=True,
            ).returncode
            == 127
        )
    for name in names:
        path = sp.check_output([EXE, "-c", "type -a " + name], cwd=tmp, env=env)
        assert (name + ".exe").encode() in path.lower(), path
    other = tmp / "外部 bin"
    other.mkdir()
    shutil.copyfile(BIN / "truncate.exe", other / "base32.exe")
    first = dict(env, PATH=str(other) + ";" + str(BIN))
    output = sp.check_output([EXE, "-c", "type -a base32"], env=first, cwd=tmp)
    assert "外部 bin".encode() in output.splitlines()[0], output
    assert (
        b"fsh-tools"
        not in sp.check_output(
            [EXE, "--doctor", "--find", "base32"], env=first, cwd=tmp
        ).splitlines()[0]
    )
    def live(line, environment):
        import json
        return json.loads(sp.check_output(
            [EXE, "--completions", "query", "--live", "--json", "--line", line],
            env=environment, cwd=tmp))["candidates"]

    for name, option in [("rg", "--hidden"), ("fd", "--hidden"), ("bat", "--paging"), ("patch", "--dry-run"), ("rsync", "--dry-run")]:
        assert option in live(name + " --", env), name
        shutil.copyfile(BIN / "truncate.exe", other / (name + ".exe"))
        report = sp.check_output([EXE, "--doctor", "--find", name], env=first, cwd=tmp)
        assert b"upstream-" not in report.splitlines()[0]
    assert live("7z ", env) == ["a", "l", "t", "x"]
    assert "-p" not in live("7z x -", env)
    assert "--exclude" not in live("tar --ex", env)
    for name in ("7z", "tar"):
        shutil.copyfile(BIN / "truncate.exe", other / (name + ".exe"))
    assert "d" in live("7z ", first)
    assert "--exclude" in live("tar --ex", first)
    code = """set -e
printf 'a\\0b' | base32 | base32 -d > '中文 file'
cksum '中文 file'
sha1sum '中文 file' > list
sha1sum -c list
sha512sum '中文 file'
numfmt --to=iec-i 1536
printf '        ok\\r\\n' | unexpand
printf 'a\\nb\\n' | csplit - 2
truncate -s +2 xx01
ps -p $$ -o pid > /dev/null
df -b . > /dev/null
free -b > /dev/null
printf 'x\\r\\ny\\0' | less > paged
printf '中文,1\\r\\nx,2\\n' | column -t -s , > aligned
xxd -p '中文 file' | xxd -rp > decoded
printf '中文' | iconv -t GBK | iconv -f GBK > utf8
file -b --mime-type utf8 > mime
xz -0c '中文 file' | xzcat > unxz.out
lzma -0c '中文 file' | lzcat > unlzma.out
bzip2 -1c '中文 file' | bzcat > bunzip.out
gzip -nc '中文 file' | zcat > gunzip.out
tar -cf - '中文 file' | tar -xf - -C untar
zip data.zip '中文 file'
unzip data.zip -d unzip
7z a data.7z '中文 file'
7z x data.7z -oun7z
zstd -c '中文 file' | unzstd -c > zstd.out
zstd -c '中文 file' | zstdcat > zcat.out
lz4 -c '中文 file' | lz4 -dc > lz4.out
brotli -c '中文 file' | brotli -dc > brotli.out
printf 'old\\n' > change
printf '%s\\n' '--- change' '+++ change' '@@ -1 +1 @@' '-old' '+new' | patch -p0 > plan
rg --no-config -F new change > hit
fd --no-ignore -0 '^change$' | xargs -0 cat > found
bat --no-config --paging=never --color=never --style=plain change > shown
tar --zstd -cf - '中文 file' | tar -xf - -C untzst
tar -cf - '中文 file' | lz4 -c | lz4 -dc | tar -xf - -C untlz4
tar -cf - '中文 file' | brotli -c | brotli -dc | tar -xf - -C untbr
"""
    entry = tmp / "entry.sh"
    entry.write_text(code, encoding="utf8")
    expected_out = None
    for sub in ("0", "1"):
        for mode in ("file", "-c", "--standby"):
            d = tmp / (mode + sub)
            d.mkdir()
            env["FLASH_SH_NO_INPROC"] = sub
            data = b""
            if mode == "file":
                args = [entry]
            elif mode == "-c":
                args = [mode, code]
            else:
                args = [mode]
                data = (
                    b"FSH1"
                    + struct.pack("<Q", 10000)
                    + field(str(d))
                    + field(code)
                    + struct.pack("<I", len(env))
                )
                data += b"".join(field(k) + field(v) for k, v in env.items())
            p = sp.run(
                [EXE, *args],
                cwd=d,
                env=env,
                input=data,
                capture_output=True,
                timeout=15,
            )
            assert not p.returncode and not p.stderr, (
                mode,
                p.returncode,
                p.stderr,
                p.stdout,
            )
            assert (d / "中文 file").read_bytes() == b"a\0b" and (
                d / "xx01"
            ).read_bytes() == b"b\n\0\0"
            assert (d / "paged").read_bytes() == b"x\r\ny\0"
            assert (d / "aligned").read_bytes() == "中文  1\nx     2\n".encode()
            assert (d / "decoded").read_bytes() == b"a\0b"
            assert (d / "utf8").read_bytes() == "中文".encode()
            assert (d / "mime").read_bytes() == b"text/plain\n"
            for name in ("hit", "found", "shown"):
                assert (d / name).read_bytes().replace(b"\r\n",b"\n") == b"new\n", name
            for result in ("unxz.out", "unlzma.out", "bunzip.out", "gunzip.out", "untar/中文 file", "unzip/中文 file", "un7z/中文 file", "untzst/中文 file", "untlz4/中文 file", "untbr/中文 file", "zstd.out", "zcat.out", "lz4.out", "brotli.out"):
                assert (d / result).read_bytes() == b"a\0b", (mode, sub, result)
            current = (
                p.stdout.removeprefix(b"FSHR"),
                {x.relative_to(d): x.read_bytes() for x in d.rglob("*")
                 if x.is_file() and x.name not in ("data.zip", "data.7z")},
            )
            if expected_out is None:
                expected_out = current
            assert current == expected_out, (mode, current, expected_out)
    # Close the read end before launch so even small writes deterministically fail.
    rd, wr = os.pipe()
    os.close(rd)
    with os.fdopen(wr, "wb") as sink:
        for n in names:
            proc = sp.run(
                [BIN / (n + ".exe"), "--help"], cwd=tmp, env=env, stdout=sink, stderr=sp.PIPE, timeout=5
            )
            if n == "rsync":
                # oc-rsync reports a closed output pipe as an ordinary I/O error.
                assert proc.returncode == 1 and not proc.stderr, proc
            else:
                assert proc.returncode == (0 if n in {"less","rg","fd","bat"} else 141), (n, proc.returncode)
            if n in {"xz","unxz","xzcat","lzma","unlzma","lzcat","bzip2","bunzip2","bzcat","zcat","zstd","unzstd","zstdcat","lz4","brotli"}:
                assert proc.stderr, n
    with Console.open([str(BIN / "csplit.exe"), "-", "/missing/"], tmp, env) as tty:
        deadline = time.monotonic() + 5
        while not (tmp / "xx00").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        assert (tmp / "xx00").exists()
        tty.keys(b"\x03")
        exitcode = tty.exit_code()
        assert exitcode == 130, (
            exitcode,
            tty.raw_output()[-160:],
            (tmp / "xx00").exists(),
        )
        assert not (tmp / "xx00").exists()
    print("Broken pipes and ConPTY Ctrl+C cleanup passed")
    print(
        len(commands),
        "commands, PATH precedence, doctor, empty PATH and six shell runs passed",
    )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    with tempfile.TemporaryDirectory(prefix="fsh 组件 ") as d:
        sources(Path(d))
        exercise(Path(d))
