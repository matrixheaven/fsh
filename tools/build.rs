mod version;
fn main() {
    version::embed("fsh-tools", "Optional command-line tools for fsh");
    version::embed("fsh-checks", "Encoding and checksums for fsh");
    version::embed("fsh-text", "Text processing for fsh");
    version::embed("fsh-system", "Windows process, disk and memory information");
    version::embed("truncate", "Resize files");
    version::embed("column", "Align text columns");
    version::embed("xxd", "Hex dump and reverse");
    version::embed("iconv", "Convert text encodings");
    version::embed("file", "Identify file contents");
    version::embed("fsh-xz", "XZ and legacy LZMA");
    version::embed("fsh-bz", "Bzip2 compression");
    version::embed("zcat", "Stream gzip members");
    version::embed("fsh-archive", "TAR, ZIP and 7z archives");
    version::embed("fsh-zstd", "Stream compression (fsh-zstd)");
    version::embed("lz4", "Stream compression (lz4)");
    version::embed("brotli", "Stream compression (brotli)");
    version::embed("patch", "Apply unified text patches");
    let target = std::env::var("TARGET").unwrap();
    if target.contains("windows-gnu") {
        println!("cargo:rustc-link-arg=-Wl,--stack,8388608");
    } else if target.contains("windows-msvc") {
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
}
