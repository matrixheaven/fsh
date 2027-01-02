# encoding_rs

[S239](https://github.com/matrixheaven/fsh/blob/main/docs/ROADMAP-v2.8.md#batch-4) · [库索引](../) · [hsivonen/encoding_rs](https://github.com/hsivonen/encoding_rs/tree/8e8556af3cf976392b993a9dbe07456a5ef58469) · (Apache-2.0 OR MIT) AND BSD-3-Clause

采用 0.8.44 原始 crate，启用 fast-gb-hanzi-encode。Mozilla Foundation 的代码选 MIT，WHATWG 映射表另附 BSD-3-Clause。保留 LICENSE-MIT 和 LICENSE-WHATWG 全文，见[随包许可](../../THIRD_PARTY_LICENSE_TEXTS.txt)。

fsh-tools 自行维护参数、UTF 校验和源字节偏移。仅调用 GBK 的无替换编解码接口，先限制为单、双字节，避免意外接受 GB18030 四字节。Windows CP936 只作实测对照。升级需复核映射、体积和许可，回退时恢复 Cargo.lock 并重跑 tests/optional28.py。

相关入口　[iconv](../../tools/iconv/)
