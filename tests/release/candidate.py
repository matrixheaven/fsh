"""Stage and independently verify release candidate payloads."""

import argparse
import hashlib
import json
import os
import platform
import posixpath
import re
import shutil
import subprocess
import tomllib
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[2]
DOCS = (
    "LICENSE",
    "NOTICE",
    "THIRD_PARTY_LICENSES.md",
    "THIRD_PARTY_LICENSE_TEXTS.txt",
    "CHANGELOG.md",
    "README.md",
    "README.en.md",
    "SECURITY.md",
    "CONTRIBUTING.md",
    "docs/README.md",
    "docs/SETUP.md",
    "docs/SHELL-OPTIONS.md",
    "docs/MODERN_TERMINAL.md",
    "docs/TERMINAL-MATRIX.md",
    "docs/ROADMAP.md",
    "docs/ROADMAP-v2.8.md",
    "docs/compat/README.md",
    "docs/compat/final-v2.8.md",
    "tools/README.md",
    "tools/commands/README.md",
    "tools/tools.txt",
    "tools/components.json",
    "catalog/README.md",
    "completions/README.md",
    "completions/PACKAGES.md",
)
TARGETS = {"x86_64-pc-windows-msvc": "fsh.exe", "x86_64-unknown-linux-gnu": "flash-sh"}


def check_output(argv):
    return subprocess.check_output(
        argv,
        cwd=ROOT,
        text=True,
        timeout=20,
        errors="replace",
        stderr=subprocess.STDOUT,
    ).strip()


def info(file):
    return {
        "bytes": file.stat().st_size,
        "sha256": hashlib.sha256(file.read_bytes()).hexdigest(),
    }


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def version_info(binary, version, product="fsh"):
    command = """
    $v = (Get-Item -LiteralPath $env:FSH_AUDIT_BINARY).VersionInfo
    [ordered]@{
        product=$v.ProductName
        description=$v.FileDescription
        original=$v.OriginalFilename
        product_text=$v.ProductVersion
        file_text=$v.FileVersion
        file_numeric=$v.FileVersionRaw.ToString()
        product_numeric=$v.ProductVersionRaw.ToString()
        prerelease=$v.IsPreRelease
    } | ConvertTo-Json -Compress
    """
    raw = subprocess.check_output(
        ["pwsh", "-NoProfile", "-NonInteractive", "-Command", command],
        env=dict(os.environ, FSH_AUDIT_BINARY=str(binary.resolve(strict=True))),
        timeout=20,
    )
    observed = json.loads(raw)
    numeric = re.split("[-+]", version, 1)[0] + ".0"
    require(
        observed["product"] == product
        and observed["original"] == product + ".exe"
        and observed["description"]
        and observed["product_text"] == observed["file_text"] == version
        and observed["file_numeric"] == observed["product_numeric"] == numeric
        and observed["prerelease"] == ("-" in version.split("+")[0]),
        f"PE version mismatch: {observed}",
    )
    return observed


LOCAL_LINK = re.compile(r"(\[[^\]\n]*\]\()([^#():\s]+)(#[^)\n]*)?\)")


def prepare_docs(directory, docs, commit):
    # Keep user guides local. Pin code and raw benchmark links to this
    # checkout instead of shipping a partial source tree with broken links.
    for name in docs:
        target = directory / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if not name.endswith(".md"):
            shutil.copy2(ROOT / name, target)
            continue

        def rewrite(match, name=name):
            prefix, link, fragment = match.groups()
            path = posixpath.normpath(posixpath.join(posixpath.dirname(name), link))
            if path in docs:
                return match.group()
            if path + "/README.md" in docs:
                return prefix + link.rstrip("/") + "/README.md" + (fragment or "") + ")"
            require(
                not path.startswith(("/", "../")),
                f"Escaping documentation link: {link} in {name}",
            )
            kind = "tree" if (ROOT / path).is_dir() else "blob"
            url = f"https://github.com/matrixheaven/fsh/{kind}/{commit}/{quote(path)}"
            return prefix + url + (fragment or "") + ")"

        text = LOCAL_LINK.sub(rewrite, (ROOT / name).read_text(encoding="utf8"))
        target.write_text(text, encoding="utf8", newline="\n")


