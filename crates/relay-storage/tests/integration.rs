use std::fs;
use std::path::Path;
use std::sync::Barrier;
use std::thread;

use relay_storage::{
    GetResult, LocalDirStorage, PutCondition, Storage, StorageError, StoredObject,
};

const KEY: &str = "threads/demo/meta.json";
const ORIGINAL: &[u8] = br#"{"x":1}"#;
const UPDATED: &[u8] = br#"{"x":2}"#;
const CREATE: PutCondition<'static> = PutCondition::IfNoneMatchStar;

fn found(storage: &dyn Storage, key: &str) -> StoredObject {
    let GetResult::Found(object) = storage.get(key, None).unwrap() else {
        panic!("expected an object at {key}");
    };
    object
}

#[test]
fn conflicting_create_preserves_original() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();

    let etag = storage.put(KEY, ORIGINAL, CREATE).unwrap();
    assert!(matches!(
        storage.put(KEY, UPDATED, CREATE),
        Err(StorageError::PreconditionFailed(_))
    ));
    assert_eq!(fs::read(root.path().join(KEY)).unwrap(), ORIGINAL);
    assert_eq!(found(&storage, KEY).etag, etag);
}

fn assert_race_has_one_winner(root: &Path, condition: PutCondition<'_>) {
    let start = Barrier::new(2);
    let contenders = [UPDATED, br#"{"x":3}"#];
    let outcomes = thread::scope(|scope| {
        let writers = contenders.map(|body| {
            let start = &start;
            scope.spawn(move || {
                let storage = LocalDirStorage::new(root).unwrap();
                start.wait();
                (body, storage.put(KEY, body, condition))
            })
        });
        writers.map(|writer| writer.join().unwrap())
    });

    let ([
        (body, Ok(etag)),
        (_, Err(StorageError::PreconditionFailed(_))),
    ]
    | [
        (_, Err(StorageError::PreconditionFailed(_))),
        (body, Ok(etag)),
    ]) = outcomes
    else {
        panic!("expected one winning write and one precondition failure: {outcomes:?}");
    };
    let storage = LocalDirStorage::new(root).unwrap();
    assert_eq!(
        found(&storage, KEY),
        StoredObject {
            body: body.to_vec(),
            etag
        }
    );
}

#[test]
fn racing_create_has_one_winner() {
    let root = tempfile::tempdir().unwrap();
    assert_race_has_one_winner(root.path(), CREATE);
}

#[test]
fn replace_requires_current_etag() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();

    assert!(matches!(
        storage.put(KEY, UPDATED, PutCondition::IfMatch("missing")),
        Err(StorageError::PreconditionFailed(_))
    ));
    assert_eq!(storage.get(KEY, None).unwrap(), GetResult::Missing);
    let original_etag = storage.put(KEY, ORIGINAL, CREATE).unwrap();
    let updated_etag = storage
        .put(KEY, UPDATED, PutCondition::IfMatch(&original_etag))
        .unwrap();
    assert_ne!(original_etag, updated_etag);
    for stale_etag in [&original_etag[..], "*"] {
        assert!(matches!(
            storage.put(KEY, ORIGINAL, PutCondition::IfMatch(stale_etag)),
            Err(StorageError::PreconditionFailed(_))
        ));
    }
    assert_eq!(
        found(&storage, KEY),
        StoredObject {
            body: UPDATED.to_vec(),
            etag: updated_etag
        }
    );
}

#[test]
fn racing_replace_has_one_winner() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let etag = storage.put(KEY, ORIGINAL, CREATE).unwrap();
    assert_race_has_one_winner(root.path(), PutCondition::IfMatch(&etag));
}

#[test]
fn readers_see_whole_objects_during_replace() {
    let root = tempfile::tempdir().unwrap();
    let reader = LocalDirStorage::new(root.path()).unwrap();
    let writer = LocalDirStorage::new(root.path()).unwrap();
    let first = format!(r#"{{"body":"{}"}}"#, "a".repeat(128 * 1024));
    let second = format!(r#"{{"body":"{}"}}"#, "b".repeat(256 * 1024));
    let mut etag = writer.put(KEY, first.as_bytes(), CREATE).unwrap();
    let start = Barrier::new(2);

    thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            for body in [&second, &first].into_iter().cycle().take(32) {
                etag = writer
                    .put(KEY, body.as_bytes(), PutCondition::IfMatch(&etag))
                    .unwrap();
            }
        });
        start.wait();
        for _ in 0..64 {
            let body = found(&reader, KEY).body;
            assert!(body == first.as_bytes() || body == second.as_bytes());
        }
    });
    assert_eq!(found(&reader, KEY).etag, etag);
}

#[test]
fn matching_read_returns_not_modified() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    assert_eq!(
        storage.get(KEY, Some("missing")).unwrap(),
        GetResult::Missing
    );
    let etag = storage.put(KEY, ORIGINAL, CREATE).unwrap();

    assert_eq!(
        storage.get(KEY, Some(&etag)).unwrap(),
        GetResult::NotModified
    );
    assert_eq!(
        storage.get(KEY, Some("different")).unwrap(),
        GetResult::Found(StoredObject {
            body: ORIGINAL.to_vec(),
            etag
        })
    );
}

