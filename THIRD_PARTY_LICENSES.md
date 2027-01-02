# 第三方 Rust 组件许可清单

按各仓库 Cargo.lock 汇总，包括平台专用、构建时和可选依赖。实际链接范围用 cargo tree --locked -e normal --target 目标三元组 核对。
constant_time_eq 采用 MIT-0，lzma-rust2 和 sevenz-rust2 采用 Apache-2.0，libbz2-rs-sys 采用 bzip2-1.0.6，Zstandard 和 Brotli 相关组件采用随包 BSD 条款，brotli 另附 MIT。其余选用 MIT 许可。encoding_rs 另附 WHATWG BSD-3-Clause。unicode-ident 另附 Unicode-3.0。见[完整声明](THIRD_PARTY_LICENSE_TEXTS.txt)。

独立程序 less 710 使用 Less License，附带 regexp.c 声明。见[随包来源和许可](https://github.com/matrixheaven/fsh/blob/main/tools/commands/less/NOTICE)及安装目录 SOURCES.txt。

| crate | 版本 | 所属仓库 | 许可表达式 | 上游 |
|---|---|---|---|---|
| adler2 | 2.0.1 | fsh-tools | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| aho-corasick | 1.1.5 | fsh, fsh-tools | Unlicense OR MIT | https://github.com/BurntSushi/aho-corasick |
| alloc-no-stdlib | 3.0.0 | fsh-tools | BSD-3-Clause | https://github.com/dropbox/rust-alloc-no-stdlib |
| alloc-stdlib | 0.3.0 | fsh-tools | BSD-3-Clause | https://github.com/dropbox/rust-alloc-no-stdlib |
| bitflags | 2.13.4 | fsh-tools | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| block-buffer | 0.12.1 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| brotli | 9.1.6 | fsh-tools | BSD-3-Clause AND MIT | https://github.com/dropbox/rust-brotli |
| brotli-decompressor | 6.4.3 | fsh-tools | BSD-3-Clause/MIT | https://github.com/dropbox/rust-brotli-decompressor |
| bumpalo | 3.20.4 | fsh-tools | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo |
| bzip2 | 0.6.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/trifectatechfoundation/bzip2-rs |
| cc | 1.17.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| cfg-if | 1.0.5 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| cfg_aliases | 0.2.2 | fsh-tools | MIT | https://github.com/katharostech/cfg_aliases |
| const-oid | 0.10.3 | fsh-tools | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| constant_time_eq | 0.6.2 | fsh-tools | CC0-1.0 OR MIT-0 OR Apache-2.0 | https://codeberg.org/cesarb/constant_time_eq |
| core_detect | 1.0.0 | fsh-tools | MIT/Apache-2.0 | https://github.com/thomcc/core_detect |
| cpufeatures | 0.3.1 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| crc32fast | 1.5.6 | fsh-tools | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| crypto-common | 0.2.2 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| data-encoding | 2.12.0 | fsh-tools | MIT | https://github.com/ia0/data-encoding |
| deranged | 0.5.9 | fsh-tools | MIT OR Apache-2.0 | https://github.com/jhpratt/deranged |
| digest | 0.11.3 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| ed25519-compact | 2.8.0 | fsh | MIT | https://github.com/jedisct1/rust-ed25519-compact |
| encoding_rs | 0.8.44 | fsh-tools | (Apache-2.0 OR MIT) AND BSD-3-Clause | https://github.com/hsivonen/encoding_rs |
| equivalent | 1.0.3 | fsh, fsh-tools | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| errno | 0.3.15 | fsh-tools | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno |
| fastrand | 2.5.0 | fsh-tools | Apache-2.0 OR MIT | https://github.com/smol-rs/fastrand |
| filetime | 0.2.30 | fsh-tools | MIT/Apache-2.0 | https://github.com/alexcrichton/filetime |
| find-msvc-tools | 0.1.19 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| flate2 | 1.1.11 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| futures-core | 0.3.34 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-task | 0.3.34 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-util | 0.3.34 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| getrandom | 0.4.4 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| hashbrown | 0.17.2 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hybrid-array | 0.4.15 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array |
| indexmap | 2.15.0 | fsh, fsh-tools | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| itoa | 1.0.19 | fsh | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| jobserver | 0.1.36 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/jobserver-rs |
| js-sys | 0.3.109 | fsh-tools | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| libbz2-rs-sys | 0.2.8 | fsh-tools | bzip2-1.0.6 | https://github.com/trifectatechfoundation/libbzip2-rs |
| libc | 0.2.191 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| linux-raw-sys | 0.12.1 | fsh-tools | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| lz4_flex | 1.0.1 | fsh-tools | MIT | https://github.com/pseitz/lz4_flex |
| lzma-rust2 | 0.27.0 | fsh-tools | Apache-2.0 | https://github.com/hasenbanck/lzma-rust2/ |
| md-5 | 0.11.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| memchr | 2.8.3 | fsh, fsh-tools | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| miniz_oxide | 0.9.1 | fsh-tools | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| multiversion_no_op | 1.0.0 | fsh-tools | Apache-2.0 OR MIT | https://github.com/hsivonen/multiversion_no_op |
| nix | 0.32.0 | fsh-tools | MIT | https://github.com/nix-rust/nix |
| num-conv | 0.2.2 | fsh-tools | MIT OR Apache-2.0 | https://github.com/jhpratt/num-conv |
| once_cell | 1.21.4 | fsh-tools | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| pin-project-lite | 0.2.19 | fsh-tools | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| pkg-config | 0.3.34 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/pkg-config-rs |
| powerfmt | 0.2.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/jhpratt/powerfmt |
| proc-macro2 | 1.0.107 | fsh | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| proc-macro2 | 1.0.113 | fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| quote | 1.0.47 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| r-efi | 7.2.0 | fsh-tools | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| regex | 1.13.2 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-automata | 0.4.19 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.12 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| rustc-hash | 2.1.3 | fsh, fsh-tools | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash |
| rustix | 1.1.6 | fsh-tools | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustversion | 1.0.23 | fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| scopeguard | 1.2.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| serde | 1.0.230 | fsh | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | 1.0.230 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive | 1.0.230 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json | 1.0.157 | fsh | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| serde_spanned | 1.1.3 | fsh | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| sevenz-rust2 | 0.30.0 | fsh-tools | Apache-2.0 | https://github.com/hasenbanck/sevenz-rust |
| sha1 | 0.11.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| sha2 | 0.11.1 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| shlex | 2.0.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex |
| simd-adler32 | 0.3.10 | fsh-tools | MIT | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | 0.1.5 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rusticstuff/simdutf8 |
| slab | 0.4.12 | fsh-tools | MIT | https://github.com/tokio-rs/slab |
| syn | 2.0.119 | fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | 3.0.10 | fsh | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | 3.0.15 | fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| tar | 0.4.47 | fsh-tools | MIT OR Apache-2.0 | https://github.com/composefs/tar-rs |
| tempfile | 3.27.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/Stebalien/tempfile |
| time | 0.3.55 | fsh-tools | MIT OR Apache-2.0 | https://github.com/time-rs/time |
| time-core | 0.1.9 | fsh-tools | MIT OR Apache-2.0 | https://github.com/time-rs/time |
| tokio | 1.55.1 | fsh-tools | MIT | https://github.com/tokio-rs/tokio |
| toml | 1.2.1+spec-1.1.0 | fsh | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_datetime | 1.1.3+spec-1.1.0 | fsh | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_parser | 1.1.5+spec-1.1.0 | fsh | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_writer | 1.2.0+spec-1.1.0 | fsh | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| twox-hash | 2.1.5 | fsh-tools | MIT | https://github.com/shepmaster/twox-hash |
| typed-path | 0.13.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/chipsenkbeil/typed-path |
| typenum | 1.20.1 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| unicode-ident | 1.0.27 | fsh, fsh-tools | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| unicode-segmentation | 1.13.3 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| unicode-width | 0.2.2 | fsh | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| unicode-width | 0.2.3 | fsh-tools | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| wasm-bindgen | 0.2.132 | fsh-tools | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen |
| wasm-bindgen-macro | 0.2.132 | fsh-tools | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| wasm-bindgen-macro-support | 0.2.132 | fsh-tools | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| wasm-bindgen-shared | 0.2.132 | fsh-tools | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| windows-link | 0.2.1 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | fsh, fsh-tools | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| winnow | 1.0.5 | fsh | MIT | https://github.com/winnow-rs/winnow |
| zeroize | 1.9.2 | fsh-tools | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zeroize_derive | 1.5.0 | fsh-tools | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zip | 9.10.1 | fsh-tools | MIT | https://github.com/zip-rs/zip2 |
| zmij | 1.0.23 | fsh | MIT | https://github.com/dtolnay/zmij |
| zstd | 0.14.6 | fsh-tools | BSD-3-Clause | https://github.com/gyscos/zstd-rs |
| zstd-safe | 8.5.0 | fsh-tools | BSD-3-Clause | https://github.com/gyscos/zstd-rs |
| zstd-sys | 2.2.1+zstd.1.6.0 | fsh-tools | BSD-3-Clause AND BSD-2-Clause | https://github.com/gyscos/zstd-rs |
