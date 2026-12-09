//! Conditional storage for Relay's serialized JSON objects.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use data_encoding::{BASE32_NOPAD, HEXLOWER};
use sha2::{Digest, Sha512};
use tempfile::NamedTempFile;
use thiserror::Error;

/// The required precondition for a write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PutCondition<'a> {
    /// Create only when the key is absent (If-None-Match: *).
    IfNoneMatchStar,
    /// Replace only when the key exists with this exact etag.
    IfMatch(&'a str),
}

#[derive(Debug, Eq, PartialEq)]
pub struct StoredObject {
    pub body: Vec<u8>,
    pub etag: String,
}

#[derive(Debug, Eq, PartialEq)]
pub enum GetResult {
    Missing,
    NotModified,
    Found(StoredObject),
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("invalid storage key {0:?}")]
    InvalidKey(String),
    #[error("unsafe storage path {0:?}")]
    UnsafePath(PathBuf),
    #[error("write precondition failed for {0:?}")]
    PreconditionFailed(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub trait Storage: Send + Sync {
    /// Return `NotModified` when the present object's etag exactly matches `if_none_match`.
    fn get(&self, key: &str, if_none_match: Option<&str>) -> Result<GetResult, StorageError>;

    /// List the logical names of the immediate objects in a directory, in any order.
    /// A missing directory has no objects.
    fn list(&self, directory: &str) -> Result<Vec<String>, StorageError>;

    /// Store the serialized bytes when the condition holds and return their etag.
    ///
    /// The caller must supply a condition.
    ///
    /// ```compile_fail
    /// use relay_storage::Storage;
    ///
    /// fn write(storage: &dyn Storage) {
    ///     storage.put("threads/demo/meta.json", b"{}");
    /// }
    /// ```
    fn put(
        &self,
        key: &str,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError>;
}

impl Storage for &dyn Storage {
    fn get(&self, key: &str, if_none_match: Option<&str>) -> Result<GetResult, StorageError> {
        (**self).get(key, if_none_match)
    }

    fn list(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        (**self).list(directory)
    }

    fn put(
        &self,
        key: &str,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError> {
        (**self).put(key, body, condition)
    }
}

/// A storage root on a local filesystem. Configure the root as a Relay-owned directory
/// and coordinate access through this backend.
#[derive(Debug)]
pub struct LocalDirStorage {
    root: PathBuf,
}

impl LocalDirStorage {
    /// Open the root, creating it if needed.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, StorageError> {
        fs::create_dir_all(root.as_ref())?;
        Ok(Self {
            root: fs::canonicalize(root.as_ref())?,
        })
    }

    /// Hold the root's exclusive lock across multiple operations. Use the
    /// returned view for every operation until it is dropped.
    pub fn lock_exclusive(&self) -> Result<LockedLocalDir<'_>, StorageError> {
        let lock = self.lock_file()?;
        lock.lock()?;
        Ok(LockedLocalDir {
            storage: self,
            _lock: lock,
            writable: true,
        })
    }

    /// Hold the root's shared lock across multiple reads. The view rejects writes.
    pub fn lock_shared(&self) -> Result<LockedLocalDir<'_>, StorageError> {
        let lock = self.lock_file()?;
        lock.lock_shared()?;
        Ok(LockedLocalDir {
            storage: self,
            _lock: lock,
            writable: false,
        })
    }

    /// List immediate subdirectories under a shared root lock.
    pub fn list_directories(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        let relative = encode_key(directory)?;
        let lock = self.lock_file()?;
        lock.lock_shared()?;
        self.list_entries(&relative, Metadata::is_dir)
    }

    fn lock_file(&self) -> Result<File, StorageError> {
        let path = self.root.join(".relay-lock");
        regular_file_exists(&path)?;
        Ok(OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?)
    }

    fn directory_path(
        &self,
        relative: &Path,
        create_parents: bool,
    ) -> Result<Option<PathBuf>, StorageError> {
        let mut path = self.root.clone();
        for directory in relative {
            path.push(directory);
            match checked_metadata(&path)? {
                Some(metadata) if metadata.is_dir() => {}
                Some(_) => return Err(StorageError::UnsafePath(path)),
                None if create_parents => fs::create_dir(&path)?,
                None => return Ok(None),
            }
        }
        Ok(Some(path))
    }

    fn object_path(
        &self,
        relative: &Path,
        create_parents: bool,
    ) -> Result<Option<PathBuf>, StorageError> {
        let parent = relative.parent().expect("validated relative key");
        let name = relative.file_name().expect("validated relative key");
        Ok(self
            .directory_path(parent, create_parents)?
            .map(|path| path.join(name)))
    }

    fn read_object(
        &self,
        relative: &Path,
        if_none_match: Option<&str>,
    ) -> Result<GetResult, StorageError> {
        let Some(path) = self.object_path(relative, false)? else {
            return Ok(GetResult::Missing);
        };
        if !regular_file_exists(&path)? {
            return Ok(GetResult::Missing);
        }
        let body = fs::read(path)?;
        let etag = etag_of(&body);
        if if_none_match == Some(etag.as_str()) {
            Ok(GetResult::NotModified)
        } else {
            Ok(GetResult::Found(StoredObject { body, etag }))
        }
    }

    fn list_entries(
        &self,
        relative: &Path,
        include: impl Fn(&Metadata) -> bool,
    ) -> Result<Vec<String>, StorageError> {
        let Some(path) = self.directory_path(relative, false)? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| StorageError::UnsafePath(path.clone()))?;
            if name.starts_with(".relay-tmp-") {
                continue;
            }
            match checked_metadata(&path)? {
                Some(metadata) if include(&metadata) => {
                    let name = decode_name(name).ok_or(StorageError::UnsafePath(path))?;
                    names.push(name);
                }
                Some(metadata) if metadata.is_dir() || metadata.is_file() => {}
                _ => return Err(StorageError::UnsafePath(path)),
            }
        }
        Ok(names)
    }

    fn write_object(
        &self,
        key: &str,
        relative: &Path,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError> {
        let create = condition == PutCondition::IfNoneMatchStar;
        let conflict = || StorageError::PreconditionFailed(key.to_owned());
        let path = self.object_path(relative, create)?.ok_or_else(conflict)?;
        let exists = regular_file_exists(&path)?;
        let matches = match condition {
            PutCondition::IfNoneMatchStar => !exists,
            PutCondition::IfMatch(expected) => exists && etag_of(&fs::read(&path)?) == expected,
        };
        if !matches {
            return Err(conflict());
        }

        let mut temp =
            NamedTempFile::with_prefix_in(".relay-tmp-", path.parent().expect("path under root"))?;
        temp.write_all(body)?;
        temp.as_file().sync_all()?;
        if create {
            temp.persist_noclobber(&path).map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    conflict()
                } else {
                    error.error.into()
                }
            })?;
        } else {
            temp.persist(&path).map_err(|error| error.error)?;
        }
        Ok(etag_of(body))
    }
}

