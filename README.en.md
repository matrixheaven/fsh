# fsh

[中文](README.md) · [Windows setup](docs/SETUP.md) · [Tools](tools/README.md) · [Completions](catalog/README.md) · [Documentation](docs/README.md)

fsh is a Windows-native shell for interactive sessions, Bash-style scripts and single-request standby workers. The shell runs from a single executable. External commands follow PATH order, so an earlier installation of awk or jq takes precedence.

**Source version 2.8.1** still awaits remote sync and second-machine Windows checks. System ConPTY latency exceeds the project targets. See the [test report](docs/compat/final-v2.8.md) before deploying a build.

## Try it

Run a locally built `setup.exe`, select commands and reopen your terminal. In PowerShell:

```powershell
fsh --version
fsh -c 'for name in Alice Bob; do printf "Hello, %s\n" "$name"; done'
fsh --doctor
fsh
```

Inside fsh, type `cargo ` and press Tab. Run `type -a awk` to check which executable will run. List suggested rules with `fsh --completions recommend`. Installing a rule only adds completion data.

## Choose your installation

* **Shell only** uses external commands already on PATH. Scripts run with your account permissions. Read the [execution boundaries](SECURITY.md).
* **Default** adds [71 command names](tools/tools.txt). Check individual help for supported options.
* **Custom** offers [40 additional commands](tools/commands/README.md), including tar, rg and a locally patched rsync. A full installation exposes 111 names. Related names can share one program via hard links.

Open `uninstall.exe` to repair missing files, change the tool selection or uninstall. Choose a trusted newer `setup.exe` to add commands introduced in later versions. For [rsync](tools/commands/rsync/README.md), see `SOURCES.txt` for the GPL, source download and SHA-256. Provide matching source alongside redistributed binaries.

## Build from one checkout

Install stable Rust, MSVC and the Windows SDK. From the repository root:

```powershell
cargo build --locked --release -j 2
./target/release/flash-sh.exe -c 'echo hello'
python tools/build.py --stage-shell target/release/flash-sh.exe
```

The last step needs Python 3.12+ and stages the default tools in `tools/target/test-install/bin`. Add that directory to your test PATH. See [build and test instructions](CONTRIBUTING.md) for optional components, offline inputs and setup.

[Changes](CHANGELOG.md) · [MIT](LICENSE) · [Attribution](NOTICE) · [Dependency licenses](THIRD_PARTY_LICENSES.md)
