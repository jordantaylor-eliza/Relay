# Relay storage

`Storage` reads and writes serialized JSON bytes. `PutCondition::IfNoneMatchStar`
creates an absent object. `PutCondition::IfMatch` replaces an object with the
specified current etag. A failed condition leaves the object intact.

## Etags and keys

- The etag is SHA-512 over the exact stored bytes, expressed as quoted lowercase
  hex. Whitespace, field order, and trailing newlines are significant.
  A read with an exact matching etag returns `NotModified`.
- `Storage::list` returns the logical names of immediate objects in one
  directory. Missing directories return an empty list. Local listing uses the
  shared lock and excludes subdirectories and leftover temporary files.
- Keys use `/` to separate nonempty components of up to 128 ASCII letters,
  digits, underscores, hyphens, and interior dots. This excludes absolute
  paths, traversal, backslashes, and drive or stream separators. Ordinary
  lowercase components appear verbatim on disk. Components containing
  uppercase letters or a Windows device name are encoded with a `+` prefix and
  unpadded lowercase base32. A `.json` suffix stays literal. This preserves
  case-sensitive identifiers on case-insensitive filesystems.
- The sequence filename convention is 20 decimal digits, zero-padded, followed
  by `.json`. This makes lexical order agree with numeric order for every
  `u64` sequence. The storage API accepts serialized keys and leaves sequence
  assignment and formatting to the caller.

## Local filesystem behavior

Each operation opens the same persistent `.relay-lock` file in the root.
Readers take a shared OS file lock and writers take an exclusive one. The OS
releases the lock when the handle closes. Writers hold it across the condition
check and publication. A write syncs a temporary file beside the destination,
then publishes it with no-clobber creation or atomic replacement. The shared
lock lets Windows readers close the old file before a writer replaces it.

Use a Relay-owned directory on a local filesystem and coordinate access through
the backend. Existing symlinks and Windows reparse points below the root are
rejected. The backend assumes other programs leave the directory structure
and lock file in place during operations. An interrupted process can leave a
hidden temporary file. Atomic publication covers concurrent visibility and
does not guarantee directory metadata survives power loss.

The Ubuntu and macOS `rust` CI jobs run the storage integration suite,
including the create and replace races, whole-object reads, and path safety.
Windows support and CI coverage are deferred.
