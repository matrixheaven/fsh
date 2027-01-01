"""Build the standalone image and optionally stage an isolated PATH fixture."""


import argparse
import os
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
args = parser.parse_args()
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
    shutil.copy2(
        root / "target/release" / ("fsh-tools" + suffix),
        root / "target" / ("fsh-tools" + suffix),
    )

    if args.stage_shell:
        install = root / "target" / "test-install"
        bin_dir = install / "bin"
        bin_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(args.stage_shell, install / ("fsh" + suffix))
        image = bin_dir / ("fsh-tools" + suffix)
        image.unlink(missing_ok=True)
        shutil.copy2(root / "target" / image.name, image)
        for name in names:
            link = bin_dir / (name + suffix)
            link.unlink(missing_ok=True)
            link.hardlink_to(image)
        print(bin_dir)
