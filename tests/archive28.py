"""S245–248. Offline archive interop, no PATH dependencies."""

import io
import os
from pathlib import Path
import tarfile
import zipfile
import warnings


def exercise(run, cases):
    def call(name, args, data=b"", bad=False):
        rc, out, err = run(name, args, data)
        assert bool(rc) == bad and (not bad or err), (name, args, rc, out[:100], err)
        cases[name] = cases.get(name, 0) + 1
        return out

    root = Path("archives")
    root.mkdir()
    old = Path.cwd()
    os.chdir(root)
    try:
        path = Path("资料 空格") / ("long" * 32) / "测试.bin"
        path.parent.mkdir(parents=True)
        (path.parent / "empty").mkdir()
        data = b"example\0\r\n" * 2048
        path.write_bytes(data)
        stamp = 1700000000
        os.utime(path, (stamp, stamp))
        folder = path.parts[0]
        for ext in ("tar", "tar.gz", "tar.xz", "tar.bz2", "zip", "7z"):
            name = "test." + ext
            dest = "out." + ext
            cmd = "tar" if ext.startswith("tar") else ext
            create = {
                "tar": ["-cf", name, folder],
                "zip": ["-r", name, folder],
                "7z": ["a", name, folder],
            }[cmd]
            call(cmd, create)
            raw = Path(name).read_bytes()
            call(cmd, create, bad=True)
            assert Path(name).read_bytes() == raw
            if cmd == "tar":
                with tarfile.open(name) as t:
                    assert t.extractfile(path.as_posix()).read() == data
                assert path.as_posix().encode() in call("tar", ["-tf", "-"], raw)
                call("tar", ["-xf", "-", "-C", dest], raw)
                call("tar", ["-xf", "-", "-C", "broken"], raw[:-11], True)
            elif cmd == "zip":
                with zipfile.ZipFile(name) as z:
                    assert z.read(path.as_posix()) == data
                assert path.as_posix().encode() in call("unzip", ["-l", name])
                call("unzip", ["-t", name])
                call("unzip", ["-", "-d", dest], raw)
            else:
                assert path.as_posix().encode() in call("7z", ["l", name])
                call("7z", ["t", name])
                call("7z", ["x", name, "-o" + dest])
                call("7z", ["x", "-", "-obroken"], raw[:40], True)
                rc, out, err = run("7z", ["x", name, "-pDUMMY_PASSWORD"])
                assert rc and b"DUMMY_PASSWORD" not in out + err
            copy = Path(dest) / path
            assert copy.read_bytes() == data and (copy.parent / "empty").is_dir()
            assert abs(copy.stat().st_mtime - stamp) <= 2, (ext, copy.stat().st_mtime)
        assert not Path("broken").exists()
        packed = call("tar", ["-cf", "-", "-C", folder, "."])
        assert path.name.encode() in call("tar", ["-tf", "-"], packed)
        outside = Path("outside")
        outside.write_bytes(b"sentinel")
        dst = Path("dest")
        dst.mkdir()
        protected = dst / "existing"
        protected.write_bytes(b"kept")

        def unchanged():
            assert protected.read_bytes() == b"kept" and list(dst.iterdir()) == [
                protected
            ]
            assert outside.read_bytes() == b"sentinel"

        def zipped(*names):
            buf = io.BytesIO()
            with warnings.catch_warnings(), zipfile.ZipFile(buf, "w") as z:
                warnings.simplefilter("ignore", UserWarning)
                for n in names:
                    z.writestr(n, b"new")
            return buf.getvalue()

        for name in [
            "/absolute",
            "C:/absolute",
            "C:relative",
            r"\\server\share",
            "../outside",
            "a/../../outside",
            r"..\outside",
            "NUL.txt",
            "COM¹",
            "file:ads",
            "tail.",
            "tail ",
            "x/" * 49 + "x",
            "EXISTING",
            "existing",
            "existing/a",
        ]:
            call("unzip", ["-o", "-", "-d", "dest"], zipped("existing", name), True)
            unchanged()
        os.link("outside", "alias")
        call("tar", ["-cf", "links.tar", "outside", "alias"])
        with tarfile.open("links.tar") as archive:
            assert archive.getmember("alias").islnk()
        call("tar", ["-xf", "links.tar", "-C", "links"])
        assert Path("links/alias").samefile("links/outside")
        assert not Path("links/alias").samefile("outside")
        for kind in (tarfile.SYMTYPE, tarfile.LNKTYPE):
            buf = io.BytesIO()
            with tarfile.open(fileobj=buf, mode="w") as a:
                item = tarfile.TarInfo("link")
                item.type = kind
                item.linkname = "../outside"
                a.addfile(item)
            assert b"link" in call("tar", ["-tf", "-"], buf.getvalue())
            call("tar", ["-xf", "-", "-C", "dest"], buf.getvalue(), True)
            unchanged()
        raw = zipped("existing", "other")
        for bad in [
            raw[:-10],
            raw.replace(b"new", b"bad"),
            raw.replace(b"PK\x05\x06\0\0", b"PK\x05\x06\x01\0"),
        ]:
            call("unzip", ["-o", "-", "-d", "dest"], bad, True)
            unchanged()
        with zipfile.ZipFile("bzip.zip", "w", zipfile.ZIP_BZIP2) as z:
            z.writestr("existing", b"new")
        call("unzip", ["-o", "bzip.zip", "-d", "dest"], bad=True)
        unchanged()
        with zipfile.ZipFile("large.zip", "w") as z:
            with z.open("existing", "w", force_zip64=True) as f:
                f.write(data)
        old_limit = zipfile.ZIP64_LIMIT
        try:
            zipfile.ZIP64_LIMIT = 1
            with zipfile.ZipFile("full64.zip", "w") as z:
                z.writestr("file", data)
        finally:
            zipfile.ZIP64_LIMIT = old_limit
        call("unzip", ["full64.zip", "-d", "full64"])
        assert Path("full64/file").read_bytes() == data
        call("unzip", ["large.zip", "-d", "dest"], bad=True)
        call("unzip", ["-n", "large.zip", "-d", "dest"])
        unchanged()
        call("unzip", ["-o", "large.zip", "-d", "dest"])
        assert protected.read_bytes() == data
    finally:
        os.chdir(old)
