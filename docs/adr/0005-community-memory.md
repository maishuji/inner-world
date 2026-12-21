# ADR 0005: One local snapshot for live Community

**Status:** Accepted; implemented on the Community memory feature branch.

## Context

The live Community POC holds multiple threads in memory. The scripted demo already has separate fixture stores. Moving live conversations to disk must not couple those stores or leave draft and worker state on disk.

## Decision

Use one versioned JSON snapshot in a dedicated `community` subdirectory of the application's user-data directory. A GTK-independent store owns stable thread IDs, persona IDs, completed exchanges, archive state and blocks. Hold a nonblocking OS file lock on a separate, stable lock file for the lifetime of the writable session. A second writer is rejected. No database or event log is needed for the bounded POC. The desktop entry must supply a trusted, session-owned application data directory. The store rejects symlinks at its managed paths and checks private permissions and ownership; the lock coordinates cooperating instances, not processes that can replace files in that directory. The snapshot budget reserves capacity for block and archive metadata.

Web search extension: use version 2 only when a thread has `web_sources` entries keyed by one-based exchange number. An empty list remains readable for compatibility with earlier snapshots. New Web answers require at least one usable search reference. Store the question, answer and reference metadata in the same atomic replacement. Never include the reference map in model context. Version 1 remains readable and is written when no Web entries exist. Older builds reject version 2; keep a pre-upgrade backup before testing a downgrade.

For [SearXNG retrieval](../architecture/community-models.md#one-shot-web-search), save neither the snippets nor the assembled prompt. Later turns may reuse the question and answer, including any excerpt the model repeats in its prose. References record search results, not proof of the answer. Reject continuation of truncated Web answers: the original snippets are unavailable, and a new search requires explicit user action.

Apply changes to a copy, write a private temporary file in the same directory, flush and sync it, then replace the snapshot atomically. Only then change the in-memory state. Reject unknown versions and invalid snapshots without replacing them. Do not retain automatic backup snapshots containing deleted messages. This is atomic replacement, not a guarantee of persistence through power loss or secure erasure.

GTK keeps drafts and request identity in memory. On reply completion, verify the request identity and originating thread, then ask the store to commit the pair only if the thread is active and the persona is not blocked. Block, archive and reset invalidate affected pending work. Reset replaces the snapshot with an empty state while retaining the lock; it is not recursive directory deletion.

## Recovery after interrupted initialization

On open, the lock holder removes only verified, owned, single-link regular files in the reserved `.world-staging-*.tmp` namespace. A staging file must have mode `0600`, or be empty with only a subset of those permission bits, as can happen if the app stops before setting the mode. Other modes fail closed; unrelated and legacy temporary names are left alone.

A crash during first-time initialization can also leave the `community` directory or `world.lock` more restrictive than required. The store does not repair either automatically:

1. Stop **all** app instances before inspecting or changing anything.
2. Locate the exact `community` directory under the application's trusted user-data directory. Verify that `community` is a real directory and that `community/world.lock`, if present, is a regular file. Both must be owned by your session user and neither may be a symlink. If you cannot verify the path, type, or ownership, stop without making changes.
3. Restore permissions only on those verified objects: `0700` for `community` and `0600` for `community/world.lock`. Do not delete, rename, or replace `world.lock` or `world.json`, and do not change permissions recursively. Restart the app once the modes are correct.

## Verification

Use temporary-directory tests for restart, contention, malformed snapshots and failed writes; use a fake engine for delayed-reply and desktop acceptance. See the [product contract](../prd/community-memory.md).
