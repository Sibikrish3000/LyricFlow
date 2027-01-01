# Sourced by the packaging scripts: the notices that go with every binary.
notices() {
    mkdir -p "$1"
    cp LICENSE THIRD_PARTY.md "$1/"
    cp crates/lyricflow-core/assets/LICENSE-unidic.txt "$1/"
    cp crates/lyricflow-core/vendor/mediaremote-adapter/LICENSE "$1/LICENSE-mediaremote-adapter.txt"
    # Every Rust library's own notice. ponytail: all systems' libraries, not only this one's.
    crates=$(mktemp -d)
    cargo vendor --locked --quiet "$crates/v" >/dev/null
    for crate in "$crates"/v/*/; do
        echo
        echo "==== $(basename "$crate"): $(sed -n 's/^license = "\(.*\)"/\1/p' "$crate/Cargo.toml")"
        find "$crate" -maxdepth 1 -type f \( -iname 'license*' -o -iname 'copying*' -o -iname 'notice*' -o -iname 'unlicense*' \) -exec cat {} +
    done >"$1/LICENSES-rust-libraries.txt"
    rm -r "$crates"
}
