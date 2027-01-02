# fsh-tools

Optional command-line tools for [fsh](https://github.com/matrixheaven/fsh). See [tools.txt](tools.txt) for the 71 default entry points and [components.json](components.json) for the 39 opt-in commands on Windows. The Windows installer preserves selection on upgrade. A shell-only installation has no tools image.

## Optional commands

[Roadmap 2.8](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md) tracks [command proposals](tools/) and [library evaluations](integrations/). Windows also offers [ps](tools/ps/), [df](tools/df/), [free](tools/free/) and [less](tools/less/). [column](tools/column/), [xxd](tools/xxd/), [iconv](tools/iconv/) and [file](tools/file/) are independent opt-in executables. [XZ and legacy LZMA](tools/xz/), [bzip2](tools/bzip2/) and [zcat](tools/zcat/) add ten independently selectable names. [tar](tools/tar/), [zip](tools/zip/), [unzip](tools/unzip/) and [7z](tools/7z/) share one optional image. [patch](tools/patch/) applies unified diffs. [rg](tools/rg/), [fd](tools/fd/) and [bat](tools/bat/) ship unchanged for Windows x64. [rsync](tools/rsync/) is a separately built GPL-3.0-or-later Windows opt-in with its source archive. [Edit](tools/edit/) remains external. Only entries in the component manifest are installable.

For full Windows packaging, `python build.py` fetches the three release ZIPs pinned by [upstream.json](upstream.json) on the first build. Both archive and executable hashes and the MIT notices are checked. Prepopulate `target/upstream/` with those exact ZIP names and set `FSH_BUILD_OFFLINE=1` for offline builds. Setup needs no network. Default-only test staging skips these downloads.

## Build and test

Use stable Rust. For Windows staging use Python 3.12+, Visual Studio x64 C++ tools and Windows SDK. The MSVC build uses the pinned less source archive offline. Add `--all-tools` to stage optional commands. From this directory on Windows:

~~~powershell
cargo build --release --locked
cargo test --locked
# Optional integration with an existing fsh binary
python build.py --stage-shell ../fsh/target/release/flash-sh.exe
$env:PATH = "$PWD/target/test-install/bin;$env:PATH"
./target/test-install/fsh.exe -c 'type -a awk; echo hello | awk "{print}"'
~~~

On Linux supply the executable without the .exe suffix and use a colon-separated PATH. Use a filesystem with hard links. The staging directory is disposable.

The image uses its executable name for dispatch. Keep the selected links and fsh-tools.exe together under bin, with fsh.exe one directory above. Some operations such as awk system(), sed e, xargs and find -exec launch the companion shell. External commands resolve via PATH. Place another implementation earlier or use its absolute path. Run each command with --help for supported options. The tools implement subsets of the corresponding Unix utilities.

### Windows text output

The tools write UTF-8 text to the Windows console through `WriteConsoleW`. They leave the shared code page unchanged. The console writer joins split UTF-8 characters and displays malformed input as U+FFFD. Pipes and redirected files bypass the console writer, so binary data stays intact.

After staging the full installation, run the [console regression](https://github.com/matrixheaven/fsh/blob/main/tests/windows/tool_encoding.py) from this directory. It checks the staged commands in English and Chinese on code pages 936 and 65001.

~~~powershell
python -B -X utf8 ../fsh/tests/windows/tool_encoding.py target/test-install/fsh.exe --bin target/test-install/bin --all-tools
~~~

## Source and compatibility

Cargo uses the local runtime/ crate and this checkout’s Cargo.lock. After cargo fetch --locked, builds and tests can run with --offline, without Git or a shell checkout. Keep the runtime version and sources identical across repositories when updating the shared code. The command launch adapter in src/shell.rs does not parse shell programs.

On Windows, pair the shell and the tools image with the same [Cargo package version](Cargo.toml). The installer checks the embedded product and file versions before packaging. For results from older builds, use the SHA-256 hashes in the workflow report to identify the tested pair.

The installer and shell integration tests are maintained in fsh. Changes to command names also require updating its static completion data. See [LICENSE](LICENSE) and [NOTICE](NOTICE) for project credits.

### Upstream credits

[less 710](tools/less/) is a separate program by Mark Nudelman, with Henry Spencer’s regular expression engine. It retains its original CLI and console handling. See [notices](tools/less/NOTICE) and [distribution records](sources.json).

The Windows APIs use Microsoft's [windows-rs](https://github.com/microsoft/windows-rs) bindings. Compression uses [flate2](https://github.com/rust-lang/flate2-rs) with [miniz_oxide](https://github.com/Frommi/miniz_oxide). Other components include [regex](https://github.com/rust-lang/regex) and [RustCrypto hashes](https://github.com/RustCrypto/hashes). See the [locked versions and source links](THIRD_PARTY_LICENSES.md) and [full notices](THIRD_PARTY_LICENSE_TEXTS.txt).

Credit each port or adaptation in the affected source and project notices. Record the original authors and copyright holders, upstream URL, revision, source files and local changes. Preserve the applicable license and notices. Cargo metadata only covers package dependencies. Review separate programs and their bundled components individually before redistributing them.

## Windows workflow tests

[Workflow results, limitations and reproduction steps](docs/WORKFLOWS-v2.7.md) cover S201–S208. The tests use disposable directories and report skipped checks when a reference program, trusted share or permission is unavailable.

~~~powershell
python -B -X utf8 tests/workflows27.py ../fsh/target/release/flash-sh.exe target/release/fsh-tools.exe --jobs ../fsh/tests/windows -v
~~~
