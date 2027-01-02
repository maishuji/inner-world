# Library architecture and project decisions

This page describes the Library POC. For live conversations, see [Community model selection and routing](community-models.md). Library disclosure approval never authorizes a Community turn, or vice versa.

One local Rust desktop process owns library browsing and review. Codex is an optional child process, not the owner of the library. The source folder belongs to the user and may already be a Git worktree. No service needs to run in the background.

| Boundary | Input → output | Authority |
| --- | --- | --- |
| Library reader | Chosen folder → titles, paths and searchable passages | Read existing Markdown; never migrate it on open |
| Theme review | Suggestions + user edits → approved assignments | Only explicit acceptance may change saved themes |
| Local metadata | Approved assignments → restart-safe filters | App-owned file outside the source folder; not a database service |
| Codex adapter | Confirmed excerpt → candidate labels or typed failure | Neither edits notes nor decides which labels to persist |

## From click to result

The GUI previews the disclosure before launching a bounded worker. Invoke the CLI directly, not through a shell, with an isolated working directory, read-only sandbox, and ChatGPT-only login. Pass the approved excerpt through stdin; do not pass the library path. Treat note text as data, and model output as untrusted. Disable available agent features where supported; enforce local file visibility outside Codex with Bubblewrap rather than relying on a prompt or a complete tool allowlist. Review effective isolation before testing personal notes. Parse the final agent message from the event stream and validate a bounded list of strings. Timeout, cancellation or validation failure returns to review without a write. Do not log prompts or credentials.

A previous standalone experiment used Codex CLI 0.173.0 with ChatGPT authentication and received JSON themes for a synthetic gardening note. It did not test a Rust GUI, production isolation, error handling, quotas or account billing. See [OpenAI authentication](https://developers.openai.com/codex/auth/).

## Delivery sequence and gates

1. **Offline reader.** Use synthetic Markdown fixtures including French text and an undated note. Find a phrase, open its source and verify the input bytes did not change.
2. **Review and persistence.** Inject a fake suggestion provider. Accept an edited label and reject another; restart and verify filters. Simulate a failed write: keep the previous valid assignments and show the error. Prefer atomic replacement; detect external changes rather than overwrite blindly.
3. **Live adapter.** Opt in to a synthetic live test. Inspect the outbound excerpt; cancel before sending; then request and review real suggestions. Exercise wrong auth, malformed output, timeout and quota failures with a fake process, not by exhausting the subscription.
4. **Owner walkthrough.** Run the [PRD scenario](../prd/poc.md) against a selected real note with explicit disclosure consent. Compare retrieval by theme with plain text search before expanding scope.

## Decision register

- [Local files and separate ownership](../adr/0001-local-library.md)
- [User-reviewed subscription-backed suggestions](../adr/0002-suggestion-boundary.md)
- [GTK 4 for the Linux POC](../adr/0003-desktop-ui.md)
- [Community component boundaries](../adr/0004-community-slices.md)
- [Local Community storage](../adr/0005-community-memory.md)
- [Community bubble styling](../adr/0006-community-bubbles.md)
- [Persona model selection and remote disclosure](../adr/0007-persona-model-selection.md)
- [Shared ACP client (proposed)](../adr/0008-acp-client.md)
- [ACP provider qualification (proposed)](../adr/0009-acp-provider-boundary.md)

## Library implementation and validation

Implementation checkpoint: GTK 4 hosts the French desktop UI; the local JSON file records approved labels against absolute path and SHA-256 of source content. Changed or renamed files do not silently inherit labels. Search and manual tagging are available without Codex. The CLI runs in a Bubblewrap filesystem namespace without the host home, repository, or user configuration. The approved excerpt is passed on stdin. The worker sees a pinned native binary, DNS configuration, CA bundle, isolated temporary files, and a read-only staged ChatGPT login without API key or usable refresh token. Authentication is not written back. An expired login, incompatible binary or unavailable sandbox fails closed. This is not a network sandbox: shared networking can reach localhost and abstract sockets. Do not rely on this boundary if private notes are exposed by a reachable service.

Validation on Linux with Codex CLI 0.173.0: a static probe in the same mount layout could read its fixture credential but not a host note, an unmounted sibling file or a pathname socket; it did not inherit the fixture environment variable. The opt-in `cargo test --locked --test live -- --ignored` returned themes for a fictitious gardening note through the actual adapter. No personal note was submitted. A separate GTK test with a fake provider exercises cancellation before submission, the exact approved excerpt, editing and discarding suggestions, and closing and reopening the library with its accepted theme. The opt-in GTK run with `CARNET_ECHO_LIVE_GUI=1` also completed a real request on synthetic text, edited the suggestion and found the original note after reopening the library. The offline GTK run additionally launches a fresh process against the saved annotations to verify retrieval after a process restart. Neither synthetic run establishes usefulness on the owner’s corpus.

Desktop compatibility checkpoint (2026-12-05): `main.rs` now owns startup and delegates library behavior to `library_ui.rs`. The exact GTK restart test is `library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart`; its child checks that one test actually ran rather than trusting a zero-test success. `python3 tests/desktop_launch.py` independently exercises normal binary folder arguments and the existing user-data location with temporary synthetic data through AT-SPI. It passed against startup from commit `1ea4711` and the extracted startup, including a no-match search, existing and manually added theme retrieval after restart, and unchanged Markdown bytes. These are characterization checks, not a behavior change or evidence of community/notification support. The test requires a display and Python GI/AT-SPI; it does not disable networking or validate accessibility for human use.

Open: accessibility walkthrough, annotation migration after rename, and stronger network isolation. A relative path can locate a note for the experiment but must not silently transfer tags to unrelated content. Do not commit to a synchronization protocol or transcript format here.

## CI Bubblewrap compatibility

Run `47904652986` failed all jobs because Ubuntu 22.04's packaged Bubblewrap rejects the required `--disable-userns` option. CI therefore builds upstream Bubblewrap 0.12.0 from its release archive (SHA-256 `9760d007363e3abba7c747489910f9f82d9fca53ba3bd3282e396fa3c97a3314`) on GitHub-hosted ephemeral runners and installs only `/usr/bin/bwrap`; the installer refuses local and self-hosted execution. The release API and 0.12.0 source were checked for this pin and option. See the [failed hosted run](https://github.com/maishuji/inner-world/actions/runs/47904652986) and [upstream release](https://github.com/containers/bubblewrap/releases/tag/v0.12.0). This records the intended compatibility fix, not a successful rerun of CI; test isolation remains enabled, and no host user-namespace setting is weakened.
