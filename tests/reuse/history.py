"""S221. Replay pinned pre-split fixtures without restoring retired audit programs."""

import argparse
import hashlib
import os
import shutil
import subprocess as sp
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COMMIT = "ee2f4ae900d5b0c95159acf011cd30072536a01c"


def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def prepare(dest, tools, jq, previous):
    # Keep the old controls, reference pins, option index and assertions together.
    files = [
        "src/applets/mod.rs",
        "src/applets/help.txt",
        "src/applets/help.en.txt",
        "completions/applets.json",
        "tests/awk-gawk/cases.txt",
        *(
            "tests/compat-edge/" + name
            for name in (
                "applets26.py",
                "option_effects.py",
                "options26.py",
                "review27.py",
                "option-cases.txt",
                "run.py",
            )
        ),
        *(
            "docs/compat/" + name
            for name in (
                "applet-v2.6-refs.json",
                "applet-v2.6-diffs.json",
                "applet-v2.6-baseline.csv",
                "applet-v2.6-options.csv",
                "option-evidence-v2.7.json",
                "option-review-v2.7.csv",
                "option-effects-v2.6.json",
                "option-diffs-v2.6.json",
            )
        ),
    ]
    for name in files:
        content = sp.check_output(["git", "show", COMMIT + ":" + name], cwd=ROOT)
        path = dest / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    shutil.copyfile(ROOT / "tools/Cargo.toml", dest / "Cargo.toml")
    pin = dest / "target/s56-jq-ref/jq.exe"
    pin.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(jq, pin)

    def adapt(name, substitutions):
        path = dest / "tests/compat-edge" / (name + ".py")
        code = path.read_text("utf8")
        for old, new in substitutions:
            assert old in code, (name, old)
            code = code.replace(old, new)
        path.write_text(code, encoding="utf8", newline="\n")

    # Only candidate executions see the selected bin. Do not expose Git's helpers.
    adapt(
        "applets26",
        [
            ("ROOT = Path", f"TOOLS = Path({str(tools)!r})\nROOT = Path"),
            (
                'sp.check_output([fsh,"--applets"]).decode().split()',
                'sorted(p.stem for p in TOOLS.glob("*.exe") if p.stem!="fsh-tools")',
            ),
            ("PATH=path,", "PATH=path or str(TOOLS),"),
            (
                'probe(fsh,cmd,"" if n not in ("xargs","find","nohup","timeout") else path)',
                'probe(fsh,cmd,"")',
            ),
            ('FLASH_SH_JQ="builtin", ', ""),
        ],
    )
    adapt(
        "option_effects",
        [
            ("from applets26 import ROOT", "from applets26 import TOOLS, ROOT"),
            ("[exe, *command.split()]", '[TOOLS/"tail.exe", *command.split()[1:]]'),
            ('dict(env, FLASH_SH_APPLET="tail")', "env"),
        ],
    )
    adapt(
        "review27",
        [
            (
                "from option_effects import DIFF",
                "from option_effects import TOOLS, DIFF",
            ),
            ('[EXE, "envsubst", *args]', '[TOOLS/"envsubst.exe", *args]'),
            ('[str(EXE), "ls", flag', '[str(TOOLS/"ls.exe"), flag'),
            (
                "[str(EXE), *key.split(),",
                '[str(TOOLS/(key.split()[0]+".exe")), *key.split()[1:],',
            ),
            ('[EXE, *args, "-s"', '[TOOLS/"tail.exe", *args[1:], "-s"'),
            ('dict(env_for(p, ""), FLASH_SH_APPLET="1")', 'env_for(p, "")'),
            ('dict(env, FLASH_SH_APPLET="1")', "env"),
            (
                "PATH=str(Path(sys.executable).parent)",
                "PATH=str(TOOLS)+os.pathsep+str(Path(sys.executable).parent)",
            ),
            ('str(ROOT / "tests/windows")', repr(str(ROOT / "tests/windows"))),
        ],
    )

    if previous:
        return

    # Keep the old snapshots untouched. Explicitly validate the one changed
    # 707-case result before accepting it, plus the S201–208 control changes.
    adapt(
        "review27",
        [
            (
                "if k in reviewed:",
                r"""if k == "ls --color":
            assert reviewed[k]["fsh"][0] == 2
            assert v == {**reviewed[k], "fields":"stdout", "fsh":[0,"\x1b[01;34mdeep\x1b[0m\nx\n","",{}]},v
        elif k in reviewed:""",
            ),
            (
                'if status == "recognized":',
                r"""if k == "timeout --foreground":
            assert on[0] == 125 and "--foreground" in on[2] and on[3] is None,on
            off = probe(template.replace("@",""))
            assert off[:2] == [0,b"ok\n".hex()],off
        elif k in {"dos2unix -n","unix2dos -n"}:
            expected = b"abc\n" if name == "dos2unix" else b"abc\r\n"
            assert on == [0,"","",expected.hex()],on
            off = None
        elif k in {"ls -i","ls --color","ls --color=always","du --time"}:
            if k == "ls -i":
                expected = f"{(p/'a').stat().st_ino} a\n"
            elif k == "du --time":
                stamp = time.strftime("%Y-%m-%d %H:%M",time.gmtime((p/"a").stat().st_mtime))
                expected = f"1\t{stamp}\ta\n"
            else:
                expected = "a\n"
            assert on == [0,expected.encode().hex(),"",None],on
            off = None
        elif status == "recognized":""",
            ),
            (
                'assert rc == (2 if flag in ("--color", "--color=always") else 0)',
                'assert (rc,out,err) == (0,b"a\\n",b"")',
            ),
            (
                'assert b"unsupported" in data if rc else b"a" in data, data',
                'assert b"a" in data, data',
            ),
        ],
    )


