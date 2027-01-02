# 第三方 Rust 组件许可清单

按各仓库 Cargo.lock 汇总，包括平台专用、构建时和可选依赖。实际链接范围用 cargo tree --locked -e normal --target 目标三元组 核对。
lzma-rust2 采用 Apache-2.0，libbz2-rs-sys 采用 bzip2-1.0.6，其余选用 MIT 许可。encoding_rs 另附 WHATWG BSD-3-Clause。unicode-ident 另附 Unicode-3.0。见[完整声明](THIRD_PARTY_LICENSE_TEXTS.txt)。

独立程序 less 710 使用 Less License，附带 regexp.c 声明。见[随包来源和许可](https://github.com/matrixheaven/fsh-tools/blob/main/tools/less/NOTICE)及安装目录 SOURCES.txt。

| crate | 版本 | 所属仓库 | 许可表达式 | 上游 |
|---|---|---|---|---|
| adler2 | 2.0.1 | fsh-tools | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| aho-corasick | 1.1.5 | fsh-tools | Unlicense OR MIT | https://github.com/BurntSushi/aho-corasick |
| block-buffer | 0.12.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| bzip2 | 0.6.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/trifectatechfoundation/bzip2-rs |
| cfg-if | 1.0.5 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| const-oid | 0.10.3 | fsh-tools | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| core_detect | 1.0.0 | fsh-tools | MIT/Apache-2.0 | https://github.com/thomcc/core_detect |
| cpufeatures | 0.3.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| crc32fast | 1.5.6 | fsh-tools | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| crypto-common | 0.2.2 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| data-encoding | 2.12.0 | fsh-tools | MIT | https://github.com/ia0/data-encoding |
| digest | 0.11.3 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| encoding_rs | 0.8.44 | fsh-tools | (Apache-2.0 OR MIT) AND BSD-3-Clause | https://github.com/hsivonen/encoding_rs |
| flate2 | 1.1.11 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| hybrid-array | 0.4.15 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array |
| libbz2-rs-sys | 0.2.8 | fsh-tools | bzip2-1.0.6 | https://github.com/trifectatechfoundation/libbzip2-rs |
| libc | 0.2.191 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| lzma-rust2 | 0.27.0 | fsh-tools | Apache-2.0 | https://github.com/hasenbanck/lzma-rust2/ |
| md-5 | 0.11.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| memchr | 2.8.3 | fsh-tools | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| miniz_oxide | 0.9.1 | fsh-tools | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| multiversion_no_op | 1.0.0 | fsh-tools | Apache-2.0 OR MIT | https://github.com/hsivonen/multiversion_no_op |
| regex | 1.13.2 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-automata | 0.4.19 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.12 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| rustc-hash | 2.1.3 | fsh-tools | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash |
| rustversion | 1.0.23 | fsh-tools | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| scopeguard | 1.2.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| sha1 | 0.11.0 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| sha2 | 0.11.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| simd-adler32 | 0.3.10 | fsh-tools | MIT | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | 0.1.5 | fsh-tools | MIT OR Apache-2.0 | https://github.com/rusticstuff/simdutf8 |
| typenum | 1.20.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| unicode-segmentation | 1.13.3 | fsh-tools | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| unicode-width | 0.2.3 | fsh-tools | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| windows-link | 0.2.1 | fsh-tools | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | fsh-tools | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
