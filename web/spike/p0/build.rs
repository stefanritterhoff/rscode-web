// Copies the codicon font next to the module so the spike can `include_bytes!` it.
//
// The pane icons and the explorer's rows draw with this font, the way VS Code does: neither
// embedded text font has U+EAF0 (files), U+EA6D (search), U+EAD8 (debug), U+EA83 (folder) or
// U+EA7B (file), so drawing those codepoints with Lilex renders .notdef boxes.
//
// The font is committed beside this file rather than read out of $VSCODE_SRC, because VS Code
// does not track it: .gitignore in the vscode repository lists
// `src/vs/base/browser/ui/codicons/codicon/codicon.ttf`, and its own build writes it there from
// node_modules/@vscode/codicons. A source-only checkout - which is what CI clones, sparse and
// without a pnpm install - therefore has no copy at all, and a build script that read the tree
// panicked there: cargo exited 101 and the gh-pages publish never ran. `codicon.LICENSE` beside
// this file records where the font came from and under which licence.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR for build scripts"),
    );
    let font = manifest.join("codicon.ttf");
    println!("cargo::rerun-if-changed={}", font.display());
    let bytes = std::fs::read(&font).unwrap_or_else(|error| {
        panic!("codicon.ttf not found at {} ({error}): it is committed beside build.rs", font.display())
    });
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR for build scripts"));
    std::fs::write(out.join("codicon.ttf"), &bytes).expect("write codicon.ttf to OUT_DIR");

    // The file-icon font, for the same reason: `seti.ttf` is converted once from VS Code's
    // `extensions/theme-seti/icons/seti.woff` by `web/tools/seti-icons.mjs` and committed beside
    // this file, because a woff is not a font any text stack here can load and CI has no converter.
    let seti = manifest.join("seti.ttf");
    println!("cargo::rerun-if-changed={}", seti.display());
    let bytes = std::fs::read(&seti).unwrap_or_else(|error| {
        panic!("seti.ttf not found at {} ({error}): it is committed beside build.rs", seti.display())
    });
    std::fs::write(out.join("seti.ttf"), &bytes).expect("write seti.ttf to OUT_DIR");
}
