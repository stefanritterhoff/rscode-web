# The feasibility page — frozen

This crate is the answer to one question: **does rscode's UI stack run on `wasm32-unknown-unknown`?** It does. `gpui_web` paints on a canvas through WebGL2, fonts and text render, the keyboard and mouse arrive, a real folder opens through the browser's file system, and the page is ~15 MB of wasm after `wasm-bindgen`, ~4.5 MB gzipped. That question is closed, and this directory is the record of how it was answered plus the page that is published from it.

**It is not the product, and it is not where the port happens.** The port happens in `native/crates/app` — rscode's own 343,858 lines — pulled into the wasm build module by module, with the browser-specific parts behind the host seam. See `README-web.md` ("The goal") and the first entry of `web/decisions.md`.

What this crate is: 13,514 lines of Rust that reimplement a slice of the workbench by hand, against what happens to work on web. Every one of those lines is a line `native/crates/app` already has in a better form — tested against upstream, kept in step with the port, and sharing the port's own crates rather than copies. So a feature added here is a feature added twice.

## The rule

This crate may **shrink**, and may not **grow**.

- Pulling a capability out of here and into `native/crates/app` is the intended direction of travel. When the pulled version works, delete the copy here in the same commit.
- Adding a capability here needs the owner's approval first, and the approval has to say why the module in `native/crates/app` cannot be pulled instead.
- `node web/tools/frozen.mjs --check` fails CI when the line count goes up. After a shrink, re-baseline with `--bless`.

## Why keep it at all

Because it is published: the URL you can visit is this page, built once and committed to `gh-pages`, and it is how the port's progress is seen rather than described. It also remains the reference for what the browser platform actually does — `gpui_web`'s real behaviour, as opposed to what its source suggests — which is what `decisions.md`'s `box-shadow` entry and `web/visual` are about.

## What lives where

| Path | What |
|---|---|
| `src/` | the page: workbench, editor, explorer, palette, menus, settings, find, search, diff, minimap, a11y mirror |
| `index.html` | the page shell: wasm-bindgen glue, the folder picker, drag and drop, IndexedDB for handles |
| `dist/` | build output, git-ignored, published to `gh-pages` by `.github/workflows/web.yml` |
| `../visual` | the separate pixel probe behind the `box-shadow` finding; also frozen |
| `../tools/build.sh` | builds this crate and prints the size |
| `../tools/probe-*.mjs` | Playwright probes; they drive the built page and fail on a console error |