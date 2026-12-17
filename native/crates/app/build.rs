//! The NLS index: every `localize`/`localize2` call of src/vs with literal key and message, as
//! `module\tkey\tmessage` lines (the message's escapes kept), for the display language (src/nls.rs).
//! The built-in extensions' `contributes.languages` and `contributes.grammars` and the files they name, for the
//! wasm build (`src/languages/web.rs`), which has no extension folder to read them from: as metadata compiled into the
//! module, and as the grammar bodies a page fetches (`src/languages/assets.rs`).
//! The binary's own Info.plist, for a run outside RSCode.app (`cargo run`), and the Dock icons; on Windows the
//! executable's icon and version resource.

use std::path::Path;

include!("../../vscode_src.rs");
// Which extension contributes which language, which grammar files and which language configurations: the table both
// this script writes and `src/languages/assets.rs`'s host test reads, so the two cannot describe different trees.
include!("src/languages/assets.rs");

fn main() {
    // The build stamp the status bar shows: without this a new stamp would be cached with the old fingerprint.
    println!("cargo::rerun-if-env-changed=RCSCODE_BUILD_STAMP");
    let vscode = emit_vscode_src();
    let src = vscode.join("src");
    println!("cargo::rerun-if-changed={}", src.join("vs").display());
    let call = regex::Regex::new(r#"\blocalize2?\(\s*(?:'([^']+)'|"([^"]+)"|\{\s*key:\s*['"]([^'"]+)['"](?:[^{}]|\{[^{}]*\})*\})\s*,\s*(?:"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)'|`((?:[^`\\]|\\.)*)`)"#).unwrap();
    let mut index = String::new();
    let mut files = Vec::new();
    collect_ts(&src.join("vs"), &mut files);
    files.sort();
    for file in files {
        let module = file.strip_prefix(&src).unwrap().with_extension("").to_string_lossy().replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        for captures in call.captures_iter(&text) {
            let key = captures.get(1).or(captures.get(2)).or(captures.get(3)).unwrap().as_str();
            let message = captures.get(4).or(captures.get(5)).or(captures.get(6)).unwrap().as_str();
            if message.contains('\t') || message.contains('\n') {
                continue;
            }
            index.push_str(&format!("{module}\t{key}\t{message}\n"));
        }
    }
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("nls_index.tsv"), index).unwrap();
    emit_languages(&vscode);
    match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => {
            embed_info_plist();
            render_app_icons();
        }
        "windows" => embed_windows_resources(&vscode),
        _ => {}
    }
}

