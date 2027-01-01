# fsh-tools

Optional command-line tools for [fsh](https://github.com/matrixheaven/fsh). See [tools.txt](tools.txt) for all 71 entry points. The Windows installer in the main repository selects all commands by default. A shell-only installation has no tools image.

## Build and test

Use Python 3.10+, Git, stable Rust and a full clone of fsh alongside this checkout. From this directory on Windows:

~~~powershell
cargo build --manifest-path ../fsh/Cargo.toml --locked --release
python build.py --shell ../fsh --stage-shell ../fsh/target/release/flash-sh.exe
python build.py --shell ../fsh --test
$env:PATH = "$PWD/target/test-install/bin;$env:PATH"
./target/test-install/fsh.exe -c 'type -a awk; echo hello | awk "{print}"'
~~~

On Linux supply the executable without the .exe suffix and use a colon-separated PATH. Use a filesystem with hard links. The staging directory is disposable.

The image uses its executable name for dispatch. Keep the selected links and fsh-tools.exe together under bin, with fsh.exe one directory above. Some operations such as awk system(), sed e, xargs and find -exec launch the companion shell. External commands resolve via PATH. Place another implementation earlier or use its absolute path. Run each command with --help for supported options. The tools implement subsets of the corresponding Unix utilities.

## Source and compatibility

The tool implementations and their unit tests live here. During the transition build.py extracts the process, encoding, shell and I/O runtime from fsh commit ee2f4ae900d5b0c95159acf011cd30072536a01c into target/runtime. It overlays these sources and builds with this repository’s Cargo.lock. A shallow fsh clone without that commit cannot build the tools. Building the current shell has no dependency on this repository. See [S186](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.7.md#architecture) for the remaining separation work.

The installer and cross-repository workflow regressions are maintained in fsh. Changes to command names also require updating its static completion data. MIT license, see LICENSE and NOTICE.
