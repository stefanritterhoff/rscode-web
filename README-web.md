# rscode-web

The web target of [rscode](https://github.com/rokartur/rscode), which is a Rust and GPUI port of VS Code 1.150.

This repository is a fork of rscode that holds the web work: the browser build of the workbench, the spikes behind it and the page that serves the result. The port itself lives upstream, so a change here that belongs to every platform belongs in a pull request against `rokartur/rscode`.

## What works today

`web/spike/p0` is the first spike, and it answers the question the rest of the plan waits behind: the UI stack runs on `wasm32-unknown-unknown`. It is not the workbench, but it now has the shape of one: a title bar, an activity bar, an explorer that switches files, a tab per open buffer, a gutter with line numbers, a caret, a scrolling window that follows the caret, and a status bar with the file, position, length and language.
The editing is real but narrow: typing, backspace and delete, arrows, up and down keep the column, Home and End, Enter, Tab, undo with Ctrl or Cmd Z, a dirty marker with Ctrl or Cmd S, and a click in the text that puts the caret where you clicked. Everything else a VS Code user types by reflex, selection and clipboard among them, is not there yet.

The page served from `gh-pages` is that spike, built once and committed, so a visitor needs no toolchain.

## Build it

`web/tools/build.sh` builds the crate for `wasm32-unknown-unknown`, runs `wasm-bindgen` and copies `index.html` into `web/spike/p0/dist`, printing the raw and gzip size of the module. It wants Rust 1.100.0, the target installed for that toolchain, and a `wasm-bindgen` whose version matches the `wasm-bindgen` crate the build resolves.

`web/tools/serve.mjs` serves that directory on loopback with the two cross-origin isolation headers, and `web/tools/probe.mjs` drives it with Playwright: it waits for the canvas, types into the view, writes a screenshot and exits non-zero when the console logged an error. Both take Playwright from npm.

## The numbers

Measured on the pinned toolchain with `gpui_web` built without its default `multithreaded` feature, so the page needs no shared memory and no cross-origin isolation.

| Measurement | Value |
|---|---|
| cargo output, raw | 17,207,000 bytes |
| cargo output, gzip | 4,788,518 bytes |
| after `wasm-bindgen`, raw | 15,050,760 bytes |
| after `wasm-bindgen`, gzip | 4,441,763 bytes |
| canvas in the DOM | 233 to 643 ms after load |
| canvas size | 1000x760 |
| backend | WebGL2, because WebGPU has no adapter in the test container |
| console errors | none |

`wasm-opt` has not been run on the module yet, so every size above is before it. `web/report-p0.md` has the details, including the three findings the planning document did not state.
