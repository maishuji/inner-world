# Proposed architecture and implementation plan

One local Rust desktop process owns library browsing and review. Codex is an optional child process, not the owner of the library. The source folder belongs to the user and may already be a Git worktree. No service needs to run in the background.

| Boundary | Input → output | Authority |
| --- | --- | --- |
| Library reader | Chosen folder → titles, paths and searchable passages | Read existing Markdown; never migrate it on open |
| Theme review | Suggestions + user edits → approved assignments | Only explicit acceptance may change saved themes |
| Local metadata | Approved assignments → restart-safe filters | App-owned file outside the source folder; not a database service |
| Codex adapter | Confirmed excerpt → candidate labels or typed failure | Neither edits notes nor decides which labels to persist |

## From click to result

The GUI previews the disclosure before launching a bounded worker. Invoke the CLI directly, not through a shell, with an isolated working directory, read-only sandbox, and ChatGPT-only login. Pass the approved excerpt through stdin; do not pass the library path. Treat note text as data, and model output as untrusted. Do not grant the worker tools or rely on a prompt alone to constrain file access. Review effective isolation before testing personal notes. Parse the final agent message from the event stream and validate a bounded list of strings. Timeout, cancellation or validation failure returns to review without a write. Do not log prompts or credentials.

A previous standalone experiment used Codex CLI 0.173.0 with ChatGPT authentication and received JSON themes for a synthetic gardening note. It did not test a Rust GUI, production isolation, error handling, quotas or account billing. See [OpenAI authentication](https://developers.openai.com/codex/auth/).

## Delivery sequence and gates

1. **Offline reader.** Use synthetic Markdown fixtures including French text and an undated note. Find a phrase, open its source and verify the input bytes did not change.
2. **Review and persistence.** Inject a fake suggestion provider. Accept an edited label and reject another; restart and verify filters. Simulate a failed write: keep the previous valid assignments and show the error. Prefer atomic replacement; detect external changes rather than overwrite blindly.
3. **Live adapter.** Opt in to a synthetic live test. Inspect the outbound excerpt; cancel before sending; then request and review real suggestions. Exercise wrong auth, malformed output, timeout and quota failures with a fake process, not by exhausting the subscription.
4. **Owner walkthrough.** Run the [PRD scenario](../prd/poc.md) against a selected real note with explicit disclosure consent. Compare retrieval by theme with plain text search before expanding scope.

## Decision register

- [Local files and separate ownership](../adr/0001-local-library.md)
- [User-reviewed subscription-backed suggestions](../adr/0002-suggestion-boundary.md)

Implementation checkpoint: GTK 4 hosts the French desktop UI; the local JSON file records approved labels against absolute path and SHA-256 of source content. Changed or renamed files do not silently inherit labels. Search and manual tagging are available without Codex. The live adapter is intentionally disabled: neither the CLI help nor the installed 0.173.0 app-server schema established a global pre-dispatch tool allowlist. An isolated working directory and read-only sandbox alone do not prove that private files cannot be read. Before enabling network submission, demonstrate an enforceable least-privilege boundary with synthetic fixtures and validate cancellation, quota failures and response parsing.

Open: accessibility walkthrough, annotation migration after rename, and the live adapter isolation mechanism. A relative path can locate a note for the experiment but must not silently transfer tags to unrelated content. Do not commit to a synchronization protocol or transcript format here.
