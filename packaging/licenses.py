"""Regenerate third-party notices for the locked source trees, entirely offline."""

import argparse
import json
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def inventory(root):
    data = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"],
            cwd=root,
        )
    )
    return {(p["name"], p["version"]): p for p in data["packages"] if p["source"]}


def render(root, projects, check):
    packages = {}
    owners = defaultdict(list)
    for name, source in projects:
        for k, p in inventory(source).items():
            packages[k] = p
            owners[k].append(name)
    table = [
        "# 第三方 Rust 组件许可清单",
        "",
        "按各仓库 Cargo.lock 汇总，包括平台专用、构建时和可选依赖。实际链接范围用 cargo tree --locked -e normal --target 目标三元组 核对。",
        "constant_time_eq 采用 MIT-0，lzma-rust2 和 sevenz-rust2 采用 Apache-2.0，libbz2-rs-sys 采用 bzip2-1.0.6，Zstandard 和 Brotli 相关组件采用随包 BSD 条款，brotli 另附 MIT。其余选用 MIT 许可。encoding_rs 另附 WHATWG BSD-3-Clause。unicode-ident 另附 Unicode-3.0。见[完整声明](THIRD_PARTY_LICENSE_TEXTS.txt)。",
        "",
        "独立程序 less 710 使用 Less License，附带 regexp.c 声明。见[随包来源和许可](https://github.com/matrixheaven/fsh/blob/main/tools/commands/less/NOTICE)及安装目录 SOURCES.txt。",
        "",
        "| crate | 版本 | 所属仓库 | 许可表达式 | 上游 |",
        "|---|---|---|---|---|",
    ]
    texts = defaultdict(list)
    sources = []
    for key, p in sorted(packages.items()):
        name, version = key
        folder = Path(p["manifest_path"]).parent
        assert p["license"] in (
            "BSD-3-Clause",
            "BSD-3-Clause AND BSD-2-Clause",
            "BSD-3-Clause AND MIT",
            "BSD-3-Clause/MIT",
            "Apache-2.0",
            "bzip2-1.0.6",
            "MIT",
            "MIT/Apache-2.0",
            "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
            "CC0-1.0 OR MIT-0 OR Apache-2.0",
            "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
            "(Apache-2.0 OR MIT) AND BSD-3-Clause",
            "MIT OR Apache-2.0",
            "Apache-2.0 OR MIT",
            "Unlicense OR MIT",
            "0BSD OR MIT OR Apache-2.0",
            "MIT OR Zlib OR Apache-2.0",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
        ), key
        filename = {
            "lzma-rust2": "LICENSE",
            "sevenz-rust2": "LICENSE",
            "r-efi": "AUTHORS",
            "constant_time_eq": "LICENSE-MIT0",
            **dict.fromkeys(("cfg_aliases", "nix", "tokio", "slab", "zip"), "LICENSE"),
            "libbz2-rs-sys": "LICENSE",
            "twox-hash": "LICENSE.txt",
            "lz4_flex": "LICENSE",
            "brotli": "LICENSE.BSD-3-Clause",
            **dict.fromkeys(("brotli-decompressor", "alloc-no-stdlib", "zstd", "zstd-safe", "zstd-sys"), "LICENSE"),
            "simd-adler32": "LICENSE.md",
            "ed25519-compact": "LICENSE",
            "data-encoding": "LICENSE",
            "miniz_oxide": "LICENSE-MIT.md",
        }.get(name, "LICENSE-MIT")
        if name == "alloc-stdlib":
            # Its crate omits the workspace LICENSE. The exact upstream revision
            # has the same file as the locked alloc-no-stdlib package.
            import hashlib
            base = packages["alloc-no-stdlib", "3.0.0"]
            folder = Path(base["manifest_path"]).parent
            filename = "LICENSE"
            assert version == "0.3.0" and hashlib.sha256((folder / filename).read_bytes()).hexdigest() == (
                "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"
            )
        text = (folder / filename).read_text("utf8").strip()
        if name in ("lzma-rust2", "sevenz-rust2"):
            assert p["license"] == "Apache-2.0" and "Apache License" in text, key
        elif p["license"].startswith("BSD-3-Clause"):
            assert "Redistribution and use" in text, key
            if name == "brotli":
                text += "\n\n" + (folder / "LICENSE.MIT").read_text("utf8").strip()
            elif name == "zstd-sys":
                for extra in ("LICENSE.BSD-3-Clause", "LICENSE.BSD-2-Clause", "zstd/LICENSE"):
                    text += "\n\n" + (folder / extra).read_text("utf8").strip()
        elif name == "libbz2-rs-sys":
            assert p["license"] == "bzip2-1.0.6" and "Julian R Seward" in text, key
        else:
            assert "MIT" in p["license"] and "Permission is hereby granted" in text, key
        if "AND BSD-3-Clause" in p["license"]:
            assert name == "encoding_rs"
            text += "\n\n" + (folder / "LICENSE-WHATWG").read_text("utf8").strip()
        if "Unicode-3.0" in p["license"]:
            text += "\n\n" + (folder / "LICENSE-UNICODE").read_text("utf8").strip()
        texts[text].append(f"{name} {version}")
        upstream = p["repository"] or p["homepage"]
        if not upstream:
            raise SystemExit(f"Missing upstream URL for {name} {version}")
        owner = ", ".join(owners[key])
        table.append(f"| {name} | {version} | {owner} | {p['license']} | {upstream} |")
        sources.append(f"{name} {version} [{owner}] {upstream}")
    body = [
        "Third-party licenses for " + ", ".join(k for k, _ in projects),
        f"{len(packages)} registry packages, including build and target-specific dependencies.",
        "",
        "Upstream sources by crate, version and consuming project",
        *sources,
    ]
    for text, names in texts.items():
        body.extend(["", "=" * 78, "Used by: " + ", ".join(names), "-" * 78, text])
    for name, lines in [
        ("THIRD_PARTY_LICENSES.md", table),
        ("THIRD_PARTY_LICENSE_TEXTS.txt", body),
    ]:
        out = root / name
        content = (
            "\n".join(line.rstrip() for line in "\n".join(lines).splitlines()) + "\n"
        )
        if check:
            if content != out.read_text("utf8"):
                raise SystemExit(f"Stale attribution: {out}")
        else:
            out.write_text(content, encoding="utf8", newline="\n")
    print(root.name, len(packages), "locked registry packages")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tools", type=Path, default=ROOT / "tools")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    tools = [("fsh-tools", args.tools)]
    render(args.tools, tools, args.check)
    render(ROOT, [("fsh", ROOT), *tools], args.check)
