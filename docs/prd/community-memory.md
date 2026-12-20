# Community memory

Status: implemented on the feature branch; independent desktop acceptance and hosted CI remain release gates. This is a slice of [Community](community.md), not a new product milestone.

## User contract

- Completed exchanges and explicit thread/contact actions survive restart. Unsent drafts and in-flight requests stay in memory. Loading a thread never invokes Ollama. An explicit send uses only that active thread's history.
- Archive moves a thread out of the active list and makes it read-only. Restore returns the same thread. Permanent deletion is available only in Archives after confirmation; there is no app undo or recovery. This is not a guarantee of disk erasure or removal from external backups.
- Blocking targets a stable persona ID, not a model or a thread. Blocked threads remain readable. Blocking cancels that persona's pending reply; unblocking does not restart it or restore archived threads. Settings lists blocked personas and offers Unblock.
- Settings → Debug → Reset the World requires explicit confirmation. It clears live Community threads, archives and blocks, including session drafts, and invalidates pending replies. It never touches Library, source Markdown, demo fixtures or installed Ollama models.

## Acceptance

Create two threads, archive one and block Rook. Restart and verify both histories and the block. Restore the archived thread; it remains read-only until unblock. Archive and permanently delete it; restart and verify only the other thread remains. Reset with a fake reply pending; neither the reply nor restart may restore deleted state. Library and demo data stay byte-identical. Also exercise a conflicting second launch, a failed write and an unreadable snapshot.

Out of scope for this storage slice: sync, cross-thread memory, summaries, model changes, notifications, and Workshop. See [the storage decision](../adr/0005-community-memory.md). [ADR 0007](../adr/0007-persona-model-selection.md) covers model selection separately: a provider change must not migrate or clear a thread, and local history is not permission to transmit it.
