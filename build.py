"""Stage the pinned compatibility runtime without modifying the fsh checkout."""

import argparse
import io
import os
from pathlib import Path
import shutil
import subprocess as sp
import zipfile

REV = "ee2f4ae900d5b0c95159acf011cd30072536a01c"
root = Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
parser.add_argument("--shell", type=Path, default=root.parent / "fsh")
parser.add_argument("--test", action="store_true")
parser.add_argument(
    "--stage-shell",
    type=Path,
    help="Build an isolated target/test-install tree with all commands",
)
args = parser.parse_args()
stage = root / "target" / "runtime"
stage.mkdir(parents=True, exist_ok=True)
# The original shell owns the process, encoding, regex and I/O support used by these sources.
data = sp.check_output(
    [
        "git",
        "-C",
        args.shell,
        "archive",
        "--format=zip",
        REV,
        "src",
        "build.rs",
        "completions",
        ".cargo",
        ":(exclude)src/applets",
    ]
)
with zipfile.ZipFile(io.BytesIO(data)) as archive:
    archive.extractall(stage)
shutil.copytree(root / "src", stage / "src", dirs_exist_ok=True)
for name in ["Cargo.toml", "Cargo.lock"]:
    shutil.copyfile(root / name, stage / name)
shell = stage / "src/shell.rs"
s = shell.read_text("utf8")
assert "EXE.get_or_init(|| std::env::current_exe()" in s
s = s.replace(
    "EXE.get_or_init(|| std::env::current_exe()",
    "EXE.get_or_init(|| crate::shell_program()",
)
s = (
    s[: s.index("        // Explicit, trusted fallback directories only.")]
    + s[s.index("        let no_auto_home =") :]
)
shell.write_text(s, encoding="utf8")
for name, export in [("mod.rs", "completion"), ("completion.rs", "cli")]:
    interactive = stage / "src/interactive" / name
    interactive.write_text(
        interactive.read_text("utf8").replace(
            f"pub(crate) use {export}::completion_cli;", ""
        ),
        encoding="utf8",
    )
names = (root / "tools.txt").read_text("utf8").split()
if 'const BUILTIN_APPLETS: &str = "' + " ".join(names) + '";' not in (
    root / "src/applets/mod.rs"
).read_text("utf8"):
    raise ValueError("tools.txt does not match command dispatch")
sp.run(
    ["cargo", "test" if args.test else "build", "--locked", "--release", "-j", "2"]
    + (["applets::", "--", "--test-threads=1"] if args.test else []),
    cwd=stage,
    check=True,
)
if not args.test:
    suffix = ".exe" if os.name == "nt" else ""
    shutil.copy2(
        stage / "target/release" / ("fsh-tools" + suffix),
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
