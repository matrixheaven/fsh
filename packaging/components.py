"""Validate the offline bill of materials and generate the NSIS component table."""

import hashlib
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def validate_asset(row, base):
    """Only reviewed inputs can be listed, including non-Cargo redistribution."""
    required = (
        "owner",
        "url",
        "revision",
        "license",
        "notice",
        "changes",
        "source",
        "path",
        "sha256",
        "distribution",
    )
    if not all(isinstance(row.get(k), str) and row[k].strip() for k in required):
        raise ValueError("missing attribution or source terms")
    if row["kind"] not in {"port", "data", "binary", "native"}:
        raise ValueError("unknown asset class")
    for key in ("notice", "path"):
        p = (base / row[key]).resolve(strict=True)
        if not p.is_relative_to(base.resolve()) or not p.is_file():
            raise ValueError("unexpected asset location")
    if not (base / row["notice"]).read_text("utf8").strip():
        raise ValueError("empty notice")
    if sha(base / row["path"]) != row["sha256"]:
        raise ValueError("asset digest mismatch")


def inventory(tools):
    groups = json.loads((tools / "components.json").read_text("utf8"))
    names = set()
    images = set()
    for g in groups:
        image = g["payload"]
        if not re.fullmatch("[a-z][a-z0-9-]*", image) or image in images:
            raise ValueError("invalid payload")
        images.add(image)
        if g["commands"] == "tools.txt":
            g["commands"] = (tools / "tools.txt").read_text("ascii").split()
        if g["kind"] == "standalone":
            if g["commands"] != [image]:
                raise ValueError("standalone name mismatch")
        elif g["kind"] != "shared" or "-" not in image:
            raise ValueError("invalid shared image")
        if not g["commands"] or not g["dependencies"] or not g["source"]:
            raise ValueError("incomplete component")
        for file in g["source"].split(" + "):
            if not (tools / file).exists():
                raise ValueError("missing source " + file)
        for name in g["commands"]:
            if name in names or not re.fullmatch("(?:[a-z][a-z0-9]*|7z)", name):
                raise ValueError("duplicate or invalid command")
            names.add(name)
    return groups