impl Storage for LocalDirStorage {
    fn get(&self, key: &str, if_none_match: Option<&str>) -> Result<GetResult, StorageError> {
        let relative = encode_key(key)?;
        let lock = self.lock_file()?;
        // Close the object before a writer attempts to replace it on Windows.
        lock.lock_shared()?;
        self.read_object(&relative, if_none_match)
    }

    fn list(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        let relative = encode_key(directory)?;
        let lock = self.lock_file()?;
        lock.lock_shared()?;
        self.list_entries(&relative, Metadata::is_file)
    }

    fn put(
        &self,
        key: &str,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError> {
        let relative = encode_key(key)?;
        let _locked = self.lock_exclusive()?;
        self.write_object(key, &relative, body, condition)
    }
}

/// A local storage view that reuses a held root lock.
pub struct LockedLocalDir<'a> {
    storage: &'a LocalDirStorage,
    _lock: File,
    writable: bool,
}

impl LockedLocalDir<'_> {
    /// Check whether a regular object exists without reading its body.
    pub fn exists(&self, key: &str) -> Result<bool, StorageError> {
        let Some(path) = self.storage.object_path(&encode_key(key)?, false)? else {
            return Ok(false);
        };
        regular_file_exists(&path)
    }

    /// List the logical names of immediate subdirectories.
    pub fn list_directories(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        self.storage
            .list_entries(&encode_key(directory)?, Metadata::is_dir)
    }
}

