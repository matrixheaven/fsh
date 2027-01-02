"""Generate the Windows delivery ledger from an all-tools tree and tested artifacts."""

import csv
import hashlib
import json
from pathlib import Path
import subprocess as sp
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
TREE = TOOLS / "target/test-all"


def load(p):
    return json.loads(p.read_text("utf8"))


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def generate(output):
    tools_version = load(TOOLS / "sources.json")["version"]
    for repo in (ROOT, TOOLS):
        with (repo / "Cargo.toml").open("rb") as manifest:
            assert tomllib.load(manifest)["package"]["version"] == tools_version
    catalog = load(ROOT / "completions/applets.json")
    rules = {
        name: r["command"]
        for r in catalog
        for name in [r["command"], *r.get("aliases", [])]
    }
    lock = load(TOOLS / "upstream.json")
    groups = load(TOOLS / "components.json")
    seals = load(TOOLS / "target/payloads.json")
    core = sha(TREE / "fsh.exe")
    assert core == sha(ROOT / "target/release/flash-sh.exe")
    if len(sys.argv) == 3:
        stage = Path(sys.argv[2])
        assert sha(stage / "fsh.exe") == core
        manifest = [
            line.split("|")
            for line in (stage / "payloads.txt").read_text("utf8").splitlines()
        ]
        assert [v[0] for v in manifest] == (TREE / "commands.txt").read_text(
            "ascii"
        ).split()
        for _, image, digest in manifest:
            assert digest == seals[image + ".exe"] == sha(stage / (image + ".exe"))
    default = (TOOLS / "tools.txt").read_text("ascii").split()
    rows = []
    for g in groups:
        names = default if g["default"] else g["commands"]
        payload = g["payload"] + ".exe"
        for name in names:
            path = TREE / "bin" / (name + ".exe")
            digest = sha(path)
            assert digest == seals[payload] and path.samefile(TREE / "bin" / payload)
            if name in default:
                assert digest == sha(TOOLS / "target/test-install/bin" / path.name)
            else:
                assert (TOOLS / "commands" / name / "README.md").is_file()
            provider = "fsh-tools"
            version = tools_version
            if name in lock:
                assert digest == lock[name]["sha256"]
                provider = lock[name]["owner"]
                version = lock[name]["version"]
            if name == "less":
                provider, version = "Mark Nudelman (local build)", "710"
            if name == "rsync":
                provider, version = "oc-rsync (fsh Windows patch)", "0.6.4"
            probe = "--version" if name in lock or name in {"less", "rsync"} else "--help"
            if probe == "--version":
                assert version.lstrip("v").encode() in sp.check_output([path, probe])
            rows.append(
                [
                    name,
                    "default" if g["default"] else "opt-in",
                    provider,
                    version,
                    payload,
                    path.stat().st_size,
                    digest,
                    g["source"],
                    "+".join(g["dependencies"]),
                    "--help",
                    rules[name],
                    probe,
                    core,
                ]
            )
    assert [r[0] for r in rows] == (TREE / "commands.txt").read_text("ascii").split()
    assert len(rows) == len(rules) == 111
    assert sha(TOOLS / "target/test-install/fsh.exe") == core
    with output.open("w", encoding="utf8", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            "entry selection provider version image image_bytes sha256 source dependencies help completion_rule cp936_65001_probe shell_sha256".split()
        )
        writer.writerows(rows)
        writer.writerow(["edit", "system", "Microsoft", "1.2.1"] + [""] * 9)
    print(
        len(rows),
        "verified payload mappings,",
        len(groups),
        "images, plus system edit",
    )


if __name__ == "__main__":
    assert __debug__ and len(sys.argv) in (2, 3)
    generate(Path(sys.argv[1]))
