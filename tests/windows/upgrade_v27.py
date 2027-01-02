"""Exercise trusted /PORTABLE setup pairs in a fresh directory. Never change user PATH."""

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess as sp
import sys
import tempfile
import time
import winreg
from pathlib import Path

from native_v15 import lock_file

ROOT = Path(__file__).resolve().parents[2]
SELECT = ROOT / "packaging/Get-Selection.ps1"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def registry():
    # Keep paths and other user-specific values out of the report.
    def read(key, value):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
                return winreg.QueryValueEx(handle, value)
        except FileNotFoundError:
            return None

    app = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\fsh"
    return read("Environment", "Path"), read(app, "InstallLocation"), read(app, "DisplayVersion")


def snapshot(root):
    result = {}
    hashes = {}
    for child in sorted(root.rglob("*")):
        if child.is_file():
            s = child.stat()
            ident = (s.st_dev, s.st_ino)
            if ident not in hashes:
                hashes[ident] = digest(child)
            result[child.relative_to(root).as_posix()] = (ident, hashes[ident])
    return result


def footprint(root, selected):
    state = root / ".fsh-install"
    header, *rows = state.read_text("utf-8-sig").splitlines()
    assert header.split()[:2] == ["fsh1", "portable"], header
    records = {
        Path(path).as_posix(): value.replace("-", "").lower()
        for path, value in (row.split("|") for row in rows)
    }
    assert len(records) == len(rows)
    assert {Path(p).stem for p in records if p.startswith("bin/")} == (
        set(selected) | {"fsh-tools"} if selected else set()
    )
    files = snapshot(root)
    assert not list(root.glob(".stage-*"))
    # A duplicate image under another file ID must count twice even if its hash matches.
    seen = {}
    named = 0
    for name in [*records, state.name]:
        ident, sha = files[name]
        if name in records:
            assert sha == records[name], name
        named += (root / name).stat().st_size
        seen[ident] = (root / name).stat().st_size
    if selected:
        image = files["bin/fsh-tools.exe"]
        assert all(files[f"bin/{name}.exe"] == image for name in selected)
        assert (root / "bin/fsh-tools.exe").stat().st_nlink == len(selected) + 1
    else:
        assert not (root / "bin/fsh-tools.exe").exists()
    return {
        "named_bytes": named,
        "unique_bytes": sum(seen.values()),
        "files": len(seen),
        "manifest_bytes": state.stat().st_size,
        "shell_sha": records["fsh.exe"],
        "image_sha": records.get("bin/fsh-tools.exe"),
    }


def elapsed(start):
    return round((time.perf_counter() - start) * 1000, 2)


def wait_until(check):
    deadline = time.monotonic() + 15
    while not check():
        if time.monotonic() > deadline:
            raise TimeoutError("portable uninstaller did not finish")
        time.sleep(0.01)


