"""Offline consistency checks for the three source trees. Run from any directory."""

import json
import posixpath
import re
import subprocess
import tomllib
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    return (ROOT / path).read_text("utf8")


def check_docs(files):
    pages = {p: read(p) for p in files if p.endswith(".md")}
    directories = {parent.as_posix() for p in files for parent in Path(p).parents}
    errors = []
    count = 0
    for name, text in pages.items():
        for link in re.findall(r"\]\(([^():\s]+)\)", text):
            path, _, anchor = unquote(link).partition("#")
            target = posixpath.normpath(posixpath.join(posixpath.dirname(name), path)) if path else name
            count += 1
            if target in directories:
                if not anchor:
                    continue
                target += "/README.md"
            if target not in files:
                errors.append(f"{name}: missing {link}")
            elif anchor and target in pages:
                page = pages[target]
                headings = {
                    re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-")
                    for title in re.findall(r"^#+ (.+)", page, re.M)
                }
                if anchor not in headings and f'id="{anchor}"' not in page:
                    errors.append(f"{name}: missing anchor {link}")
    if errors:
        raise SystemExit("\n".join(errors))
    print(len(pages), "Markdown files,", count, "local links")


def check_components(files):
    shell, tools = (tomllib.loads(read(p)) for p in ("Cargo.toml", "tools/Cargo.toml"))
    version = json.loads(read("tools/sources.json"))["version"]
    assert shell["package"]["version"] == tools["package"]["version"] == version
    for base, manifest in [(ROOT, shell), (ROOT / "tools", tools)]:
        assert (base / manifest["dependencies"]["fsh-runtime"]["path"]).resolve() == ROOT / "runtime"
    default = read("tools/tools.txt").split()
    entries = set()
    for group in json.loads(read("tools/components.json")):
        commands = default if group["commands"] == "tools.txt" else group["commands"]
        for name in commands:
            assert name not in entries, name
            entries.add(name)
            if not group["default"]:
                doc = f"tools/commands/{name}/README.md"
                assert doc in files and group["payload"] + ".exe" in read(doc), name
    inventory = json.loads(read("catalog/inventory.json"))
    assert set(inventory) == {Path(p).stem for p in files if p.startswith("catalog/packages/")}
    for name, row in inventory.items():
        manifest = json.loads(read(f"catalog/packages/{name}.json"))["manifest"]
        assert manifest["command"] == name and manifest["version"] == row["version"], name
    print(version, len(entries), "commands,", len(inventory), "completion packages")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without python -O")
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
    files = set(filter(None, tracked))
    check_docs(files)
    check_components(files)
