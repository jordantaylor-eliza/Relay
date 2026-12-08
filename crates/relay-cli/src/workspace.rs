use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use rustix::{
    fs::{Dir, Mode, OFlags, fchmod, mkdirat, openat},
    io::Errno,
    process::geteuid,
};

use crate::Failure;

pub(crate) fn init(root: &Path) -> Result<PathBuf, Failure> {
    let invalid_root = || {
        Failure::usage("workspace root must be a user-owned directory without symlinks at the root")
    };
    let name = root.file_name().ok_or_else(invalid_root)?;
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent_error = |_| Failure::operation("could not open the workspace parent directory");
    let parent = parent.canonicalize().map_err(parent_error)?;
    let directory = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let parent_fd = File::from(
        rustix::fs::open(&parent, directory, Mode::empty())
            .map_err(|_| Failure::operation("could not open the workspace parent directory"))?,
    );
    if parent_fd.metadata().map_err(parent_error)?.mode() & 0o022 != 0 || !acl_absent(&parent_fd) {
        return Err(Failure::usage(
            "workspace parent must not be writable by other users",
        ));
    }
    let private = Mode::from_raw_mode(0o700);
    match mkdirat(&parent_fd, name, private) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(_) => return Err(Failure::operation("could not create the workspace root")),
    }
    let root_fd =
        File::from(openat(&parent_fd, name, directory, Mode::empty()).map_err(|_| invalid_root())?);
    if root_fd.metadata().map_err(|_| invalid_root())?.uid() != geteuid().as_raw()
        || !acl_absent(&root_fd)
    {
        return Err(invalid_root());
    }
    let entries = Dir::read_from(&root_fd)
        .map_err(|_| Failure::operation("could not inspect the workspace root"))?;
    for entry in entries {
        let entry =
            entry.map_err(|_| Failure::operation("could not inspect the workspace root"))?;
        if !matches!(entry.file_name().to_bytes(), b"." | b"..") {
            return Err(Failure::usage("workspace root must be empty"));
        }
    }
    fchmod(&root_fd, private)
        .map_err(|_| Failure::operation("could not set workspace permissions"))?;
    Ok(parent.join(name))
}

pub(crate) fn read_owned_file(
    path: &Path,
    limit: usize,
    allowed_mode: impl FnOnce(u32) -> bool,
) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != geteuid().as_raw()
        || !allowed_mode(metadata.mode() & 0o7777)
        || !acl_absent(&file)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

#[cfg(target_os = "macos")]
fn acl_absent(file: &File) -> bool {
    use std::os::fd::AsRawFd;

    unsafe extern "C" {
        fn acl_get_fd(fd: libc::c_int) -> *mut libc::c_void;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }

    // SAFETY: file owns a live descriptor and any non-null ACL belongs to this call.
    unsafe {
        let acl = acl_get_fd(file.as_raw_fd());
        if !acl.is_null() {
            acl_free(acl);
            return false;
        }
        matches!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ENOENT | libc::EOPNOTSUPP)
        )
    }
}

#[cfg(not(target_os = "macos"))]
fn acl_absent(_: &File) -> bool {
    true
}