def cancel_components(exe, root, base, env):
    """Click IDCANCEL in our installer on a private, never displayed desktop."""
    import ctypes as c
    from ctypes import wintypes as w

    class Startup(c.Structure):
        _fields_ = [
            ("cb", w.DWORD),
            ("reserved", w.LPWSTR),
            ("desktop", w.LPWSTR),
            ("title", w.LPWSTR),
            ("layout_and_flags", w.DWORD * 8),
            ("show", w.WORD),
            ("cbReserved2", w.WORD),
            ("reserved2", w.LPVOID),
            ("handles", w.HANDLE * 3),
        ]

    class Process(c.Structure):
        _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]

    user = c.WinDLL("user32", use_last_error=True)
    kernel = c.WinDLL("kernel32", use_last_error=True)
    visit = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.CreateDesktopW.restype = w.HANDLE
    user.CloseDesktop.argtypes = [w.HANDLE]
    user.EnumDesktopWindows.argtypes = [w.HANDLE, visit, w.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.GetDlgItem.argtypes = [w.HWND, c.c_int]
    user.GetDlgItem.restype = w.HWND
    user.IsWindowEnabled.argtypes = [w.HWND]
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
    kernel.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
    kernel.CloseHandle.argtypes = [w.HANDLE]
    assert root.resolve().parent == base
    command = c.create_unicode_buffer(sp.list2cmdline([str(exe)]) + f" /PORTABLE /D={root}")
    block = c.create_unicode_buffer("\0".join(f"{k}={v}" for k, v in sorted(env.items())) + "\0")
    startup = Startup(cb=c.sizeof(Startup), desktop=base.name)
    info = Process()
    # DESKTOP_CREATEWINDOW, READOBJECTS, WRITEOBJECTS, CREATEMENU, ENUMERATE
    desk = user.CreateDesktopW(base.name, None, None, 0, 0xC7, None)
    if not desk:
        raise c.WinError(c.get_last_error())
    sent = False

    @visit
    def cancel(hwnd, param):
        nonlocal sent
        pid = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
        if pid.value == info.pid:
            button = user.GetDlgItem(hwnd, 2)
            if button and user.IsWindowEnabled(button):
                sent = bool(user.PostMessageW(button, 0x00F5, 0, 0))  # BM_CLICK
        return not sent

    try:
        if not kernel.CreateProcessW(
            str(exe), command, None, None, False, 0x400, block, str(base), c.byref(startup), c.byref(info)
        ):
            raise c.WinError(c.get_last_error())
        deadline = time.monotonic() + 12
        while kernel.WaitForSingleObject(info.process, 20) != 0:
            if time.monotonic() > deadline:
                raise TimeoutError(f"Installer did not cancel, click sent={sent}")
            if not sent:
                user.EnumDesktopWindows(desk, cancel, 0)
        code = w.DWORD()
        assert kernel.GetExitCodeProcess(info.process, c.byref(code))
        assert sent and code.value == 1, (sent, code.value)
    finally:
        if info.process:
            if kernel.WaitForSingleObject(info.process, 0) != 0:
                kernel.TerminateProcess(info.process, 1)
                kernel.WaitForSingleObject(info.process, 5000)
            kernel.CloseHandle(info.thread)
            kernel.CloseHandle(info.process)
        user.CloseDesktop(desk)


def run(args, base):
    pwsh = shutil.which("pwsh.exe")
    assert pwsh, "PowerShell 7 required"
    home, empty, tmp = (base / n for n in ("旧设置", "empty", "tmp"))
    for folder in [home, empty, tmp]:
        folder.mkdir()
    system = Path(os.environ["SystemRoot"]) / "System32"
    env = {
        key: os.environ[key] for key in ("SystemRoot", "WINDIR", "ComSpec", "PATHEXT") if key in os.environ
    }
    env.update(
        HOME=str(home),
        USERPROFILE=str(home),
        APPDATA=str(base / "roaming"),
        LOCALAPPDATA=str(base / "local"),
        TEMP=str(tmp),
        TMP=str(tmp),
        PATH=str(system),
        LC_ALL="C.UTF-8",
        POWERSHELL_TELEMETRY_OPTOUT="1",
        POWERSHELL_UPDATECHECK="Off",
        HTTP_PROXY="http://127.0.0.1:1",
        HTTPS_PROXY="http://127.0.0.1:1",
    )
    source = {"new": args.candidate}
    if args.previous:
        source["old"] = args.previous
    report = {"platform": platform.platform(), "setups": {}, "cases": [], "checks": []}
    for tag, exe in source.items():
        report["setups"][tag] = {"bytes": exe.stat().st_size, "sha": digest(exe)}
    if args.previous:
        assert report["setups"]["old"]["sha"] != report["setups"]["new"]["sha"]
    names = sorted(args.tools.read_text(encoding="utf-8").split())
    assert len(names) == len(set(names)) and {"awk", "sed"} <= set(names)
    assert all(name.isascii() and name.isalnum() for name in names)
    guards = registry()

    def execute(command, expected=0, **kw):
        result = sp.run(
            command,
            check=False,
            cwd=base,
            env=kw.pop("env", env),
            capture_output=True,
            creationflags=sp.CREATE_NO_WINDOW,
            timeout=45,
            **kw,
        )
        assert result.returncode == expected, (command, result.returncode, result.stderr, result.stdout)
        return result.stdout

    def shell(root, *argv, profile=home):
        paths = str(root / "bin") if (root / "bin").exists() else ""
        return (
            execute(
                [root / "fsh.exe", *argv],
                env=dict(
                    env, PATH=paths, HOME=str(profile), USERPROFILE=str(profile), FSH_COMPLETIONS="auto"
                ),
                stdin=sp.DEVNULL,
            )
            .decode("utf-8")
            .strip()
        )

    def setup(tag, root, choice, success=True):
        # NSIS requires /D= to be the last parameter and its value unquoted,
        # including when the directory contains spaces.
        assert root.resolve().parent == base and ";" not in str(root)
        options = "/S /PORTABLE" + ("" if choice is None else " /TOOLS=" + choice)
        command = sp.list2cmdline([str(source[tag])]) + f" {options} /D={root}"
        start = time.perf_counter()
        execute(command, 0 if success else 1)
        ms = elapsed(start)
        assert guards == registry()
        return ms

    def uninstall(root, retained):
        assert root.resolve().parent == base
        assert (root / ".fsh-install").read_bytes().startswith(b"fsh1 portable")
        start = time.perf_counter()
        execute([root / "uninstall.exe", "/S"])
        wait_until(
            lambda: (
                not (root / "uninstall.exe").exists()
                and not (root / ".fsh-install").exists()
                and not list(root.glob(".stage-*"))
                and (retained or not root.exists())
                # NSIS delegates to a temp copy and can release the last
                # managed file before that copy has unloaded its helper.
                and not any(tmp.glob("ns*.tmp/nsExec.dll"))
            )
        )
        ms = elapsed(start)
        assert guards == registry()
        assert {n: v[1] for n, v in snapshot(root).items()} == retained
        return ms

    def selection(root):
        helper = str(base / "helper")
        return (
            execute(
                [pwsh, "-NoProfile", "-NonInteractive", "-File", SELECT, root],
                env=dict(env, HOME=helper, USERPROFILE=helper),
            )
            .decode()
            .strip()
        )

    def seed(root):
        # Create a pinned lock using the old binary with a local package, without a catalog.
        (home / ".fshrc").write_bytes(b"export KEEP_RC='old setting'\n")
        (home / ".fsh_history").write_bytes(b"echo kept\n")
        user = home / ".fsh/completions/private.json"
        user.parent.mkdir(parents=True)
        user.write_bytes(b'{"schema":1,"command":"private","positions":["xlocal"]}')
        manifest = {
            "id": "ship",
            "command": "ship",
            "version": "1.0.0",
            "min_fsh": "2.4.0",
            "platform": "all",
            "license": "MIT",
            "author": "fixture",
            "tool": "1.x",
            "description": "local fixture",
            "example": "ship x",
            "limits": "static",
            "group": "examples",
            "format": 1,
        }
        rule = {
            "schema": 1,
            "command": "ship",
            "positions": ["xone"],
            "tests": [{"line": "ship x", "candidates": ["xone"]}, {"line": "ship z", "candidates": []}],
        }
        package = base / "ship.json"
        package.write_text(json.dumps({"manifest": manifest, "rule": rule}), encoding="utf8")
        shell(root, "--completions", "install", "--file", package, "--sha256", digest(package))
        shell(root, "--completions", "pin", "ship")
        shell(root, "--completions", "export", "--bundle", home / "bundle")
        lock = json.loads((home / "bundle/lock.json").read_bytes())
        assert lock["packages"][0]["pinned"]
        return snapshot(home)

    def verify_user(root):
        assert snapshot(home) == saved, snapshot(home).items() ^ saved.items()
        assert shell(root, "-i", "--nolineediting", "-c", 'echo "$KEEP_RC"') == "old setting"
        for name, src, value in [("private", "user", "xlocal"), ("ship", "installed", "xone")]:
            row = json.loads(shell(root, "--completions", "query", "--line", f"{name} x", "--json"))
            assert (row["source"], row["candidates"]) == (src, [value])
        assert shell(root, "-c", 'echo "$KEEP_RC"', profile=empty) == ""
        assert not list(empty.iterdir())
        assert snapshot(home) == saved, snapshot(home).items() ^ saved.items()

    def refusal_checks(root, replay):
        before = snapshot(root)
        if args.cancel:
            cancel_components(source["new"], root, base, env)
            assert snapshot(root) == before and guards == registry()
            report["checks"].append("cancel on isolated NSIS components page")
        release = lock_file(root / "bin/sed.exe")
        try:
            setup("new", root, "none", success=False)
        finally:
            release()
        assert snapshot(root) == before and not list(root.glob(".stage-*"))
        report["checks"].append("locked tool rollback")
        acl = system / "icacls.exe"
        execute([acl, root, "/deny", "*S-1-1-0:(AD)"])
        try:
            try:
                (root / "denied").mkdir()
            except PermissionError:
                pass
            else:
                raise AssertionError("fixture ACL did not deny directory creation")
            setup("new", root, replay, success=False)
        finally:
            execute([acl, root, "/remove:d", "*S-1-1-0"])
        assert snapshot(root) == before and not list(root.glob(".stage-*"))
        report["checks"].append("ACL denied staging")
        for invalid in ["", "unknown", "awk,awk"]:
            setup("new", root, invalid, success=False)
            assert snapshot(root) == before
        report["checks"].append("invalid/duplicate/empty selections")

    # A second host only needs the trusted candidate and the exported names.
    # Validate the entire transfer before interpolating any NSIS arguments.
    if args.replay_selections:
        saved = json.loads(args.replay_selections.read_bytes())
        assert saved["setup"] == report["setups"]["new"]
        assert saved["choices"] == ["none", "awk,sed", ",".join(names)]
        for choice in saved["choices"]:
            chosen = [] if choice == "none" else choice.split(",")
            folder = base / f"重放 {len(chosen)}"
            ms = setup("new", folder, choice)
            try:
                data = footprint(folder, chosen)
                assert data["shell_sha"] == saved["shell_sha"]
                assert data["image_sha"] == (saved["image_sha"] if chosen else None)
                assert selection(folder) == choice
                if chosen:
                    assert shell(folder, "-c", "echo ok | awk '{print $1}' | sed s/ok/pass/") == "pass"
                else:
                    assert not (folder / "bin").exists()
                    assert shell(folder, "-c", "command -v awk || echo empty") == "empty"
                if args.link_tests and chosen == names:
                    result = sp.run(
                        [
                            sys.executable,
                            "-B",
                            "-X",
                            "utf8",
                            args.link_tests,
                            folder / "fsh.exe",
                            folder / "bin/fsh-tools.exe",
                            "-v",
                            "-k",
                            "s206",
                        ],
                        cwd=base,
                        check=False,
                        capture_output=True,
                        timeout=60,
                        env=env,
                        creationflags=sp.CREATE_NO_WINDOW,
                    )
                    log = result.stderr.decode("utf8", errors="replace")
                    assert result.returncode == 0 and "test_s206_symlink " in log, log
                    if "skipped" in log:
                        assert "WinError 1314" in log and "skipped=1" in log, log
                        report["links"] = "skipped (WinError 1314), refusal verified"
                    else:
                        report["links"] = "passed"
                data.update(count=len(chosen), install_ms=ms)
                report["cases"].append(data)
            finally:
                uninstall_ms = uninstall(folder, {})
            data["uninstall_ms"] = uninstall_ms
        report["checks"] = ["selection replay", "hashes and hard links", "registry unchanged"]
        return report

    pins = {}
    exported = []
    for chosen in [[], ["awk", "sed"], names]:
        choice = ",".join(chosen) or "none"
        case = {"count": len(chosen)}
        root = base / f"安装 旧 {len(chosen)}"
        replay = base / f"clean 新 {len(chosen)}"
        saved_names = base / "selection.txt"
        for action, tag, folder in [
            ("old_install", "old", root),
            ("upgrade", "new", root),
            ("downgrade", "old", root),
            ("fresh_replay", "new", replay),
        ]:
            value = None if chosen == names else choice
            if action != "old_install":
                value = saved_names.read_text("ascii").strip()
            ms = setup(tag, folder, value)
            data = footprint(folder, chosen)
            data.update(ms=ms, version=shell(folder, "--version"))
            case[action] = data
            actual = selection(folder)
            assert actual == choice, actual
            for key in ("shell_sha", "image_sha", "version"):
                if data[key] is not None:
                    assert pins.setdefault((tag, key), data[key]) == data[key]
            if action == "old_install":
                saved_names.write_text(actual + "\n", encoding="ascii")
                exported.append(actual)
                if not chosen:
                    saved = seed(folder)
                (folder / "mine.txt").write_bytes(b"user file")
                if chosen:
                    (folder / "bin/mine.exe").write_bytes(b"user command")
                if len(chosen) == 2:
                    refusal_checks(folder, choice)
            verify_user(folder)
            if action == "fresh_replay":
                restored = base / f"restored {len(chosen)}"
                restored.mkdir()
                shell(folder, "--completions", "restore", "--offline", home / "bundle", profile=restored)
                lock = restored / "replayed.json"
                shell(folder, "--completions", "export", "--lock", lock, profile=restored)
                assert lock.read_bytes() == (home / "bundle/lock.json").read_bytes()
            if chosen:
                assert (
                    shell(folder, "-c", "echo result | awk '{print $1}' | sed 's/lt/lt-ok/'") == "result-ok"
                )
            else:
                assert not (folder / "bin").exists()
                assert shell(folder, "-c", "command -v awk || echo empty") == "empty"
            if action in ("downgrade", "fresh_replay"):
                if action == "downgrade":
                    (folder / "NOTICE").write_bytes(b"edited notice")
                    keep = {"mine.txt": b"user file", "NOTICE": b"edited notice"}
                    if chosen:
                        keep["bin/mine.exe"] = b"user command"
                else:
                    keep = {}
                case[tag + "_uninstall_ms"] = uninstall(
                    folder, {name: hashlib.sha256(b).hexdigest() for name, b in keep.items()}
                )
                assert snapshot(home) == saved, snapshot(home).items() ^ saved.items()
        for key in ("shell_sha", "image_sha"):
            if key == "image_sha" and not chosen:
                continue
            assert case["old_install"][key] != case["upgrade"][key]
        report["cases"].append(case)
    report["checks"].extend(
        [
            "old rc, history, hand-written completion, pinned package and offline lock restore",
            "empty HOME",
            "user files and edited NOTICE",
            "selection export and replay",
            "registry unchanged",
        ]
    )
    if args.export_selections:
        transfer = {
            "setup": report["setups"]["new"],
            "choices": exported,
            "shell_sha": pins["new", "shell_sha"],
            "image_sha": pins["new", "image_sha"],
        }
        with args.export_selections.open("x", encoding="ascii") as stream:
            json.dump(transfer, stream, indent=2)
    return report


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O to enable assertions.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, nargs="?")
    parser.add_argument("candidate", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--export-selections", type=Path, help="save three choices and candidate hashes")
    mode.add_argument("--replay-selections", type=Path, help="reinstall on a second Windows host")
    parser.add_argument("--link-tests", type=Path, help="trusted tools/tests/workflows27.py")
    parser.add_argument("--cancel", action="store_true", help="test cancel on a private Windows desktop")
    parser.add_argument("--tools", type=Path, default=ROOT / "target/setup/tools.txt")
    args = parser.parse_args()
    if args.replay_selections:
        if args.previous or args.cancel:
            parser.error("replay requires only the candidate installer")
    elif not args.previous or args.link_tests:
        parser.error("pass both installers for upgrade, or --replay-selections for replay and link tests")
    for key in ("previous", "candidate", "tools", "link_tests"):
        if path := getattr(args, key):
            setattr(args, key, path.resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="fsh-upgrade-") as tmp:
        report = run(args, Path(tmp).resolve())
    print(json.dumps(report, indent=2))
