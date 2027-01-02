"""Build isolated Windows cost probes from tracked files, never the working tree."""

import argparse
import hashlib
import io
import json
import subprocess as sp
import time
import zipfile
from pathlib import Path


def git(repo, *args):
    return sp.check_output(["git", "-C", repo, *args])


def build(repo, ref, dest, mode):
    rev = git(repo, "rev-parse", ref).decode().strip()
    dest.mkdir(parents=True)
    with zipfile.ZipFile(
        io.BytesIO(git(repo, "archive", "--format=zip", rev))
    ) as archive:
        archive.extractall(dest)

    # The standalone cost probe needs the exact shared sources at this revision.
    manifest = dest / "Cargo.toml"
    content = manifest.read_text("utf8")
    if 'path = "../runtime"' in content:
        root = Path(git(repo, "rev-parse", "--show-toplevel").decode().strip())
        with zipfile.ZipFile(
            io.BytesIO(git(root, "archive", "--format=zip", rev, "runtime", ".cargo"))
        ) as shared:
            shared.extractall(dest)
        manifest.write_text(content.replace('path = "../runtime"', 'path = "runtime"'),
                            encoding="utf8", newline="\n")

    def omit(file, needle):
        p = dest / "src" / file
        s = p.read_text("utf8")
        assert s.count(needle) == 1
        p.write_text(s.replace(needle, ""), encoding="utf8")

    if mode == "no-cli":
        omit(
            "main.rs",
            """    if arg.as_deref() == Some("--completions") {
        std::process::exit(interactive::completion_cli(args.collect()));
    }
""",
        )
    if mode == "no-jq":
        omit("applets/mod.rs", '        "jq" => jq::main(rest.to_vec()),')
        omit(
            "fast.rs",
            '        "jq" if !jq_needs_shell_env(args) => Some(crate::applets::jq::run(args.to_vec(), io, cwd.to_path_buf())),',
        )
    cmd = [
        "cargo",
        "rustc" if mode == "map" else "build",
        "--release",
        "--locked",
        "--offline",
        "-j",
        "2",
    ]
    if mode == "map":
        cmd += ["--bin", "fsh-tools" if (dest / "components.json").exists() else "flash-sh"]
        cmd += ["--", "-Cstrip=none", "-Cdebuginfo=1", "-Clink-arg=/MAP:profile.map"]
    start = time.perf_counter()
    with (dest / "build.log").open("wb") as log:
        sp.run(cmd, cwd=dest, stdout=log, stderr=log, check=True)
    data = {
        "revision": rev,
        "mode": mode,
        "seconds": round(time.perf_counter() - start, 3),
        "lock": hashlib.sha256((dest / "Cargo.lock").read_bytes()).hexdigest(),
    }
    print(dest.name, data, flush=True)
    (dest / "build.json").write_text(json.dumps(data))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path)
    p.add_argument("--tools", type=Path, default=Path("tools"))
    p.add_argument("--core-ref", default="HEAD")
    p.add_argument("--tools-ref", default="HEAD")
    args = p.parse_args()
    # Check the archive content, not the sibling working tree or ignored files.
    for mode in ["full", "map", "omit"]:
        for name, repo, ref, variant in [
            ("core", Path.cwd(), args.core_ref, "no-cli"),
            ("tools", args.tools, args.tools_ref, "no-jq"),
        ]:
            build(
                repo,
                ref,
                args.out.resolve() / (name + "-" + mode),
                variant if mode == "omit" else mode,
            )
        if mode == "full":

            def runtime(name):
                path = args.out / (name + "-full") / "runtime"
                return {
                    p.relative_to(path): p.read_bytes().replace(b"\r\n", b"\n")
                    for p in path.rglob("*")
                    if p.is_file()
                }

            if runtime("core") != runtime("tools"):
                raise ValueError(
                    "Different runtime snapshots. Review the upgrade before comparing costs."
                )
