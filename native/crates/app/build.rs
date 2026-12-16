//! The NLS index: every `localize`/`localize2` call of src/vs with literal key and message, as
//! `module\tkey\tmessage` lines (the message's escapes kept), for the display language (src/nls.rs).
//! The built-in extensions' `contributes.languages` and `contributes.grammars` and the files they name, for the
//! wasm build (`src/languages/web.rs`), which has no extension folder to read them from.
//! The binary's own Info.plist, for a run outside RSCode.app (`cargo run`), and the Dock icons; on Windows the
//! executable's icon and version resource.

use std::path::Path;

include!("../../vscode_src.rs");

fn main() {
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

/// The built-in languages' `contributes.languages` and `contributes.grammars`, and every file those name, for the
/// wasm build: a page has no extension folder to scan and no file system to read a grammar from, so
/// `src/languages/web.rs` gets both as data at compile time, the way `web/theme.rs` gets the color theme's files.
///
/// Two extensions, not the fifty-three that contribute a language (`LANGUAGES`): the grammars are the seam where
/// upstream's Oniguruma rules meet the dialect a browser can run (`crates/onig-wasm`), so a language whose rules that
/// dialect cannot run opens in the default foreground and would be a promise this build cannot keep. Rust and Markdown
/// are the ones `web/plan.md`'s N5 row checks by drawing them, and the two files are 110 KB of the 7.0 MB the whole
/// set weighs compiled in. A third is one name in `LANGUAGES` the day a check draws it.
///
/// What it writes into `OUT_DIR`:
///
/// - `languages.json`, one entry per extension: its id, the folder it would have been scanned from
///   (`/extensions/<name>`), and a `description` shaped like the manifest a scan hands `Languages::new`
///   (`extensionsScannerService.ts` keeps the whole package.json; only `contributes` is read).
/// - `languages_files.rs`, the file list: one `match` arm per grammar and language configuration, each an
///   `include_str!` of the file in the VS Code tree. The keys are the paths `textmate`'s `Registry::register` and
///   `Languages::register` compose at run time - the extension's location joined with the contribution's
///   `path`/`configuration` - so a lookup needs no normalization on the other side.
///
/// The folders a built-in scan skips are skipped here too (`crates/exthost/src/scan.rs` `REMOVED_BUILTINS` and
/// `TEST_BUILTINS`), and the folders are taken in name order, so the page registers the languages in the order a
/// window does. Only the wasm build reads either file, so only it is generated: the desktop keeps its scan and pays
/// nothing for this.
fn emit_languages(vscode: &Path) {
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() != Ok("wasm") {
        return;
    }
    // crates/exthost/src/scan.rs `REMOVED_BUILTINS` and `TEST_BUILTINS`: what a built-in scan leaves out.
    const SKIPPED: [&str; 9] = ["copilot", "github-authentication", "microsoft-authentication", "prompt-basics", "tunnel-forwarding", "vscode-api-tests", "vscode-colorize-tests", "vscode-colorize-perf-tests", "vscode-test-resolver"];
    // The extensions this build carries, by folder: `extensions/rust` contributes `rust` and `source.rust`,
    // `extensions/markdown-basics` contributes `markdown` and `text.html.markdown`. A language's folder is not its id
    // (`markdown-basics`), which is why the folders are what is named. Upstream ships no TOML language
    // (`extensions/*/package.json` `contributes.languages`), so a `.toml` file is Plain Text in VS Code 1.150 too.
    const LANGUAGES: [&str; 2] = ["markdown-basics", "rust"];
    let extensions = vscode.join("extensions");
    println!("cargo::rerun-if-changed={}", extensions.display());
    let Ok(entries) = std::fs::read_dir(&extensions) else {
        panic!("VSCODE_SRC {}: no extensions folder to compile the languages in from", extensions.display());
    };
    let mut folders: Vec<std::path::PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.join("package.json").is_file()).collect();
    folders.sort();
    // A sparse checkout that left one of these out is not a smaller build: the filter below skips it, `languages.json`
    // comes out `[]`, `languages/web.rs` registers plaintext and nothing else, and every file opens as Plain Text - which
    // reads like a broken tokenizer and is a missing folder. It was one for two releases: CI's sparse set was the
    // colour theme and the icons from before this function existed, so the module it published carried no languages at
    // all, and the only sign was an `unreachable expression` warning inside `languages_files.rs`. A build that cannot
    // register a language it names says so here instead (`web/env.md`).
    let missing: Vec<String> = LANGUAGES
        .iter()
        .filter(|name| !folders.iter().any(|folder| folder.file_name().and_then(|found| found.to_str()) == Some(*name)))
        .map(|name| format!("extensions/{name}"))
        .collect();
    if !missing.is_empty() {
        panic!(
            "VSCODE_SRC {}: no {} in the checkout, so this build would register no languages and a page would open every file as Plain Text. The sparse set is `git -C upstream sparse-checkout set src/vs extensions/theme-defaults extensions/theme-seti extensions/rust extensions/markdown-basics` (`web/env.md`)",
            extensions.display(),
            missing.join(", ")
        );
    }
    let mut contributions = Vec::new();
    let mut files = Vec::new();
    for folder in folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        if SKIPPED.contains(&name.as_str()) || !LANGUAGES.contains(&name.as_str()) {
            continue;
        }
        println!("cargo::rerun-if-changed={}", folder.join("package.json").display());
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("package.json")).unwrap()).unwrap();
        let contributes = &manifest["contributes"];
        let (languages, grammars) = (contributes["languages"].as_array(), contributes["grammars"].as_array());
        if languages.is_none() && grammars.is_none() {
            continue;
        }
        // `extensionsScannerService.ts` names an extension `publisher.name`, and `Languages::new` reports a rejected
        // contribution under that id.
        let publisher = manifest["publisher"].as_str().unwrap_or("undefined_publisher");
        // The folder a page would have scanned it from, under the app root a browser opens (`main.rs`).
        let location = format!("/extensions/{name}");
        let mut described = serde_json::Map::new();
        described.insert("languages".into(), contributes["languages"].clone());
        described.insert("grammars".into(), contributes["grammars"].clone());
        contributions.push(serde_json::json!({ "id": format!("{publisher}.{name}"), "location": location, "description": { "contributes": described } }));
        // `contributes.languages[].configuration` and `contributes.grammars[].path`: the files the two registries read.
        let mut relative: Vec<&str> = grammars.into_iter().flatten().filter_map(|grammar| grammar["path"].as_str()).collect();
        relative.extend(languages.into_iter().flatten().filter_map(|language| language["configuration"].as_str()));
        for path in relative {
            // The key is the join `textmate::Registry::register` and `Languages::register` do, `./` and all, so the
            // lookup is by the path those two hand over.
            let key = format!("{location}/{path}");
            let file = format!("{location}/{}", path.strip_prefix("./").unwrap_or(path));
            files.push((key, file));
        }
    }
    files.sort();
    // One arm per file, not per contribution: several languages of an extension share one configuration file, and an
    // injection grammar is often the file of the grammar it injects into.
    files.dedup();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("languages.json"), serde_json::to_string(&contributions).unwrap()).unwrap();
    let mut list = String::from(
        "// Generated by crates/app/build.rs from $VSCODE_SRC: the grammar and language configuration files the\n\
         // built-in extensions contribute, by the key the two registries compose at run time. Do not edit.\n\
         /// The text of a file a built-in extension contributes, `None` for one this build does not carry.\n\
         pub(super) fn text(path: &str) -> Option<&'static str> {\n\
         \x20   let text = match path {\n",
    );
    for (key, file) in &files {
        list.push_str(&format!("        {key:?} => include_str!(concat!(env!(\"VSCODE_SRC\"), {file:?})),\n"));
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
