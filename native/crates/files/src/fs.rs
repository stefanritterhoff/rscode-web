//! `std::fs` as a browser can answer it: the path calls `crates/app` makes, on the host exactly as the
//! standard library makes them, on a page from the cache the page published (`files::browser`).
//!
//! `Disk` is not the only reader of a path in the workbench. The explorer walks a folder with
//! `std::fs::read_dir` (`explorer::read_children`) and asks `std::fs::metadata` for a folder's mtime and a
//! file's size; the text file service reads a model with `std::fs::read` and writes it with `std::fs::write`
//! (`workbench::text_files`); `disk::fs_path`'s callers ask `std::fs::metadata` too. On
//! `wasm32-unknown-unknown` every one of those answers `Unsupported`, because that target ships no file
//! system at all - which is why the calls move down one level to this module and each call site changes by
//! its crate path and nothing else: `std::fs::read` becomes `files::fs::read`, on both targets.
//!
//! The native arm is a re-export of `std::fs`, so the host's behaviour is the standard library's, byte for
//! byte and untested-against: copy first, write second (`web/port-plan.md`, "The invariant"). Only the
//! wasm arm is new code, and it is four calls the page can answer (`browser`).

#[cfg(not(target_family = "wasm"))]
pub use std::fs::{DirEntry, Metadata, ReadDir, create_dir_all, exists, metadata, read, read_dir, remove_dir_all, remove_file, write};

#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
pub use web::{DirEntry, Metadata, ReadDir, create_dir_all, exists, metadata, read, read_dir, remove_dir_all, remove_file, write};
