# Sourced by the packaging scripts: the notices that go with every binary.
notices() {
    mkdir -p "$1"
    cp LICENSE THIRD_PARTY.md "$1/"
    cp crates/lyricflow-core/assets/LICENSE-unidic.txt "$1/"
    cp crates/lyricflow-core/vendor/mediaremote-adapter/LICENSE "$1/LICENSE-mediaremote-adapter.txt"
}
