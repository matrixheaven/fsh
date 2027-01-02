"""Build genuine upstream less offline in a fresh MSVC work directory."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tarfile
import tempfile

root = Path(__file__).resolve().parents[2]
registry = json.loads((root / "sources.json").read_text("utf8"))
asset = next(a for a in registry["assets"] if a["path"] == "commands/less/less-710.tar.gz")
archive = root / asset["path"]
if hashlib.sha256(archive.read_bytes()).hexdigest() != asset["sha256"]:
    raise ValueError("less archive checksum mismatch")

vswhere = (
    Path(os.environ["ProgramFiles(x86)"])
    / "Microsoft Visual Studio/Installer/vswhere.exe"
)
vs = sp.check_output(
    [
        vswhere,
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
        "installationPath",
        "-utf8",
    ],
    encoding="utf8",
).strip()
vcvars = Path(vs, "VC/Auxiliary/Build/vcvars64.bat").resolve(strict=True)
version = registry["version"]
numeric = ",".join(str(int(x)) for x in version.split(".")) + ",0"
with tempfile.TemporaryDirectory(dir=root / "target") as tmp:
    with tarfile.open(archive) as tar:
        tar.extractall(tmp, filter="data")
    src = Path(tmp) / "less-710"
    (src / "less.rc").write_text(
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
   VALUE "FileDescription", "less 710 (Mark Nudelman)\0"
   VALUE "OriginalFilename", "less.exe\0"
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
    (src / "compile.cmd").write_text(
        '@echo off\ncall "%FSH_VCVARS%" >nul || exit /b 1\n'
        "rc /nologo less.rc || exit /b 1\n"
        'nmake /nologo -f Makefile.wnm "LDFLAGS=/nologo /subsystem:console /incremental:no /Brepro" "LIBS=user32.lib shell32.lib less.res"\n',
        encoding="ascii",
    )
    sp.run(
        ["cmd.exe", "/d", "/c", "compile.cmd"],
        cwd=src,
        env=dict(os.environ, FSH_VCVARS=str(vcvars)),
        check=True,
    )
    shutil.copyfile(src / "less.exe", root / "target/release/less.exe")
