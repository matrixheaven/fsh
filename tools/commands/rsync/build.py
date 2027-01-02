"""Build an independent, patched oc-rsync. Never use an installed rsync."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import zipfile

here = Path(__file__).resolve().parent
root = here.parents[1]
out = root / "target"
archive = here / "rsync-064.zip"
if hashlib.sha256(archive.read_bytes()).hexdigest() != "9b4b9865cf1e48b1116f75a1167d47aaa21781a135230810cbaa82d19adb359f":
    raise ValueError("oc-rsync v0.6.4 source archive mismatch")
offline = os.environ.get("FSH_BUILD_OFFLINE") == "1"
version = json.loads((root / "sources.json").read_text("utf8"))["version"]
numeric = ",".join(str(int(x)) for x in version.split(".")) + ",0"
with tempfile.TemporaryDirectory(dir=out) as tmp:
    src = Path(tmp)
    with zipfile.ZipFile(archive) as z:
        z.extractall(src)
    if (src / "LICENSE").read_text("utf8") != (here / "COPYING").read_text("utf8"):
        raise ValueError("oc-rsync license mismatch")
    env = dict(
        os.environ,
        GIT_CEILING_DIRECTORIES=str(out),
        RUSTUP_TOOLCHAIN="stable",
        OC_RSYNC_BUILD_OVERRIDE="fsh-" + version,
        CARGO_TARGET_DIR=str(out / "rsync-build"),
        CARGO_PROFILE_RELEASE_LTO="false",
        CARGO_PROFILE_RELEASE_CODEGEN_UNITS="8",
        CARGO_PROFILE_RELEASE_OPT_LEVEL="s",
    )

    def run(*args):
        sp.run(args, cwd=src, env=env, check=True)

    run("git", "apply", here / "windows-local.patch")
    run("git", "apply", "--reverse", "--check", here / "windows-local.patch")
    # The source archive has no Git root. Resolve the upstream workspace
    # relative to crates/branding even if extracted inside another project.
    branding = src / "crates/branding/build.rs"
    original = 'run_git(manifest_dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)'
    text = branding.read_text("utf8")
    if text.count(original) != 1:
        raise ValueError("unexpected oc-rsync workspace discovery")
    branding.write_text(
        text.replace(original, "manifest_dir.ancestors().nth(2).map(Path::to_path_buf)"),
        encoding="utf8",
        newline="\n",
    )
    for name in ("compress", "protocol"):
        manifest = src / "crates" / name / "Cargo.toml"
        text = (
            manifest.read_text("utf8")
            .replace(', "zlib-ng"]', "]")
            .replace('default = ["zlib-ng"]', "default = []")
        )
        manifest.write_text(text, encoding="utf8", newline="\n")
    (src / "rsync.rc").write_text(
        rf"""
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "ProductName", "fsh-tools\0"
   VALUE "ProductVersion", "{version}\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "FileDescription", "oc-rsync 0.6.4 (Ofer Chen, fsh Windows patch)\0"
   VALUE "OriginalFilename", "rsync.exe\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
""",
        encoding="ascii",
    )

    sdk = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits/10/bin"
    compiler = sorted(sdk.glob("*/x64/rc.exe"))[-1]
    run(compiler, "/nologo", "rsync.rc")
    from bundle import bundle

    bundle(src, out, here, env)
    run(
        "cargo",
        "rustc",
        "--release",
        "--locked",
        "-j",
        "5",
        "--bin",
        "oc-rsync",
        *(["--offline"] if offline else []),
        "--",
        "-C",
        "link-arg=" + str(src / "rsync.res"),
    )
    (out / "release").mkdir(exist_ok=True)
    shutil.copyfile(out / "rsync-build/release/oc-rsync.exe", out / "release/rsync.exe")
