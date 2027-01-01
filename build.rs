mod version;
fn main() {
    version::embed("fsh-tools", "Optional command-line tools for fsh");
    let target = std::env::var("TARGET").unwrap();
    if target.contains("windows-gnu") {
        println!("cargo:rustc-link-arg=-Wl,--stack,8388608");
    } else if target.contains("windows-msvc") {
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
}
