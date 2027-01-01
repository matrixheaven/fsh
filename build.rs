mod version;
fn main() {
    version::embed("fsh-tools", "Optional command-line tools for fsh");
    version::embed("fsh-checks", "Encoding and checksums for fsh");
    version::embed("fsh-text", "Text processing for fsh");
    version::embed("fsh-system", "Windows process, disk and memory information");
    version::embed("truncate", "Resize files");
    let target = std::env::var("TARGET").unwrap();
    if target.contains("windows-gnu") {
        println!("cargo:rustc-link-arg=-Wl,--stack,8388608");
    } else if target.contains("windows-msvc") {
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
}
