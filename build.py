"""Offline review and deterministic catalog assembly. Never invoke a package's target."""
from pathlib import Path
import sys, argparse, hashlib, json, os, re, subprocess, tempfile
root = Path(__file__).resolve().parent

def strict(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate JSON key")
    return obj

def build(packages, exe, commit, seq, issued, expires, out, revoked):
    inventory = packages.parent / "inventory.json"
    assert inventory.is_file() and not inventory.is_symlink() and inventory.stat().st_size <= 2097152
    registry = json.loads(inventory.read_bytes(), object_pairs_hook=strict)
    items = []
    names = set()
    assert re.fullmatch("[0-9a-f]{40}", commit)
    assert 0 < seq and 0 < issued < expires
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, HOME=tmp, USERPROFILE=tmp, PATH="", FSH_COMPLETIONS="static", FSH_COMPLETIONS_DISABLE="")
        def run(*args):
            return subprocess.check_output([exe, "--completions", *args], env=env, cwd=tmp, timeout=10)
        assert not packages.is_symlink() and packages.is_dir()
        for path in sorted(packages.iterdir()):
            assert not path.is_symlink() and path.is_file() and path.suffix == ".json"
            assert path.stat().st_size <= 524288 and len(items) < 2048
            body = path.read_bytes()
            data = json.loads(body.decode(), object_pairs_hook=strict)
            m, rule = data["manifest"], data["rule"]
            k = m["id"]
            assert k == m["command"] == path.stem == rule["command"] and k not in names
            names.add(k)
            assert m["license"] == "MIT" and m["description"].strip() and m["author"].strip()
            assert len(body) <= 524288 and m["min_fsh"] == "2.4.0"
            assert any(t["candidates"] for t in rule["tests"]) and any(not t["candidates"] for t in rule["tests"])
            entry = registry[k]
            assert all(entry[key] == m[key] for key in ("version","platform","group","license","example","limits"))
            assert entry["owner"] == m["author"] and entry["reference"] == m["tool"]
            assert entry["evidence"].startswith("https://") and re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", entry["digest"])
            assert entry["status"] in ("review","verified") and "unversioned" not in m["tool"]
            assert entry["tests"] == f"packages/{k}.json#rule.tests"
            assert any(" -- " in t["line"] and not t["candidates"] for t in rule["tests"])
            assert any(" -- " not in t["line"] and not t["candidates"] for t in rule["tests"])
            assert any(v not in ("--help","-h","--version") for t in rule["tests"] for v in t["candidates"])
            h = hashlib.sha256(body).hexdigest()
            assert h not in revoked
            assert m["platform"] in ("all","windows","linux")
            if m["platform"] not in ("all",sys.platform.replace("win32","windows")):
                refused = subprocess.run([exe,"--completions","install","--file",path,"--sha256",h,"--yes"],
                                         env=env,cwd=tmp,capture_output=True,timeout=10)
                assert refused.returncode == 2 and b"incompatible" in refused.stderr
                # Only the throwaway test copy changes. Catalog hashes always cover the original.
                sample = Path(tmp)/"test-platform.json"
                preview = dict(data, manifest=dict(m, platform="all"))
                sample.write_bytes(json.dumps(preview,ensure_ascii=False).encode())
                run("install","--file",sample,"--sha256",hashlib.sha256(sample.read_bytes()).hexdigest(),"--yes")
            else:
                run("install", "--file", path, "--sha256", h, "--yes")
            for case in rule["tests"]:
                q = json.loads(run("query", "--line", case["line"], "--json"))
                assert q["source"] == "installed" and q["candidates"] == case["candidates"], (k, q)
            q = json.loads(run("query", "--line", k + " -- --invalid", "--json"))
            assert q["fallback"] == {"never":"none","directories":"directories","paths":"files"}[rule["files"]]
            items.append(dict(manifest=m, bytes=len(body), sha256=h, tag=f"catalog-{seq}", commit=commit))
            print(k, len(body), len(rule["tests"]))
    assert items and names == set(registry)
    catalog = dict(schema=1, sequence=seq, issued=issued, expires=expires, revoked=revoked, packages=items)
    raw = (json.dumps(catalog, separators=(",", ":"), ensure_ascii=False) + "\n").encode()
    assert len(raw) <= 2097152
    out.write_bytes(raw)

if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("validation requires Python without -O")
    p = argparse.ArgumentParser()
    p.add_argument("exe", type=Path)
    p.add_argument("commit")
    p.add_argument("seq", type=int)
    p.add_argument("issued", type=int)
    p.add_argument("expires", type=int)
    p.add_argument("out", type=Path)
    p.add_argument("--revoke", action="append", default=[])
    p.add_argument("--packages",type=Path,default=root/"packages")
    a = p.parse_args()
    assert all(re.fullmatch("[0-9a-f]{64}", h) for h in a.revoke)
    build(a.packages.absolute(), a.exe.resolve(strict=True), a.commit, a.seq, a.issued, a.expires, a.out, a.revoke)
