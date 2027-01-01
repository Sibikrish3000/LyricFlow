//! Builds the macOS now-playing helper, which player/mac.rs embeds.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let helper = Path::new("vendor/mediaremote-adapter");
    println!("cargo::rerun-if-changed={}", helper.display());
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let sources: Vec<PathBuf> = ["adapter", "private", "utility"]
        .iter()
        .flat_map(|d| std::fs::read_dir(helper.join("src").join(d)).expect("the helper's sources are in the repository"))
        .map(|e| e.expect("readable folder").path())
        .filter(|p| p.extension().is_some_and(|e| e == "m"))
        .collect();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo")).join("MediaRemoteAdapter");
    // Both architectures: /usr/bin/perl loads it, and may run as either.
    let status = Command::new("/usr/bin/clang")
        .args(["-dynamiclib", "-O2", "-fobjc-arc", "-fvisibility=default", "-arch", "arm64", "-arch", "x86_64", "-mmacosx-version-min=11.0"])
        .args(["-framework", "Foundation", "-framework", "AppKit", "-framework", "UniformTypeIdentifiers"])
        .arg("-I")
        .arg(helper.join("include"))
        .arg("-I")
        .arg(helper.join("src"))
        .arg("-o")
        .arg(&out)
        .args(&sources)
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("building the now-playing helper failed ({s})"),
        Err(e) => panic!("building the now-playing helper needs Apple's command line tools (run `xcode-select --install`): {e}"),
    }
}
