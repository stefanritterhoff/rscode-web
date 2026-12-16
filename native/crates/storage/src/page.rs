//! The file a page's stores keep their state in, as the two calls that read and write it.
//!
//! `std::fs` answers `Unsupported` on `wasm32-unknown-unknown`, so a page's `state.vscdb` and `storage.json`
//! are unreachable through it. What a page has instead is `files::fs`, this port's own `std::fs`: on a host a
//! re-export of the standard library and in a browser the cache of the folder the page opened
//! (`crates/files/src/fs.rs`, `files::browser`). A page's boot installs that pair here
//! (`use_file_system`) before any store is opened, which is the shape `config::service::FileReader` and
//! `FileWriter` already give the settings layers (`web/decisions.md`): `storage` stays independent of
//! `files`, and the two crates still meet at one file system rather than at a second one.
//!
//! Nothing is installed on a host, and nothing needs to be: `read` and `write` are `std::fs` until a page
//! installs the folder it holds, so both targets take one path through this module and the host's behaviour
//! is the standard library's, byte for byte.
//!
//! The file a page writes is the whole cache, as one JSON object of key to value, because a browser has no
//! SQLite to put the table in (`Storage::open`); `storage.json` was that shape already.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// How a store reads a file: `std::fs::read` on a host, `files::fs::read` in a page.
pub type FileReader = fn(&Path) -> io::Result<Vec<u8>>;

/// How a store writes a file: `std::fs::write` on a host, `files::fs::write` in a page - which makes the
/// folders on the way, as `FileService.writeFile` does and as the standard library does not.
pub type FileWriter = fn(&Path, &[u8]) -> io::Result<()>;

thread_local! {
    /// The page's pair, installed once at boot; `None` until then, and for the whole life of a host.
    static INSTALLED: Cell<Option<(FileReader, FileWriter)>> = const { Cell::new(None) };
}

/// Points every store opened after this at the page's own file system: `read` and `write` of
/// `files::fs`, the folder the page published (`crates/app/src/workbench.rs`, the page's stores).
pub fn use_file_system(read: FileReader, write: FileWriter) {
    INSTALLED.with(|installed| installed.set(Some((read, write))));
}

/// Whether a page installed its own file system: `false` on a host, and in a page before its boot, where
/// `read` and `write` are `std::fs`.
pub fn is_installed() -> bool {
    INSTALLED.with(Cell::get).is_some()
}

/// `fs::read`: the page's file system when one is installed, `std::fs` otherwise.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    match INSTALLED.with(Cell::get) {
        Some((read, _)) => read(path),
        None => std::fs::read(path),
    }
}

/// `fs::write`: the page's file system when one is installed, `std::fs` otherwise.
pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    match INSTALLED.with(Cell::get) {
        Some((_, write)) => write(path, contents),
        None => std::fs::write(path, contents),
    }
}

/// The cache as the one file a page keeps it in: a JSON object of key to value, in key order.
///
/// `storage.json` is this shape on a host already (`state::FileStorage`); `state.vscdb` is SQLite there, and
/// what a page puts in its place is the cache itself, which is what the `Storage` in front of the database
/// is (`storage::Storage`, `web/decisions.md`).
pub fn items_to_json(items: &BTreeMap<String, String>) -> String {
    serde_json::to_string(items).expect("a map of strings serializes")
}

/// The items of `items_to_json`, and none for bytes that are not that object: a store with a file it cannot
/// read starts empty rather than failing, as a database it cannot open does (`Storage::open`).
pub fn items_from_json(bytes: &[u8]) -> BTreeMap<String, String> {
    match serde_json::from_slice(bytes) {
        Ok(items) => items,
        Err(error) => {
            eprintln!("[storage] the page's file is not a JSON object of items: {error}");
            BTreeMap::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> BTreeMap<String, String> {
        [("foo", "bar"), ("history.entries", r#"[{"resource":"file:///a"}]"#), ("some/foo/path", "some/bar/path")].into_iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect()
    }

    /// The format one reload reads back: every key, its value and the key order.
    #[test]
    fn the_items_of_a_page_file_are_the_items_that_were_written() {
        let items = sample();
        let read = items_from_json(items_to_json(&items).as_bytes());
        assert_eq!(read, items);
        assert_eq!(read.keys().collect::<Vec<_>>(), items.keys().collect::<Vec<_>>());
    }

    /// A file that is not the object - a truncated write, or one written by something else - is no items, not
    /// a failure: the store starts empty, as it does over a database it cannot open.
    #[test]
    fn bytes_that_are_not_an_object_of_items_are_no_items() {
        assert_eq!(items_from_json(b"not json"), BTreeMap::new());
        assert_eq!(items_from_json(b"[1,2]"), BTreeMap::new());
        assert_eq!(items_from_json(b"{\"key\": 1}"), BTreeMap::new());
        assert_eq!(items_from_json(b""), BTreeMap::new());
    }

    /// What a host's store does, with nothing installed in this test: the write and the read are the
    /// standard library's, so the file another process reads is the one on disk.
    #[test]
    fn the_write_reaches_the_file_on_disk() {
        let path = std::env::temp_dir().join(format!("rscode-storage-page-{}-{}", std::process::id(), line!()));
        write(&path, b"{}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
        assert_eq!(read(&path).unwrap(), b"{}");
        std::fs::remove_file(&path).unwrap();
        assert!(read(&path).is_err());
    }

    /// What a page's boot does, over a file system that answers in the shape `/opfs` does: the read and the
    /// write are the installed pair's, and both reach the file.
    #[test]
    fn an_installed_file_system_answers_the_read_and_the_write() {
        fn page_write(path: &Path, contents: &[u8]) -> io::Result<()> {
            std::fs::write(path, contents)
        }
        fn page_read(path: &Path) -> io::Result<Vec<u8>> {
            let mut bytes = std::fs::read(path)?;
            bytes.push(b'!');
            Ok(bytes)
        }
        use_file_system(page_read, page_write);
        let path = std::env::temp_dir().join(format!("rscode-storage-page-{}-{}", std::process::id(), line!()));
        write(&path, b"{}").unwrap();
        // The trailing `!` is `page_read`'s, so this is the installed reader and not `std::fs::read`.
        assert_eq!(read(&path).unwrap(), b"{}!");
        std::fs::remove_file(&path).unwrap();
    }
}
