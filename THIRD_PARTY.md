# Code from other projects

LyricFlow is GPL-3.0-only (see `LICENSE`). It includes or adapts:

| Project | Licence | Used in |
|---|---|---|
| [mediaremote-adapter](https://github.com/ungive/mediaremote-adapter), commit `9e9dcbe` | BSD-3-Clause | `crates/lyricflow-core/vendor/mediaremote-adapter`, unchanged |
| [Prism](https://github.com/Yigder/Prism) | GPL-3.0 | `parse/`, `matching.rs`, `sources/` in `lyricflow-core`, rewritten in Rust |
| [aeri](https://github.com/grapedjuice/aeri) | GPL-3.0-only | `japanese.rs`, `language.rs` in `lyricflow-core` |
| [UniDic](https://clrd.ninjal.ac.jp/unidic/) word list, by way of aeri | BSD-3-Clause | `crates/lyricflow-core/assets/unidic.tsv` |

The Japanese dictionary (IPADIC, built by [lindera](https://github.com/lindera/lindera)) is downloaded when first needed and comes with its own notice.