impl Storage for LockedLocalDir<'_> {
    fn get(&self, key: &str, if_none_match: Option<&str>) -> Result<GetResult, StorageError> {
        self.storage.read_object(&encode_key(key)?, if_none_match)
    }

    fn list(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        self.storage
            .list_entries(&encode_key(directory)?, Metadata::is_file)
    }

    fn put(
        &self,
        key: &str,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError> {
        if !self.writable {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "shared root lock").into());
        }
        self.storage
            .write_object(key, &encode_key(key)?, body, condition)
    }
}

fn etag_of(body: &[u8]) -> String {
    format!("\"{}\"", HEXLOWER.encode(&Sha512::digest(body)))
}

fn decode_name(name: &str) -> Option<String> {
    let logical = match name.strip_prefix('+') {
        Some(encoded) => {
            let (encoded, suffix) = match encoded.strip_suffix(".json") {
                Some(stem) => (stem, ".json"),
                None => (encoded, ""),
            };
            let bytes = BASE32_NOPAD
                .decode(encoded.to_ascii_uppercase().as_bytes())
                .ok()?;
            String::from_utf8(bytes).ok()? + suffix
        }
        None => name.to_owned(),
    };
    if encode_key(&logical).ok()?.as_os_str() != name {
        return None;
    }
    Some(logical)
}

fn encode_key(key: &str) -> Result<PathBuf, StorageError> {
    let mut path = PathBuf::new();
    for segment in key.split('/') {
        if segment.is_empty()
            || segment.len() > 128
            || segment.starts_with('.')
            || segment.ends_with('.')
            || !segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(StorageError::InvalidKey(key.to_owned()));
        }

        let stem = segment.split('.').next().expect("nonempty segment");
        let device_name = matches!(stem, "aux" | "con" | "nul" | "prn")
            || matches!(
                stem.as_bytes(),
                [b'c', b'o', b'm', b'0'..=b'9'] | [b'l', b'p', b't', b'0'..=b'9']
            );
        if device_name || segment.bytes().any(|byte| byte.is_ascii_uppercase()) {
            let (name, suffix) = match segment.strip_suffix(".json") {
                Some(name) => (name, ".json"),
                None => (segment, ""),
            };
            let encoded = BASE32_NOPAD.encode(name.as_bytes()).to_ascii_lowercase();
            path.push(format!("+{encoded}{suffix}"));
        } else {
            path.push(segment);
        }
    }
    Ok(path)
}

fn checked_metadata(path: &Path) -> Result<Option<Metadata>, StorageError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(StorageError::UnsafePath(path.to_owned()));
                }
            }
            if metadata.is_symlink() {
                return Err(StorageError::UnsafePath(path.to_owned()));
            }
            Ok(Some(metadata))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn regular_file_exists(path: &Path) -> Result<bool, StorageError> {
    match checked_metadata(path)? {
        Some(metadata) if metadata.is_file() => Ok(true),
        Some(_) => Err(StorageError::UnsafePath(path.to_owned())),
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_preserves_the_standard_key_layout() {
        let key = "threads/example/log/00000000000000000000.json";
        let expected: PathBuf = key.split('/').collect();
        assert_eq!(encode_key(key).unwrap(), expected);
    }
}
