"""Prepare the atomic online snapshot from an already signed catalog."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fsh", type=Path)
    parser.add_argument("catalog", type=Path)
    parser.add_argument("signature", type=Path)
    args = parser.parse_args()
    exe = args.fsh.resolve(strict=True)
    dest = Path(__file__).resolve().parent / "distribution/current"
    body = args.catalog.read_bytes()
    sig = args.signature.read_bytes().strip()
    snapshot = sig + b"\n" + body
    old = dest.read_bytes() if dest.exists() else None
    with tempfile.TemporaryDirectory() as home:
        env = dict(os.environ, HOME=home, USERPROFILE=home, PATH="", FSH_COMPLETIONS_DISABLE="")
        folder = Path(home)
        catalog, signature = folder / "catalog.json", folder / "catalog.sig"
        signature.write_bytes(sig)
        catalog.write_bytes(body)
        subprocess.run(
            [exe, "--completions", "catalog", "refresh", "--file", catalog, signature],
            check=True, env=env, cwd=home,
        )
    if old and snapshot != old:
        previous = json.loads(old.split(b"\n", 1)[1])
        new = json.loads(body)
        if new["sequence"] <= previous["sequence"]:
            raise SystemExit("The catalog sequence must increase")
        if not set(previous["revoked"]).issubset(new["revoked"]):
            raise SystemExit("Missing prior revocations")
    dest.parent.mkdir(exist_ok=True)
    dest.write_bytes(snapshot)


if __name__ == "__main__":
    main()
