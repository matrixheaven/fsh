"""Compare embedded data, source arrays and standalone JSON with empty PATH."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
EXE = str(Path(sys.argv[1]).resolve(strict=True))
ENV = dict(os.environ, PATH="", FSH_COMPLETIONS="static", FSH_COMPLETIONS_DISABLE="", BASH_ENV="", ENV="")


def query(line, path=None):
    args = [EXE, "--completions", "query", "--line", line, "--json"]
    if path:
        args.extend(["--file", str(path)])
    return json.loads(subprocess.check_output(args, env=ENV, timeout=8))


def check(tmp):
    tool_list = ROOT / "tools/tools.txt"
    for group in ("applets", "shell", "external"):
        path = ROOT / "completions" / (group + ".json")
        rows = json.loads(path.read_text(encoding="utf8"))
        names = []
        for row in rows:
            package = tmp / "single.json"
            package.write_text(json.dumps(row, ensure_ascii=False), encoding="utf8")
            for name in [row["command"], *row.get("aliases", [])]:
                names.append(name)
                line = name + " -"
                result = query(line)
                expected = sorted(x if isinstance(x, str) else x["name"] for x in row.get("options", []))
                if name in ("where", "cmd"):
                    assert not result["candidates"]
                    line = name + " /"
                    result = query(line)
                assert result["source"] == "builtin" and result["candidates"] == expected, (name, result)
                assert result == query(line, path) == query(line, package), name
                assert not query(name + " --invalid-24")["candidates"], name
                stopped = query(name + " -- -")
                assert not stopped["candidates"] and stopped["fallback"] == {
                    "paths": "files", "directories": "directories", "never": "none"}[row["files"]], name
        if group == "applets":
            assert len(set(names)) == len(names) == 111
            if tool_list.exists():
                legacy = tool_list.read_text("utf8").split()
                assert len(legacy) == 71
                groups = json.loads(tool_list.with_name("components.json").read_text("utf8"))
                delivered = [n for g in groups for n in (legacy if g["commands"] == "tools.txt" else g["commands"])]
                assert sorted(names) == sorted(delivered)
        print(group, len(names), "entries,", len(rows), "records")
    for good, item, wrong in [
        ("git checkout --ou", "--ours", "git status --ou"),
        ("gh pr ch", "checkout", "gh repo ch"),
        ("node --input-type=mo", "module", "node script.js --input-type"),
        ("npm install --save-d", "--save-dev", "npm test --save-d"),
        ("pnpm install --fro", "--frozen-lockfile", "pnpm run --fro"),
        ("python -m ven", "venv", "python file.py --ver"),
        ("pip list --format=j", "json", "pip install --format=j"),
        ("uv sync --no-d", "--no-dev", "uv add --no-d"),
        ("cargo build --message-format=hu", "human", "cargo clean --message-f"),
        ("winget install --scope=us", "user", "winget search --scope=us"),
        ("nproc --ignore=1", "1", "nproc --other=1"),
        ("find . -type f", "f", "find . -name f"),
        ("shopt -s progcomp_a", "progcomp_alias", "shopt -- progcomp_a"),
        ("set -o pipe", "pipefail", "set -- pipe"),
        ("complete -o nosp", "nospace", "complete -A nosp"),
        ("fsh --completions qu", "query", "fsh --timeout qu"),
        ("help --support sh", "shopt", "help --support no"),
    ]:
        assert item in query(good)["candidates"], good
        assert not query(wrong)["candidates"], wrong
    for line in ["git checkout --ours --the", "winget install --silent --inter",
                 "pip list --uptodate --out", "npm install --save-dev --save-d"]:
        assert not query(line)["candidates"], line
    assert "-C" in query("git -C dir -C")["candidates"]
    assert "--features" in query("cargo build --features x --feat")["candidates"]
    assert query("ls --color=a")["candidates"] == ["always", "auto"]
    assert query("ls --color ")["fallback"] == "files"
    assert not query("uv sync --locked --fro")["candidates"]
    assert query("envsubst -v ")["fallback"] == "none"
    assert query("cargo build --manifest-path ")["fallback"] == "files"
    assert query("git checkout -- src/")["fallback"] == "files"
    details = query("git ch")["details"]
    assert len({d["id"] for d in details}) == 3
    assert details[0]["description"] and details[0]["kind"] == "subcommand"
    assert details[0]["id"] == query("git chec")["details"][0]["id"]
    assert all(d["start"] == 4 and d["end"] == 6 for d in details)
    print("S77-S80 source, standalone, embedded and context cases passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check(Path(tmp))