def verify(directory):
    manifest = json.loads((directory / "manifest.json").read_text(encoding="utf-8"))
    relative = sorted(
        p.relative_to(directory).as_posix() for p in directory.rglob("*") if p.is_file()
    )
    require(
        relative == sorted([*manifest["files"], "manifest.json"]),
        "Candidate file list changed",
    )
    for name, expected in manifest["files"].items():
        observed = info(directory / name)
        require(
            observed == expected,
            f"Candidate file changed ({name}): {observed}, expected {expected}",
        )
    for name in manifest["files"]:
        if name.endswith(".md"):
            for _, link, _ in LOCAL_LINK.findall(
                (directory / name).read_text(encoding="utf8")
            ):
                path = posixpath.normpath(posixpath.join(posixpath.dirname(name), link))
                require(
                    path in manifest["files"], f"Broken local link in {name}: {link}"
                )
    if manifest.get("pe") and os.name == "nt":
        require(
            version_info(directory / manifest["binary"], manifest["version"])
            == manifest["pe"],
            "PE metadata differs from candidate",
        )
    print(
        json.dumps(
            {
                "target": manifest["target"],
                "commit": manifest["commit"],
                "version": manifest["version"],
                "binary": manifest["files"][manifest["binary"]],
            }
        )
    )


def stage(args):
    executable = args.from_binary.resolve(strict=True)
    directory = args.directory.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    require(
        not any(directory.iterdir()),
        f"Choose an empty candidate directory: {directory}",
    )
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))[
        "package"
    ]["version"]
    windows = args.target.endswith("-msvc")
    name = TARGETS[args.target]
    binary = directory / name
    shutil.copy2(executable, binary)
    version_line = check_output([str(binary), "--version"])
    require(
        version_line.split()[:2] == ["flash-sh", version],
        f"Incorrect candidate version: {version_line}",
    )
    if windows:
        if not args.dumpbin:
            raise SystemExit("Windows candidate audit requires --dumpbin.")
        imports = check_output(
            [str(args.dumpbin.resolve(strict=True)), "/dependents", str(binary)]
        )
        dependencies = sorted(
            set(
                re.findall(
                    r"^\s+([\w.-]+\.dll)\s*$", imports, re.MULTILINE | re.IGNORECASE
                )
            ),
            key=str.lower,
        )
        require(dependencies, f"No PE imports found in dumpbin output: {imports}")
        system_dlls = {
            "bcrypt.dll",
            "bcryptprimitives.dll",
            "kernel32.dll",
            "ntdll.dll",
            "advapi32.dll",
            "userenv.dll",
            "ws2_32.dll",
            "kernelbase.dll",
            "ucrtbase.dll",
            "ole32.dll",
            "shell32.dll",
            "user32.dll",
        }
        extra = [
            dll
            for dll in dependencies
            if dll.lower() not in system_dlls
            and not dll.lower().startswith("api-ms-win-")
        ]
        require(not extra, f"Unexpected runtime DLLs: {extra}")
    else:
        dependencies = check_output(["ldd", str(binary)]).splitlines()
        require(
            dependencies and not any("not found" in line for line in dependencies),
            f"Unresolved ELF dependencies: {dependencies}",
        )
    commit = check_output(["git", "rev-parse", "HEAD"])
    docs = DOCS + (("install.ps1", "packaging/Get-Selection.ps1") if windows else ())
    prepare_docs(directory, docs, commit)
    files = sorted(
        p.relative_to(directory).as_posix() for p in directory.rglob("*") if p.is_file()
    )
    manifest = {
        "schema": 1,
        "target": args.target,
        "commit": commit,
        "pe": version_info(binary, version) if windows else None,
        "clean_source": not bool(check_output(["git", "status", "--porcelain"])),
        "rustc": check_output(["rustc", "-vV"]),
        "host": platform.platform(),
        "version": version,
        "version_line": version_line,
        "binary": binary.name,
        "dependencies": dependencies,
        "files": {file: info(directory / file) for file in files},
    }
    (directory / "manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    verify(directory)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--from-binary", type=Path)
    parser.add_argument("--target", choices=TARGETS)
    parser.add_argument("--dumpbin", type=Path)
    args = parser.parse_args()
    if args.from_binary:
        if not args.target:
            parser.error("--from-binary requires --target")
        stage(args)
    else:
        verify(args.directory)


if __name__ == "__main__":
    main()
