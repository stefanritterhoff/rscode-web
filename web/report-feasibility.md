# P0: GPUI web smoke

P0 of the web plan asks whether the workbench's UI stack runs on `wasm32-unknown-unknown` at all, and it is the gate the rest of the plan waits behind. This is the measurement, run against gpui-fast at the rev `native/Cargo.toml` pins (`f0a91cf952678e4d205da1ec189b6d134e975bcd`), and the spike that produced it lives in `web/feasibility`.
The spike is not a workbench. It draws one view, holds a small text buffer, moves a cursor and re-renders on keyboard input, which is the smallest thing that exercises the path a thin editor needs: text system, layout, canvas, input, redraw.

The answer is yes, with two build details that the plan does not currently state.

## What was measured

Built with Rust 1.100.0, the toolchain `native/rust-toolchain.toml` pins, and `wasm32-unknown-unknown`; `gpui_web` is taken with `default-features = false`, so the build is single-threaded.

| Measurement | Value |
|---|---|
| cargo output, raw | 17,124,080 bytes |
| cargo output, gzip | 4,771,581 bytes |
| after `wasm-bindgen`, raw | 14,990,372 bytes |
| after `wasm-bindgen`, gzip | 4,430,003 bytes |
| canvas in the DOM | 233 to 643 ms after load |
| canvas size | 1000x760 |
| backend | WebGPU unavailable, WebGL2 selected |
| `crossOriginIsolated` | false |
| console errors | none |
| keys to pixels | 10 keys typed in 45 ms, text and status bar updated |

`wasm-opt` was not measured: the run against the 15 MB module did not finish inside the limit of the session, so every number above is before it.

## Three findings

`gpui_platform` always turns on `gpui_web`'s `multithreaded` feature. Its `Cargo.toml` declares `gpui_web.workspace = true`, so the default features of `gpui_web` are on whenever `gpui_platform` is in the graph, and `multithreaded` pulls `wasm_thread` and `scheduler/wasm-threads`, which need a nightly toolchain and a cross-origin isolated page. `app` depends on `gpui_platform`, so D2 of the plan cannot be reached through it: the web build has to either patch `gpui_platform` to `default-features = false` or build its platform directly, as `web/feasibility/src/main.rs` does with `WebPlatform::new_with_backend(false, WebBackendPreference::Auto)`.

A font has to be embedded. With no `add_fonts` call, `gpui`'s text system panics resolving `.SystemUIFont`, and the tab shows nothing but a stack trace. The spike adds IBM Plex Sans and Lilex from `native/vendor/gpui-fast/assets/fonts`, and the workbench will need the same for its bundled UI font.

Single-threaded needs no cross-origin isolation. The page ran and painted with `crossOriginIsolated: false`, so the COOP/COEP headers that `_headers` would set are not required for the first version, which means a static host that cannot set headers can still serve it.

## Reproducing

`web/tools/build.sh` builds the module for `wasm32-unknown-unknown`, runs `wasm-bindgen` and copies `index.html` into `web/feasibility/dist`, printing the raw and gzip size. `web/tools/serve.mjs` serves that directory on loopback with the two isolation headers, and `web/tools/probe.mjs` drives it with Playwright: it waits for the canvas, types into the view, writes a screenshot and exits non-zero when the console logged an error. Both tools take Playwright from npm and expect no repository state beyond the build output.

## Not done here

`gpui_web` is not yet vendored: `native/vendor/gpui-fast` holds `gpui`, `gpui_apple`, `gpui_linux` and `gpui_windows`, and `native/Cargo.toml` patches those four paths. Adding `gpui_web` there and to the patch list is a change to the hot files the plan reserves for the coordinator, so this spike takes the crate from git at the same rev instead.

Firefox is untested: the headless build available in this environment could not start for want of system libraries, so the run above is Chromium with SwiftShader.
