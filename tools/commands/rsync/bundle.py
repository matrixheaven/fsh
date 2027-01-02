"""Source and license companion for the standalone Windows program."""

import gzip
import hashlib
import io
import os
from pathlib import Path
import subprocess
import tarfile
import tomllib


def bundle(src, out, here, env):
    lock = tomllib.loads((src / "Cargo.lock").read_text("utf8"))
    sums = {
        (p["name"], p["version"]): p["checksum"]
        for p in lock["package"]
        if "checksum" in p
    }
    cache = (
        Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
    )
    tree = subprocess.check_output(
        [
            "cargo",
            "tree",
            "--locked",
            "-p",
            "bin",
            "--prefix",
            "none",
            "-e",
            "normal,build",
        ]
        + (["--offline"] if env.get("FSH_BUILD_OFFLINE") == "1" else []),
        cwd=src,
        env=env,
        encoding="utf8",
    )
    crates = set()
    for line in tree.splitlines():
        name, version, *_ = line.split()
        key = (name, version.removeprefix("v"))
        if key in sums:
            crates.add(key)
        elif " (" not in line:
            raise ValueError(line)
    if not crates or any(name == "libz-ng-sys" for name, _ in crates):
        raise ValueError("unexpected dependency graph")

    def normalize(info):
        info.mtime = 0
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        return info

    with tarfile.open(out / "rsync-source.tar.xz", "w:xz", preset=1) as tar:
        for path in sorted(src.iterdir()):
            if path.name not in {".git", "rsync.res", "target"}:
                tar.add(path, "oc-rsync/" + path.name, filter=normalize)
        for name in (
            "build.py",
            "bundle.py",
            "README.md",
            "windows-local.patch",
            "COPYING",
        ):
            tar.add(here / name, "fsh/" + name, filter=normalize)
        for key in sorted(crates):
            stem = "-".join(key)
            for file in cache.glob("*/" + stem + ".crate"):
                data = file.read_bytes()
                if hashlib.sha256(data).hexdigest() == sums[key]:
                    break
            else:
                raise ValueError("missing locked crate " + stem)
            raw = gzip.decompress(data)
            info = tarfile.TarInfo("dependencies/" + stem + ".tar")
            info.size = len(raw)
            tar.addfile(info, io.BytesIO(raw))
    print(len(crates), "locked dependency sources included")