#[test]
fn etag_follows_documented_formatting_rule() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let compact = storage.put(KEY, ORIGINAL, CREATE).unwrap();
    assert_eq!(
        compact,
        "\"e57bab1f76777f95cf747ce1017f3fb22ab870e9b070e7b641bce129147b0a239cd58c340dc44a9f2c551d84b4e6538ded3cab8b68931fa2643d0b19914edc5f\""
    );

    let formatted = br#"{ "x": 1 }"#;
    let spaced = storage
        .put(KEY, formatted, PutCondition::IfMatch(&compact))
        .unwrap();
    assert_eq!(
        spaced,
        "\"523a78cc74dae02aa06f2dda359a2bd4c83b53c363aece9eebb3e730dd7f0354ec35cc5ad4f7f45df256b159085d9ab53e23319914286e14152126077dea7e41\""
    );
    assert_eq!(
        found(&storage, KEY),
        StoredObject {
            body: formatted.to_vec(),
            etag: spaced
        }
    );
}

#[test]
fn unsafe_keys_are_rejected() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().join("root");
    let outside = sandbox.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("original.json"), ORIGINAL).unwrap();
    let storage = LocalDirStorage::new(&root).unwrap();

    let absolute = outside.join("new.json");
    for key in [
        "",
        "/outside/new.json",
        "../outside/new.json",
        "a/../../outside/new.json",
        "a/./new.json",
        "a//new.json",
        "a/new.json/",
        r"..\outside\new.json",
        "C:/outside/new.json",
        "a/.. /new.json",
        "a/new.json:stream",
        "a/new.json\0",
        ".relay-lock",
        absolute.to_str().unwrap(),
    ] {
        assert!(
            matches!(storage.get(key, None), Err(StorageError::InvalidKey(_))),
            "{key:?}"
        );
        assert!(
            matches!(
                storage.put(key, UPDATED, CREATE),
                Err(StorageError::InvalidKey(_))
            ),
            "{key:?}"
        );
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(outside.join("original.json"), root.join("leaf.json")).unwrap();
        assert!(matches!(
            storage.get("leaf.json", None),
            Err(StorageError::UnsafePath(_))
        ));
        assert!(matches!(
            storage.put("leaf.json", UPDATED, CREATE),
            Err(StorageError::UnsafePath(_))
        ));
    }
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("escape"))
            .arg(&outside)
            .status()
            .unwrap()
            .success()
    );
    #[cfg(any(unix, windows))]
    {
        assert!(matches!(
            storage.get("escape/original.json", None),
            Err(StorageError::UnsafePath(_))
        ));
        assert!(matches!(
            storage.put("escape/new.json", UPDATED, CREATE),
            Err(StorageError::UnsafePath(_))
        ));
    }

    assert!(!outside.join("new.json").exists());
    assert_eq!(fs::read(outside.join("original.json")).unwrap(), ORIGINAL);
}

#[test]
fn portable_paths_preserve_identifier_case_and_device_names() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let longest = format!("threads/{}/meta.json", "A".repeat(128));

    for (key, body) in [
        ("threads/demo/meta.json", ORIGINAL),
        ("threads/Demo/meta.json", UPDATED),
        ("threads/con/meta.json", ORIGINAL),
        ("threads/COM1/meta.json", UPDATED),
        (longest.as_str(), UPDATED),
    ] {
        storage.put(key, body, CREATE).unwrap();
        assert_eq!(found(&storage, key).body, body);
    }
    assert_eq!(found(&storage, "threads/demo/meta.json").body, ORIGINAL);
}

#[test]
fn listing_returns_direct_objects_with_logical_names() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    assert!(storage.list("threads/Demo").unwrap().is_empty());
    for key in [
        "threads/Demo/meta.json",
        "threads/Demo/Meta.json",
        "threads/Demo/con.json",
        "threads/Demo/log/entry.json",
    ] {
        storage.put(key, ORIGINAL, CREATE).unwrap();
    }
    let keys = root.path().join("threads");
    let directory = fs::read_dir(keys).unwrap().next().unwrap().unwrap().path();
    fs::write(directory.join(".relay-tmp-interrupted"), ORIGINAL).unwrap();
    let mut names = storage.list("threads/Demo").unwrap();
    names.sort_unstable();
    assert_eq!(names, ["Meta.json", "con.json", "meta.json"]);
    assert!(matches!(
        storage.list("threads/../Demo"),
        Err(StorageError::InvalidKey(_))
    ));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.path(), directory.join("escape")).unwrap();
        assert!(matches!(
            storage.list("threads/Demo/escape"),
            Err(StorageError::UnsafePath(_))
        ));
        assert!(matches!(
            storage.list("threads/Demo"),
            Err(StorageError::UnsafePath(_))
        ));
    }
}
