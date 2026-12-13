// Copies VS Code's codicon font into OUT_DIR so the spike can `include_bytes!` it.
//
// The pane icons and the explorer's rows draw with this font, the way VS Code does: neither
// embedded text font has U+EAF0 (files), U+EA6D (search), U+EAD8 (debug), U+EA83 (folder) or
// U+EA7B (file), so drawing those codepoints with Lilex renders .notdef boxes.
//
// The tree is read the way `native/vscode_src.rs` reads it, so a checkout with VSCODE_SRC
// pointing somewhere else keeps working: $VSCODE_SRC relative to the repo root, else
// `upstream/`. A tree without the font fails the build here rather than shipping boxes.

use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-env-changed=VSCODE_SRC");
    // .../web/spike/p0 -> the repo root, three levels up.
    let repo = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR for build scripts"),
    )
    .join("../../..");
    let tree = PathBuf::from(
        std::env::var_os("VSCODE_SRC").unwrap_or_else(|| "upstream".into()),
    );
    let tree = repo.join(&tree);
    let font = tree.join("src/vs/base/browser/ui/codicons/codicon/codicon.ttf");
    println!("cargo::rerun-if-changed={}", font.display());
    let bytes = std::fs::read(&font).unwrap_or_else(|error| {
        panic!(
            "codicon.ttf not found at {} ({error}): set VSCODE_SRC to a VS Code checkout, or clone one into upstream/",
            font.display()
        )
    });
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR for build scripts"));
    std::fs::write(out.join("codicon.ttf"), &bytes).expect("write codicon.ttf to OUT_DIR");
}
