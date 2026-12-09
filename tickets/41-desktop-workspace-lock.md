# 41 Release the desktop workspace lock after removal or drop

**What to build:** Release the desktop workspace lock when its owner removes the workspace or drops it, even while a forked subprocess still holds an inherited descriptor.

**Blocked by:** None. Follows the local workspace implementation in [35](35-desktop-workspace-onboarding.md).

**Status:** done

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding)

- [x] A second workspace owner is blocked while the first holds the lock. It can acquire the lock immediately after removal or drop, even while a child that inherited the lock descriptor is still running.
- [x] The default-parallel desktop transport suite passes ten consecutive runs, including workspace restart and cleanup after a failed owner credential save.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Workspace ownership is exclusive and releases immediately on removal or drop while a child still holds an inherited descriptor. | Integration | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib --test transport` runs `relay::onboarding::workspace_releases_lock_before_forked_child_exits`. |
| Workspace restart and failed owner save cleanup pass under default test parallelism. | Integration | Run the same command ten consecutive times, including `relay::relay_https_bootstrap_creates_one_parent_and_resumes` and `relay::relay_https_failed_owner_save_allows_connect_and_remove`. |
