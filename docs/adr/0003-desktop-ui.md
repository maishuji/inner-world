# ADR 0003: Keep GTK 4 for the Linux POC

Status: Current POC decision; not a commitment for mobile or other desktop targets.

## Context

The POC must browse an existing local Markdown folder, work offline for reading and search, and optionally invoke a sandboxed Codex subprocess after explicit disclosure approval. The immediate target is one Linux laptop. A second laptop and phone access are deferred. GTK 4.8 has already built and run on the target, and the review flow has a GTK test using a fake provider. See the [POC requirements](../prd/poc.md) and [validation evidence](../architecture/poc.md).

## Options

| Option | Benefits | Tradeoffs for this POC |
| --- | --- | --- |
| GTK 4 desktop UI | Native folder chooser, direct calls into Rust, no local HTTP listener or web assets | Requires GTK and a desktop display; no ready-made Android client; visual comparisons with web UI were not measured |
| Browser-only UI | Responsive layout; can work offline with a suitable local data and caching design | Browser file access is user-mediated and browser-dependent. A normal web page cannot directly spawn the local Codex CLI. A browser-only rewrite would lose that path or require a companion |
| Browser UI with local Rust backend | Retains local file and subprocess access; could reuse a responsive UI later | Adds a local HTTP interface and lifecycle. Bind to loopback by default and design authorization and cross-origin protections before exposing file or subprocess operations; loopback alone is not authorization. Serving a phone introduces a separate data-sharing and access-control decision |
| Desktop shell with embedded web UI | Web layout with a native bridge for files and Codex; no HTTP listener required if the bridge is IPC-only | Adds a webview runtime and a privileged bridge to audit; the bridge does not automatically carry over to a phone |

## Decision and consequences

Keep the existing GTK UI for the POC. It satisfies the immediate Linux workflow with fewer interfaces to configure and test. This is not a claim that GTK renders better, is universally more secure, or that a browser UI cannot work offline. In either design, isolate Codex separately and require approval before transmitting source text.

The core module interfaces do not depend on GTK; the desktop feature is optional. A different UI can reuse the reader, annotation store and Codex adapter on Linux. That does not make the Linux-specific adapter portable. Do not build a parallel web UI just to preserve the option.

## Revisit when

Reopen this decision if phone access becomes a near-term requirement, the second laptop cannot easily run GTK, or a tested UI need is significantly harder to deliver with GTK. Before switching, prototype opening and searching the same local corpus, reviewing a suggestion, and persisting a theme. For mobile, first choose between a read-only export and a client accessing a synchronized library; changing the GUI toolkit does not transfer the notes or run Codex on the phone.