def awk(dest):
    # The old run.sh naively inherits a common PATH. Give each shell its own tree.
    import review27 as review

    commands = (dest / "tests/awk-gawk/cases.txt").read_text("utf8").splitlines()
    commands = [
        x.replace("/tmp/awkg", "awkg") for x in commands if x and not x.startswith("#")
    ]
    assert len(commands) == 61
    for key in ("awk", "gawk"):
        assert (
            digest(review.GIT / "usr/bin" / (key + ".exe"))
            == review.PINS["tools"][key]["sha256"]
        )
    csv = [
        "awk --csv '{print NR,FNR,NF,$2,$3,$4}' a b",
        "gawk --csv '{print $0}' a",
        "awk --csv -F: '{print $2}' a",
        """awk --csv 'BEGIN {FS=":";RS=";"} {print NF,$2}' a""",
        "awk --csv '{n=split($0,a);print n,a[2]}' a",
    ]
    with tempfile.TemporaryDirectory(prefix="awk-") as temp:
        pair = [Path(temp) / k for k in ("fsh", "gnu")]
        for side in pair:
            side.mkdir()
            for file in ("a", "b"):
                (side / file).write_bytes(b'a,"b,c","d""e",\r\nf,"g\r\nh",i,\r\nj,,k,')
        for i, cmd in enumerate(commands + csv, 1):
            local, ref = [
                review.execute(cwd, cmd, ref=bool(n)) for n, cwd in enumerate(pair)
            ]
            assert local[:2] == ref[:2] and (
                local[2] == ref[2] if i <= 61 else bool(local[2]) == bool(ref[2])
            ), (i, cmd, local, ref)
    print("awk 61, CSV 5", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("flash", type=Path)
    parser.add_argument("tools", type=Path)
    parser.add_argument("--jq", type=Path, default=ROOT / "target/s56-jq-ref/jq.exe")
    parser.add_argument("--out", type=Path, default=ROOT / "target/verify27/history")
    parser.add_argument(
        "--previous", action="store_true", help="check the fourth batch before S201–208"
    )
    args = parser.parse_args()
    if not __debug__ or os.name != "nt":
        parser.error("run on Windows with assertions enabled")
    dest = args.out.resolve()
    assert (ROOT / "target").resolve() in dest.parents
    flash = args.flash.resolve(strict=True)
    tools = args.tools.resolve(strict=True)
    names = list(tools.glob("*.exe"))
    image = digest(tools / "fsh-tools.exe")
    assert len(names) == 72 and all(digest(p) == image for p in names)
    assert digest(tools.parent / "fsh.exe") == digest(flash)
    prepare(dest, tools, args.jq, args.previous)
    print("core", digest(flash), "tools", image, flush=True)
    edge = dest / "tests/compat-edge"
    sys.path.insert(0, str(edge))
    sys.argv = [str(edge / "review27.py"), str(flash)]
    awk(dest)
    failures = []
    for task, options in (
        ("applets26", ["--jq", str(args.jq), "--pinned"]),
        ("review27", ["matrix"]),
        ("review27", ["ledger", "extra"]),
    ):
        status = sp.run(
            [
                sys.executable,
                "-B",
                "-X",
                "utf8",
                edge / (task + ".py"),
                flash,
                *options,
            ],
            check=False,
        )
        if status.returncode:
            failures.append(task)
    if failures:
        raise SystemExit(
            "Check changed historical expectations in " + ", ".join(failures)
        )


if __name__ == "__main__":
    main()
