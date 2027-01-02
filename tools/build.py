"""Build the standalone image and optionally stage an isolated PATH fixture."""

import argparse
import os
import json
import hashlib
from pathlib import Path
import shutil
import subprocess as sp

root = Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
parser.add_argument("--test", action="store_true")
parser.add_argument(
    "--stage-shell",
    type=Path,
    help="Build an isolated target/test-install tree with all commands",
)
parser.add_argument(
    "--all-tools",
    action="store_true",
    help="Include opt-in components in the test tree",
)
args = parser.parse_args()
if "ZSTD_SYS_USE_PKG_CONFIG" in os.environ:
    raise ValueError("unset ZSTD_SYS_USE_PKG_CONFIG to build the pinned static Zstandard library")
names = (root / "tools.txt").read_text("utf8").split()
if 'const BUILTIN_APPLETS: &str = "' + " ".join(names) + '";' not in (
    root / "src/applets/mod.rs"
).read_text("utf8"):
    raise ValueError("tools.txt does not match command dispatch")
sp.run(
    ["cargo", "test" if args.test else "build", "--locked", "--release", "-j", "2"]
    + (["--", "--test-threads=1"] if args.test else []),
    cwd=root,
    check=True,
)
if not args.test:
    suffix = ".exe" if os.name == "nt" else ""
    components = json.loads((root / "components.json").read_text("utf8"))
    if os.name == "nt":
        import sys
        sp.run([sys.executable, root / "commands/less/build.py"], check=True)
        if args.all_tools or not args.stage_shell:
            from upstream import stage
            stage(root)
            sp.run([sys.executable, "-B", root / "commands/rsync/build.py"], check=True)
        else:
            components = [g for g in components if not g.get("upstream") and g["payload"] != "rsync"]
    else:
        components = [g for g in components if g.get("platform") != "windows"]
    for group in components:
        payload = group["payload"] + suffix
        shutil.copy2(root / "target/release" / payload, root / "target" / payload)

    seal = {}
    for group in components:
        file = root / "target" / (group["payload"] + suffix)
        seal[file.name] = hashlib.sha256(file.read_bytes()).hexdigest()
    if not args.stage_shell or args.all_tools:
        if os.name == "nt":
            companion = root / "target/rsync-source.tar.xz"
            seal[companion.name] = hashlib.sha256(companion.read_bytes()).hexdigest()
        (root / "target/payloads.json").write_text(json.dumps(seal), encoding="ascii")

    if args.stage_shell:
        install = root / "target" / ("test-all" if args.all_tools else "test-install")
        bin_dir = install / "bin"
        bin_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(args.stage_shell, install / ("fsh" + suffix))
        entries = []
        for group in components:
            if not group["default"] and not args.all_tools:
                continue
            image = bin_dir / (group["payload"] + suffix)
            image.unlink(missing_ok=True)
            shutil.copy2(root / "target" / image.name, image)
            commands = group["commands"]
            for name in names if commands == "tools.txt" else commands:
                entries.append(name)
                if group["kind"] == "shared":
                    link = bin_dir / (name + suffix)
                    link.unlink(missing_ok=True)
                    link.hardlink_to(image)
        (install / "commands.txt").write_text(
            "\n".join(entries) + "\n", encoding="ascii"
        )
        print(bin_dir)
