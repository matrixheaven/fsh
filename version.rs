//! Build-time only. The resource contains no SDK headers and preserves the
//! full Cargo version string independently from the four numeric PE words.
use std::{env, fs, path::PathBuf, process::Command};

fn compiler() -> PathBuf {
    if let Some(rc) = env::var_os("RC") {
        return rc.into();
    }
    if let Some(base) = env::var_os("ProgramFiles(x86)") {
        let host = match env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => "x86",
        };
        let kits = PathBuf::from(base).join("Windows Kits/10/bin");
        if let Some(rc) = fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|d| d.path().join(host).join("rc.exe"))
            .filter(|p| p.is_file())
            .max()
        {
            return rc;
        }
    }
    "rc.exe".into()
}

pub fn embed(name: &str, description: &str) {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WINDRES");
    println!("cargo:rerun-if-changed=version.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let flags = if env::var("CARGO_PKG_VERSION_PRE").unwrap().is_empty() {
        0
    } else {
        2
    };
    let [a, b, c] = ["MAJOR", "MINOR", "PATCH"].map(|part| {
        env::var(format!("CARGO_PKG_VERSION_{part}"))
            .unwrap()
            .parse::<u16>()
            .expect("PE version components must fit u16")
    });
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = dir.join("version.rc");
    fs::write(
        &rc,
        format!(
            r#"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEFLAGSMASK 0x3f
FILEFLAGS {flags}
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "ProductName", "{name}\0"
   VALUE "FileDescription", "{description}\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductVersion", "{version}\0"
   VALUE "OriginalFilename", "{name}.exe\0"
   VALUE "InternalName", "{name}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
        ),
    )
    .unwrap();
    let gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let out = dir.join(if gnu { "version.o" } else { "version.res" });
    let mut command = if gnu {
        let mut c = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        c.args(["-O", "coff", "-i"]).arg(rc).arg("-o").arg(&out);
        c
    } else {
        let mut c = Command::new(compiler());
        c.args(["/nologo", "/fo"]).arg(&out).arg(rc);
        c
    };
    assert!(
        command
            .status()
            .expect("install Windows SDK rc.exe or set RC (MinGW: WINDRES)")
            .success(),
        "failed to compile VERSIONINFO"
    );
    println!(
        "cargo:rustc-link-arg-bin={}={}",
        env::var("CARGO_PKG_NAME").unwrap(),
        out.display()
    );
}
