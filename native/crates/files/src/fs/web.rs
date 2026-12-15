//! The wasm arm of `files::fs`: the same calls `std::fs` answers on the host, answered from the tree the
//! page published (`files::browser`).
//!
//! The types are the standard library's in shape, not in name, because the app's call sites compile for both
//! targets and must not care which one they are on: `DirEntry::path`, `DirEntry::file_name`, `Metadata::len`,
//! `Metadata::modified` and a `ReadDir` that iterates `io::Result<DirEntry>` all answer what the host's do.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Operation, Resource, provider_code};

/// A path in the workbench's terms, as every provider resource is.
fn resource(path: &Path) -> Resource {
    Resource::file(path.to_string_lossy())
}

/// The file service's error as `std::fs` would have reported it, so a caller's `ErrorKind::NotFound` branch
/// keeps its meaning. The message keeps the page's own wording: `Unable to read file '…' (…)`.
fn io_error(error: crate::FileError) -> Error {
    let kind = match error.operation {
        Some(Operation::FileNotFound) => ErrorKind::NotFound,
        Some(Operation::FileIsDirectory) => ErrorKind::IsADirectory,
        Some(Operation::FileNotDirectory) => ErrorKind::NotADirectory,
        Some(Operation::PermissionDenied | Operation::FileWriteLocked) => ErrorKind::PermissionDenied,
        Some(Operation::MoveConflict) => ErrorKind::AlreadyExists,
        Some(Operation::FileTooLarge) => ErrorKind::InvalidData,
        _ => match provider_code(&error) {
            crate::FILE_NOT_FOUND => ErrorKind::NotFound,
            crate::FILE_IS_A_DIRECTORY => ErrorKind::IsADirectory,
            crate::FILE_NOT_A_DIRECTORY => ErrorKind::NotADirectory,
            crate::FILE_EXISTS => ErrorKind::AlreadyExists,
            crate::NO_PERMISSIONS => ErrorKind::PermissionDenied,
            crate::FILE_TOO_LARGE => ErrorKind::InvalidData,
            crate::UNAVAILABLE => ErrorKind::Unsupported,
            _ => ErrorKind::Other,
        },
    };
    Error::new(kind, error.message)
}

/// `std::fs::Metadata` as far as the app asks it: the type and the size. `modified` answers `Unsupported`
/// because there is no clock this side - see `browser::stat` - and a made-up time would be read as a real
/// one by the save conflict check and by the explorer's mtime cache.
pub struct Metadata {
    file_type: u32,
    size: u64,
}

impl Metadata {
    pub fn is_dir(&self) -> bool {
        self.file_type & crate::DIRECTORY != 0
    }

    pub fn is_file(&self) -> bool {
        self.file_type & crate::FILE != 0
    }

    pub fn len(&self) -> u64 {
        self.size
    }

    pub fn modified(&self) -> Result<SystemTime> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "a browser's `File.lastModified` is the page's clock, and `std::time::SystemTime::now()` traps on wasm32-unknown-unknown, so this folder's mtime is unknown here",
        ))
    }
}

/// One child of a folder, as `std::fs::DirEntry`.
pub struct DirEntry {
    path: PathBuf,
    name: OsString,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    pub fn file_name(&self) -> OsString {
        self.name.clone()
    }
}

/// `std::fs::ReadDir`: every entry the page listed, none of them failing, because the tree is already parsed.
pub struct ReadDir(std::vec::IntoIter<DirEntry>);

impl Iterator for ReadDir {
    type Item = Result<DirEntry>;

    fn next(&mut self) -> Option<Result<DirEntry>> {
        self.0.next().map(Ok)
    }
}

/// `fs::read`.
pub fn read(path: &Path) -> Result<Vec<u8>> {
    crate::browser::read_file(&resource(path)).map_err(io_error)
}

/// `fs::write`: it creates the file and its folders, as `std::fs::write` does not but
/// `FileService.writeFile` does - and this provider is only ever written through `FileService.writeFile`.
pub fn write(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    crate::write_file(&mut crate::disk::Disk, &resource(path), content.as_ref()).map_err(io_error)
}

/// `fs::metadata`.
pub fn metadata(path: &Path) -> Result<Metadata> {
    let stat = crate::browser::metadata(&resource(path)).map_err(io_error)?;
    Ok(Metadata { file_type: stat.file_type, size: stat.size })
}

/// `fs::read_dir`: the page's listing of one folder, resolved to paths.
pub fn read_dir(path: &Path) -> Result<ReadDir> {
    let children = crate::browser::read_dir(&resource(path)).map_err(io_error)?;
    let folder = path.to_path_buf();
    let entries: Vec<DirEntry> = children.into_iter().map(|(name, _)| DirEntry { path: folder.join(&name), name: OsString::from(name) }).collect();
    Ok(ReadDir(entries.into_iter()))
}

/// `fs::exists`.
pub fn exists(path: &Path) -> bool {
    crate::browser::stat(&resource(path)).is_ok()
}

/// `fs::create_dir_all`, through `FileService.createFolder`'s `mkdirp` so the walk up to the first folder
/// that exists is the service's and not a second one.
pub fn create_dir_all(path: &Path) -> Result<()> {
    crate::create_folder(&mut crate::disk::Disk, &resource(path)).map_err(io_error)
}

/// `fs::remove_file`.
pub fn remove_file(path: &Path) -> Result<()> {
    crate::delete(&mut crate::disk::Disk, &resource(path), false, false).map_err(io_error)
}

/// `fs::remove_dir_all`.
pub fn remove_dir_all(path: &Path) -> Result<()> {
    crate::delete(&mut crate::disk::Disk, &resource(path), true, false).map_err(io_error)
}