/// The built-in extensions' languages and grammars, for the wasm build: a page has no extension host to scan and no
/// extension folder to read a grammar out of, so `src/languages/web.rs` gets the metadata at compile time and the
/// grammar bodies as files it fetches (`web/plan.md`, N17).
///
/// Every folder that contributes a language or a grammar is taken (`src/languages/assets.rs` `layout`, `SKIPPED`), not
/// the two `LANGUAGES` this function once named: that list existed because a grammar whose dialect the shim could not
/// run would be a promise the build could not keep (`crates/onig-wasm`), and with a lookaround-capable engine 15,487 of
/// the 17,387 built-in patterns compile, so the whole set is worth carrying - fetched, so a language nobody opens costs
/// nothing.
///
/// What it writes into `OUT_DIR`:
///
/// - `languages.json`, one entry per extension: its id, the folder it would have been scanned from
///   (`/extensions/<name>`), and a `description` shaped like the manifest a scan hands `Languages::new`
///   (`extensionsScannerService.ts` keeps the whole package.json; only `contributes` is read). Compiled in, because
///   the language registry has to answer "this is a Rust file" before any grammar exists.
/// - `languages_files.rs`, the language configurations: one `match` arm per `contributes.languages[].configuration`,
///   each an `include_str!` of the emitted copy. Compiled in, because `Languages::register` reads it while the window
///   is built - a file whose grammar has not arrived still brackets, folds and comments.
/// - `grammars/<extension>/<path>`, a copy of every file those contributions name, and `grammars/manifest.json`,
///   language id -> the grammar files a page fetches when that language is opened. Copied to `web/app/dist/grammars/`
///   by `web/tools/build-app.sh`, so a fetch is same-origin and CI publishes it.
///
/// An input the build names is an error rather than a smaller page: a `REQUIRED` folder the checkout lacks, or a file
/// a contribution names and the checkout does not have, panics here with the message that names it (`web/env.md`).
fn emit_languages(vscode: &Path) {
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() != Ok("wasm") {
        return;
    }
    let extensions = vscode.join("extensions");
    println!("cargo::rerun-if-changed={}", extensions.display());
    let languages = layout(&extensions).unwrap_or_else(|error| panic!("{error}"));
    for extension in &languages.extensions {
        println!("cargo::rerun-if-changed={}", extensions.join(extension.location.trim_start_matches("/extensions/")).join("package.json").display());
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let grammars = out.join("grammars");
    // Removed, not merged: a checkout that lost an extension would otherwise keep publishing its grammar files, and
    // `web/tools/build-app.sh` copies this tree as it stands.
    let _ = std::fs::remove_dir_all(&grammars);
    for file in &languages.files {
        let target = grammars.join(&file.emitted);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(&file.source, &target).unwrap();
    }
    std::fs::create_dir_all(&grammars).unwrap();
    std::fs::write(grammars.join("manifest.json"), serde_json::to_string(&languages.manifest).unwrap()).unwrap();
    let contributions: Vec<serde_json::Value> = languages
        .extensions
        .iter()
        .map(|extension| serde_json::json!({ "id": extension.id, "location": extension.location, "description": { "contributes": extension.contributes } }))
        .collect();
    std::fs::write(out.join("languages.json"), serde_json::to_string(&contributions).unwrap()).unwrap();
    let mut list = String::from(
        "// Generated by crates/app/build.rs from $VSCODE_SRC: the language configuration files the built-in\n\
         // extensions contribute, by the key `Languages::register` composes at run time. Do not edit.\n\
         /// The text of a language configuration a built-in extension contributes, `None` for one this build does\n\
         /// not carry. The grammars are not here: a page fetches those (`src/languages/web.rs`).\n\
         pub(super) fn text(path: &str) -> Option<&'static str> {\n\
         \x20   let text = match path {\n",
    );
    for file in languages.files.iter().filter(|file| !file.grammar) {
        let key = &file.key;
        list.push_str(&format!("        {key:?} => include_str!(concat!(env!(\"OUT_DIR\"), {emitted:?})),\n", emitted = format!("/grammars/{}", file.emitted)));
    }
    list.push_str(&format!(
        "        _ => return None,\n    }};\n    Some(text)\n}}\n"
    ));
    std::fs::write(out.join("languages_files.rs"), list).unwrap();
}


/// The executable's icon and version resource (resources/win32/code.ico and the VERSIONINFO electron.rc fills):
/// Explorer, the taskbar and GPUI's window class (gpui_windows `load_icon`, icon id 1) show port/AppIcon.ico,
/// ImageMagick's 16-256 px render of port/AppIcon.png.
fn embed_windows_resources(vscode: &Path) {
    let port = manifest_dir().join("../../../port");
    let upstream_package = vscode.join("package.json");
    for file in [port.join("AppIcon.ico"), port.join("product.json"), upstream_package.clone()] {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    let product: serde_json::Value = serde_json::from_slice(&std::fs::read(port.join("product.json")).unwrap()).unwrap();
    let package: serde_json::Value = serde_json::from_slice(&std::fs::read(&upstream_package).unwrap()).unwrap();
    let version = format!("{}.{}", package["version"].as_str().unwrap(), product["release"]);
    let name = product["nameLong"].as_str().unwrap();
    let executable = product["applicationName"].as_str().unwrap();
    let icon = port.join("AppIcon.ico").display().to_string().replace('\\', "/");
    let numbers = version.replace('.', ",");
    let rc = format!(
        "1 ICON \"{icon}\"\n1 VERSIONINFO\nFILEVERSION {numbers}\nPRODUCTVERSION {numbers}\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"CompanyName\", \"{name}\"\n      VALUE \"FileDescription\", \"{name}\"\n      VALUE \"FileVersion\", \"{version}\"\n      VALUE \"InternalName\", \"{executable}\"\n      VALUE \"OriginalFilename\", \"{executable}.exe\"\n      VALUE \"ProductName\", \"{name}\"\n      VALUE \"ProductVersion\", \"{version}\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
    );
    let path = Path::new(&std::env::var("OUT_DIR").unwrap()).join("rscode.rc");
    std::fs::write(&path, rc).unwrap();
    embed_resource::compile(&path, embed_resource::NONE).manifest_optional().unwrap();
}

/// An unbundled executable takes CFBundleName from its `__TEXT,__info_plist` section: the app menu and the Dock
/// name the product instead of the executable.
fn embed_info_plist() {
    let product = manifest_dir().join("../../../port/product.json");
    println!("cargo::rerun-if-changed={}", product.display());
    let product: serde_json::Value = serde_json::from_slice(&std::fs::read(&product).unwrap()).unwrap();
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleName</key><string>{}</string><key>CFBundleDisplayName</key><string>{}</string></dict></plist>\n",
        product["nameShort"].as_str().unwrap(),
        product["nameLong"].as_str().unwrap()
    );
    let path = Path::new(&std::env::var("OUT_DIR").unwrap()).join("Info.plist");
    std::fs::write(&path, plist).unwrap();
    println!("cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", path.display());
}

/// port/AppIcon.icon, port/AppIconBars.icon and port/AppIconBarsCream.icon rendered by Icon Composer's ictool, light (`Default`) and `Dark`,
/// as `<icon>-<rendition>.png`: the Dock icons app_icon.rs sets. 412 px in a 512 px canvas, Apple's 824/1024 icon grid.
fn render_app_icons() {
    let developer = std::process::Command::new("xcode-select").arg("-p").output().expect("xcode-select runs (Xcode installed)");
    let developer = String::from_utf8(developer.stdout).unwrap();
    let ictool = Path::new(developer.trim()).parent().unwrap().join("Applications/Icon Composer.app/Contents/Executables/ictool");
    let out = std::env::var("OUT_DIR").unwrap();
    for name in ["AppIcon", "AppIconBars", "AppIconBarsCream"] {
        let icon = manifest_dir().join(format!("../../../port/{name}.icon"));
        println!("cargo::rerun-if-changed={}", icon.display());
        for rendition in ["Default", "Dark"] {
            let png = Path::new(&out).join(format!("{name}-{rendition}.png"));
            let rendered = std::process::Command::new(&ictool)
                .arg(&icon)
                .args(["--export-image", "--platform", "macOS", "--rendition", rendition, "--width", "412", "--height", "412", "--scale", "1", "--output-file"])
                .arg(&png)
                .stdout(std::process::Stdio::null())
                .status()
                .expect("ictool runs (Xcode 26 or later)");
            let padded = std::process::Command::new("sips").args(["-p", "512", "512"]).arg(&png).stdout(std::process::Stdio::null()).status().unwrap();
            assert!(rendered.success() && padded.success(), "rendering {} ({rendition}) failed", icon.display());
        }
    }
}

/// The .ts files of `dir`, without tests and type declarations.
fn collect_ts(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "test" {
                collect_ts(&path, files);
            }
        } else if name.ends_with(".ts") && !name.ends_with(".d.ts") {
            files.push(path);
        }
    }
}
