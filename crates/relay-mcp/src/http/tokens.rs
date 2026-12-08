use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};

use axum::http::{HeaderMap, header};
use data_encoding::HEXLOWER;
use relay_schema::Identifier;
use sha2::{Digest, Sha512};
use subtle::{ConditionallySelectable, ConstantTimeEq};

const MAX_FILE_BYTES: u64 = 64 * 1024;
const TOKEN_HEX_BYTES: usize = 64;
const DIGEST_BYTES: usize = 64;

pub(super) struct Tokens<T>(Vec<([u8; DIGEST_BYTES], T)>);

impl Tokens<Identifier> {
    pub(super) fn load(path: &Path) -> Result<Self, &'static str> {
        // Check the open file itself. Opening a FIFO must not block startup.
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| "could not open --token-file as a private regular file")?;
        let metadata = file
            .metadata()
            .map_err(|_| "could not inspect --token-file")?;
        if !metadata.is_file() || !matches!(metadata.permissions().mode() & 0o777, 0o600 | 0o400) {
            return Err(
                "--token-file must be a private regular file with permissions 0600 or 0400",
            );
        }
        #[cfg(target_os = "macos")]
        if !macos_acl_absent(&file) {
            return Err("--token-file must have no extended access control list");
        }
        let mut input = String::new();
        file.take(MAX_FILE_BYTES + 1)
            .read_to_string(&mut input)
            .map_err(|_| "could not read --token-file as UTF-8")?;
        if input.len() as u64 > MAX_FILE_BYTES {
            return Err("--token-file exceeds 64 KiB");
        }
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for line in input.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let mut fields = line.split_ascii_whitespace();
            let mut digest = [0; DIGEST_BYTES];
            let (Some(hex), Some(agent), None) = (fields.next(), fields.next(), fields.next())
            else {
                return Err("each --token-file entry must be a SHA-512 hex digest and an agent ID");
            };
            if hex.len() != DIGEST_BYTES * 2
                || HEXLOWER.decode_mut(hex.as_bytes(), &mut digest).is_err()
            {
                return Err("invalid SHA-512 hex digest in --token-file");
            }
            if !seen.insert(digest) {
                return Err("duplicate SHA-512 token digest in --token-file");
            }
            let agent = agent
                .parse()
                .map_err(|_| "invalid agent ID in --token-file")?;
            entries.push((digest, agent));
        }
        if entries.is_empty() {
            return Err("--token-file must contain at least one token mapping");
        }
        Ok(Self(entries))
    }
}

#[cfg(target_os = "macos")]
fn macos_acl_absent(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;

    unsafe extern "C" {
        fn acl_get_fd(fd: libc::c_int) -> *mut libc::c_void;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }

    // macOS extended ACLs can grant access outside the file's POSIX mode bits.
    // SAFETY: file owns a live descriptor and any non-null ACL belongs to this call.
    unsafe {
        let acl = acl_get_fd(file.as_raw_fd());
        if !acl.is_null() {
            acl_free(acl);
            return false;
        }
        matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ENOENT | libc::EOPNOTSUPP)
        )
    }
}

impl<T> Tokens<T> {
    pub(super) fn map<U>(self, f: impl Fn(T) -> U) -> Tokens<U> {
        Tokens(
            self.0
                .into_iter()
                .map(|(digest, value)| (digest, f(value)))
                .collect(),
        )
    }

    pub(super) fn authenticate(&self, headers: &HeaderMap) -> Option<&T> {
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        let (Some(header), None) = (values.next(), values.next()) else {
            return None;
        };
        let (scheme, token) = header.to_str().ok()?.split_once(' ')?;
        let token = token.trim_start_matches(' ');
        if !scheme.eq_ignore_ascii_case("Bearer") || !valid_token(token) {
            return None;
        }

        let digest: [u8; DIGEST_BYTES] = Sha512::digest(token.as_bytes()).into();
        let mut matched = 0_u64;
        // Scan all digests so the comparison does not reveal a matching entry's position.
        for (index, (expected, _)) in self.0.iter().enumerate() {
            matched.conditional_assign(&(index as u64 + 1), digest.ct_eq(expected));
        }
        matched
            .checked_sub(1)
            .map(|index| &self.0[index as usize].1)
    }
}

fn valid_token(token: &str) -> bool {
    if token.len() != TOKEN_HEX_BYTES {
        return false;
    }
    let mut digits = 0_u16;
    for digit in token.bytes() {
        let bit = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            _ => return false,
        };
        digits |= 1 << bit;
    }
    // This catches trivial repeated strings. Randomness must come from the generator.
    digits.count_ones() >= 8
}
