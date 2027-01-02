"""S262 Windows. Warm up, validate outputs and alternate nine paired samples."""

import gzip
import hashlib
import json
import os
from pathlib import Path
import random
import statistics
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests/windows"))
from gzip28 import run

BIN = ROOT / "tools/target/test-all/bin"


def compare(label, pair, payload, validate):
    rows = {p.name + str(i): [] for i, (p, _) in enumerate(pair)}
    for i in range(10):
        for j in [0, 1] if i % 2 else [1, 0]:
            exe, args = pair[j]
            result, ms, peak = run(exe, args, payload)
            assert validate(result), (label, exe, result[:150])
            if i:
                rows[exe.name + str(j)].append([round(ms, 3), peak, len(result)])
    for key, values in rows.items():
        times, mem, sizes = zip(*values)
        print(
            label,
            key,
            statistics.median(times),
            max(times),
            max(mem),
            max(sizes),
            flush=True,
        )
    return rows


def exercise(ref):
    report = {
        "rounds": 9,
        "columns": ["wall_ms", "peak_working_set_bytes", "output_bytes"],
    }
    for size in [8192, 16 << 20]:
        data = random.Random(262).randbytes(size // 2) * 2
        report["gzip" + str(size)] = compare(
            "gzip" + str(size),
            [(exe, ["-n", "-6", "-c"]) for exe in [BIN / "gzip.exe", ref]],
            data,
            lambda result: gzip.decompress(result) == data,
        )
    data = b"needle\n" + b"line\n" * 32
    for i in range(1024):
        p = Path("project") / str(i // 32) / f"{i}.txt"
        p.parent.mkdir(exist_ok=True, parents=True)
        p.write_bytes(data)
    report["search"] = compare(
        "search",
        [
            (BIN / "grep.exe", ["-rhF", "needle", "project"]),
            (
                BIN / "rg.exe",
                [
                    "--no-config",
                    "--no-ignore",
                    "--no-heading",
                    "--no-filename",
                    "-F",
                    "needle",
                    "project",
                ],
            ),
        ],
        b"",
        lambda result: result == b"needle\n" * 1024,
    )
    report["images"] = {
        str(idx) + "-" + exe.name: hashlib.sha256(exe.read_bytes()).hexdigest()
        for idx, exe in enumerate(
            [BIN / "grep.exe", BIN / "rg.exe", BIN / "gzip.exe", ref]
        )
    }
    return report


if __name__ == "__main__":
    assert __debug__ and len(sys.argv) == 3
    ref, output = [Path(p).resolve() for p in sys.argv[1:]]
    cwd = Path.cwd()
    with tempfile.TemporaryDirectory() as d:
        try:
            os.chdir(d)
            report = exercise(ref)
            output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")
        finally:
            os.chdir(cwd)
