# Environment the web work needs

Everything an agent lost time to while getting a green build, written down so the next one does not. Values are what worked; versions drift, so re-check rather than trust.

## Rust

`native/rust-toolchain.toml` pins **1.100.0**, and rustup selects that toolchain inside the checkout. The wasm target has to be installed for it explicitly: `rustup target add wasm32-unknown-unknown --toolchain 1.100.0`. Installing it for `stable` leaves every crate failing with "can't find crate for `core`", which reads like a broken tree.

`wasm-bindgen-cli` has to equal the `wasm-bindgen` crate the build resolves, not the version the gpui-fast manifest names; the manifest uses a caret range. Ask the build: `cargo tree -p app -i wasm-bindgen`, or read the pin out of `native/Cargo.lock`, which is what `.github/workflows/web.yml` does. 0.2.130 was current when this was written.

Single-threaded needs no nightly and no `build-std`. The upstream gpui example uses both because it builds threaded; the spike calls `WebPlatform::new_with_backend(false, ...)` and builds on the pinned stable.

## VS Code upstream

The build scripts of `app`, `diff`, `files` and `exthost` read a VS Code checkout through `VSCODE_SRC`, so several crates fail to check without one. The wasm build reads two more parts of it at *compile* time, because a page has no folder to read them from and no extension host to contribute them: `extensions/theme-defaults/themes/*.json`, which `app/src/theme/web.rs` compiles in, and `extensions/theme-seti/icons/vs-seti-icon-theme.json`, which `app/src/file_icons/web.rs` does. The sparse checkout is therefore `git sparse-checkout set src/vs extensions/theme-defaults extensions/theme-seti extensions/rust extensions/markdown-basics`, and CI caches it under that name - leave the Seti theme out and `cargo check -p app --target wasm32-unknown-unknown` fails in `include_str!` with "couldn't read .../vs-seti-icon-theme.json", which reads like a broken tree rather than a missing checkout. This is also why the tracker once claimed four crates failed in a build script when they did not: the checkout had no upstream tree.

The last two are the grammars, and they were missing from this file and from `web.yml` for two releases after N5 made `crates/app/build.rs` `emit_languages` need them. A folder the build script names but the checkout lacks is not a smaller build: the folder is skipped, `languages.json` is `[]`, `app/src/languages/web.rs` registers plaintext and nothing else, and the page opens every file as Plain Text while the source, the tests and the plan all say token colours are in. The module CI published between N5 and this note was such a build - the only sign was an `unreachable expression` warning at `languages_files.rs:8:5`, the shape of a generated file with no match arms. `emit_languages` now panics on a named folder it cannot find, so the next occurrence is a build error naming the folder and the line above.

- `git clone --branch 1.150.0 --depth 1 https://github.com/microsoft/vscode upstream`
- **Node 24** is required: with Node 22 the preinstall step fails. 24.24.0 worked.
- Three installs, not one: in `upstream/`, in `upstream/build/`, and in `upstream/remote/`. Skip any and `pnpm run compile` dies in gulp-merge-json.
- `kerberos` cannot build without krb5 headers, so the installs ran with `--ignore-scripts` on a host without them.

## Host

On a headless Linux box without fontconfig development files, `cargo check --workspace` fails inside `yeslogic-fontconfig-sys`, pulled by `app` through `gpui_platform` (which enables `font-kit`, `wayland` and `x11`). That is the host, not the change: check crates one at a time there, or install the dev packages. The Mac Studio does not have the problem.

`gh` was not installed on the coordinator's host, so pull requests went through the GitHub connector and agents pushed over SSH. `git remote add` is blocked in some sandboxes; a commit can be pushed by ref instead: `git push origin <sha>:refs/heads/<branch>`.

## Browser checks

`web/tools/probe.mjs` needs Playwright and a Chromium that can start on the machine. A container without GTK or NSS cannot start the Playwright browser; `@sparticuz/chromium` bundles its own libraries, and Playwright's Firefox distribution happens to ship `libnspr4.so` and `libnss3.so`, which is how the first runs were done. Neither trick is needed on a desktop.

## gpui notes

`uniform_list` renders nothing without a measured height; a `flex_1()` inside a flex column is not one. The editor draws explicit rows over a computed scroll window instead. `gpui_platform` always turns on `gpui_web`'s `multithreaded` feature, because its dependency on `gpui_web` uses workspace defaults, so a web build that wants threads off has to construct `WebPlatform` directly.