def generate(tools, stage, version):
    groups = inventory(tools)
    registry = json.loads((tools / "sources.json").read_text("utf8"))
    if registry["version"] != version or not all(
        registry[k]
        for k in ("source", "owner", "changes", "distribution", "native", "crates")
    ):
        raise ValueError("unversioned source")
    expected = {"commands/less/less-710.tar.gz": "less"} if any(
        g["payload"] == "less" for g in groups
    ) else {}
    credits = []
    original = json.loads((tools / "upstream.json").read_text("utf8"))
    if set(original) != {g["payload"] for g in groups if g.get("upstream")}:
        raise ValueError("upstream payload mismatch")
    for name, row in original.items():
        if (row["changes"] != "none" or row["license"] != "MIT"
            or sha(stage / (name + ".exe")) != row["sha256"]
            or row["notice"] != f"commands/{name}/LICENSE-MIT"):
            raise ValueError("unexpected upstream payload " + name)
        notice = (tools / row["notice"]).read_text("utf8")
        if "Permission is hereby granted" not in notice:
            raise ValueError("incomplete notice " + name)
        credits.extend([f"{name} | {row['version']} | {row['owner']} | MIT | unmodified",
                        row["url"], row["archive"], notice])
    credits.extend(["rg | PCRE2 10.45 | BSD-3-Clause WITH PCRE2-exception",
                    "https://github.com/PCRE2Project/pcre2/blob/pcre2-10.45/LICENCE.md",
                    (tools / "commands/rg/LICENCE-PCRE2.md").read_text("utf8")])
    for asset in registry["assets"]:
        validate_asset(asset, tools)
        command = expected.pop(asset["path"], None)
        if not command or asset["kind"] != "port":
            raise ValueError("supply a deployment rule for " + asset["path"])
        if asset["revision"] != "710" or asset["notice"] != "commands/less/NOTICE":
            raise ValueError("unexpected less version or notice")
        credits.extend([
            f"{command} | {asset['revision']} | {asset['owner']} | {asset['license']}",
            asset["url"], asset["sha256"], asset["changes"], asset["source"],
            asset["distribution"], (tools / asset["notice"]).read_text("utf8"),
        ])
    if expected:
        raise ValueError("missing source and license for " + str(expected))
    for notice in ["NOTICE", "LICENSE", "THIRD_PARTY_LICENSE_TEXTS.txt"]:
        if not (stage / notice).read_text("utf8").strip():
            raise ValueError("empty " + notice)
    revision = subprocess.check_output(
        ["git", "-C", str(tools), "rev-parse", "HEAD"], text=True
    ).strip()
    if subprocess.check_output(["git", "-C", str(tools), "status", "--porcelain"]):
        revision += " (working tree)"
    sources = [
        f"fsh-tools {version} / {revision}",
        registry["owner"],
        registry["source"],
        registry["changes"],
        registry["distribution"],
        *registry["native"],
        "Crate versions, URLs and notices: THIRD_PARTY_LICENSE_TEXTS.txt",
        "Command | payload | layout | bytes per payload | SHA256 | source | direct dependencies",
    ]
    notices = (stage / "THIRD_PARTY_LICENSE_TEXTS.txt").read_text("utf8")
    for crate, (locked, url, users) in registry["crates"].items():
        if not url or f"{crate} {locked} [" not in notices:
            raise ValueError(f"incorrect crate version or missing source: {crate}")
        terms = {
            **dict.fromkeys(("zstd", "zstd-safe", "alloc-stdlib", "alloc-no-stdlib", "brotli-decompressor"), "BSD-3-Clause"),
            "zstd-sys": "BSD-3-Clause AND BSD-2-Clause",
            "brotli": "BSD-3-Clause AND MIT",
            "encoding_rs": "MIT AND BSD-3-Clause",
            "lzma-rust2": "Apache-2.0",
            "sevenz-rust2": "Apache-2.0",
            "libbz2-rs-sys": "bzip2-1.0.6",
        }.get(crate, "MIT")
        sources.insert(-1, f"{users} | {crate} {locked} | {terms} | unmodified | {url}")
    commands, sections, sizes, restore, extract = [], [], [], [], []
    seal = json.loads((tools / "target/payloads.json").read_text("utf8"))
    for g in groups:
        image = g["payload"]
        file = stage / (image + ".exe")
        if sha(tools / "target" / file.name) != seal[file.name]:
            raise ValueError("rebuild changed payload " + image)
        digest = sha(file)
        size = file.stat().st_size
        if image == "rsync":
            archive = tools / "target/rsync-source.tar.xz"
            source_sha = sha(archive)
            if seal[archive.name] != source_sha:
                raise ValueError("rsync source digest mismatch")
            shutil.copyfile(archive, stage / archive.name)
            (stage / "rsync-source.sha256").write_text(source_sha, encoding="ascii")
            extract.extend(["SetCompress off", "File rsync-source.tar.xz", "SetCompress auto", "File rsync-source.sha256"])
            credits.extend([
                "rsync | oc-rsync 0.6.4 | Ofer Chen and contributors | GPL-3.0-or-later",
                "https://github.com/oferchen/rsync/tree/94226093b02650dde1e6f264dbfdf9f00716a078",
                "Modified by fsh contributors 2027-01-02: Windows local file staging, miniz_oxide, PE resource.",
                "See rsync-source.tar.xz for patched source, build instructions, GPL and dependency notices.",
                "rsync-source.tar.xz SHA-256 " + source_sha,
            ])
            size += archive.stat().st_size
        label = image.replace("-", "_")
        sections.append(f'SectionGroup "$(group_{label})   {size:,} B"')
        sizes.append("StrCpy $1 0")
        for name in g["commands"]:
            commands.append(f"{name}|{image}|{digest}")
            sources.append(
                " | ".join(
                    [
                        name,
                        file.name,
                        g["kind"],
                        str(file.stat().st_size),
                        digest,
                        g["source"],
                        ", ".join(g["dependencies"]),
                    ]
                )
            )
            preset = "1 3" if g["default"] else "3"
            sections.append(f'!insertmacro Tool {name} "{preset}"')
            sizes.append(f"!insertmacro CountTool {name} {size}")
            restore.append(f"!insertmacro RestoreTool {name}")
        sections.append("SectionGroupEnd")
        extract.append(f'File "{file.name}"')
    for file, lines in [
        ("payloads.txt", commands),
        ("SOURCES.txt", sources + credits),
        ("commands.nsh", sections),
        ("sizes.nsh", sizes),
        ("restore.nsh", restore),
        ("extract.nsh", extract),
    ]:
        (stage / file).write_text(
            "\n".join(lines) + "\n", encoding="utf8", newline="\n"
        )


if __name__ == "__main__":
    generate(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
