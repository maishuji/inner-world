# Inner World

**A personal space for conversation, deliberate thinking, and rediscovering ideas.**

Inner World is being built as one Linux desktop application around three complementary spaces: **Community**, **Workshop**, and **Library**. It grows out of Carnet Echo; the executable and stored-data identity are still `carnet-echo`.

## Getting Started

The Rust/GTK prototype now includes a **Community-first local conversation POC**, alongside the Library and the older scripted validation screen—not yet the complete three-space application. On Linux, with Rust 1.89+ and the GTK 4 development dependencies installed:

**Try a real local conversation with Rook:**

With Ollama running locally, `qwen2.5:14b` already installed, and `/usr/bin/curl` available:

```sh
cargo run --locked -- --community-local
```

Write freely and choose **Envoyer**. You can cancel generation or quit; to discard an active conversation, cancel first, wait for cleanup, then choose **Nouvelle conversation**. Conversations are kept only in session memory and discarded on close; there is no Library access or remote fallback. See the [local POC guide](docs/guides/community-local-poc.md) for limits, data handling and feedback prompts.

**Explore the Library with a folder of Markdown notes:**

```sh
cargo run --locked -- /path/to/notes
```

Search a phrase, add a theme manually, then restart and find the note again. Source notes are not modified. Start with synthetic notes if you are evaluating the app.

**Try the synthetic Community prototype separately:**

1. Run `mktemp -d` to create a disposable trial directory.
2. Run `cargo run --locked -- --community-demo` followed by that exact existing directory path.
3. Admit the simulated persona, then explicitly choose **Autoriser les rituels du quotidien**. Admission and interest approval are separate decisions.
4. Read the fixed opening, choose a supplied reply, and reopen the same directory to test continuity.

This separate Community demo uses authored content, not a live AI provider. Its replies remain supplied choices; use `--community-local` for free-form conversation. Neither Community path automatically transmits Library notes. See the [Community demo guide](docs/guides/community-demo.md) for controls and storage limits, and the [owner walkthrough](docs/guides/community-validation.md#owner-walkthrough-still-required) for evaluation.

## Overview

### The ambition: more than a chat window or an archive

Inner World should be worth opening even when there is nothing to accomplish. A conversation may stay a conversation. An idea may become a focused working session. Only material the owner chooses to keep should become part of the Library.

- **Community — enter without a task.** The goal is a small, recurring community of clearly artificial personas with recognizable identities, nicknames and shared interests. They can initiate a relevant exchange, offer a different perspective, or propose an introduction. The owner can reply, disagree, decline, ignore, stop, or block contact. Posting, interruption and access to prior material are separate permissions—not consequences of simply joining a conversation.
- **Workshop — choose to think something through.** The intended in-app workspace supports brainstorming from a blank draft or selected conversation turns. Continuing a thought is not the same as archiving it, disclosing its context to another persona, or changing the earlier record.
- **Library — find what is worth returning to.** External Markdown notes and explicitly retained material should make earlier thinking easier to retrieve. The longer-term discovery view should show how interests and ideas recur over time, distinguishing volume from recurrence rather than treating activity as insight.

These are parts of one experience, not three mandatory steps. Community must not depend on importing an archive; the Library must remain useful without a persona conversation.

### What exists today

| Space or capability | Current state |
| --- | --- |
| **Library / Carnet Echo** | Working Markdown browsing, text/theme search, reviewed theme assignments, chronology and session statistics. Optional remote theme suggestions require explicit excerpt confirmation. |
| **Community local POC** | Free-form conversation with one explicitly artificial persona through local Ollama (`qwen2.5:14b`); memory-only session, cancel and discard, no automatic archive or remote fallback. |
| **Community scripted demo** | Opt-in synthetic GTK prototype: one fixed shared interest and thread, supplied replies and one explicitly received local follow-up, contact settings, timed/indefinite blocks, one explicit introduction, authored safety scenarios, and a local recording-stub consent rehearsal. |
| **Workshop** | Requirements and architecture direction documented; the in-app workspace is not implemented. |
| **Desktop invitations and discovery graph** | Planned. No automatic login startup, notification delivery or historical graph is delivered. |

The local POC is a single-persona experiment, not yet a generative multi-person environment, and is separate from the scripted contact-policy screen. The demo's generic contact ledger is not a general message-delivery system: only one specially marked, fixed direct-Rook follow-up can be received into the existing thread. Accepting Kit does not create a Kit conversation, and scripted safety trials are not arbitrary-text moderation or danger detection. The milestone remains open pending remaining end-to-end requirements and owner acceptance.

### Boundaries that shape the product

- **Control before initiative.** Persona admission, shared interests, posting, interruption, introductions, retention and disclosure need distinct owner choices. An interruption setting alone does not activate notifications.
- **Local use without automatic sharing.** Browsing notes or opening a thread is not permission to send its text elsewhere. The local POC sends only its fixed persona instruction and explicitly submitted session context to Ollama on loopback; the scripted demo's recording stub makes no network calls. The Library suggestion action is a separate, explicitly confirmed remote feature.
- **Clearly artificial speakers.** The application must not disguise personas as people, manufacture first-hand experience, or claim to have intervened in the real world.
- **No obligation to produce or return.** Leaving, declining and stopping must be ordinary actions—not reasons for reminders or pursuit. The experience should be judged by whether the owner wants to revisit it, not by time spent in the app.

See the [product requirements and architecture index](docs/README.md) for the detailed contracts and current implementation checkpoints.

## Installation

Build from source on Linux with Rust **1.89 or newer**, Cargo, `pkg-config`, and GTK 4 development libraries. Local desktop checks have used Rust 1.90 and GTK 4.8; hosted CI uses Ubuntu 22.04. A graphical display is needed for GTK interaction. There is no packaged installer or database server requirement.

```sh
cargo build --locked
```

The binary is `target/debug/carnet-echo`. The GTK application ID remains `org.carnetecho.CarnetEcho`, and Library theme metadata remains under `carnet-echo/themes.json`. The Inner World product direction does not rename these compatibility identifiers.

## Usage

- **Read and retrieve:** open a note folder, switch between formatted **Lecture** and **Source Markdown**, search by text or reviewed themes, and inspect chronology and statistics. See [Library usage](docs/guides/library-usage.md).
- **Talk locally:** use `--community-local` for free-form conversation with Rook, then discard the session. See the [local Community POC](docs/guides/community-local-poc.md).
- **Explore the scripted Community trial:** use a disposable directory, choose the fixed interest explicitly, adjust the simulated persona's settings, reply, decline an introduction, and return after restart. See [Community demo usage](docs/guides/community-demo.md).
- **Evaluate rather than assume:** run the [Community owner walkthrough](docs/guides/community-validation.md). Automated fixture success cannot establish that the space feels useful or worth revisiting.

Workshop, multi-person generative Community, notifications and the discovery graph remain design goals. Optional subscription-backed ChatGPT/Luna and Claude Code/Haiku connectors are future targets, not implemented or verified integrations; no paid API or remote fallback is assumed. The local POC deliberately comes first so the owner can test the direction before more implementation.

## Development / Testing

```sh
cargo test --locked
cargo test --locked --no-default-features
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

For normal-binary desktop validation, build first and run:

```sh
python3 .github/scripts/run_desktop_tests.py
```

The desktop runner needs a display, Python GI/AT-SPI and D-Bus tools. It runs the seven allowlisted scripts with a private accessibility bus and memory-only preferences; it is **not a network or filesystem sandbox**. The local checkpoint passes 37 desktop cases across seven scripts and 33 runner unit tests. The local-entry desktop case does not submit a non-empty message; this is not network-isolation evidence. See [validation evidence and individual GTK commands](docs/guides/community-validation.md); ignored GTK tests must run in separate processes.

[Hosted CI](.github/workflows/ci.yml) checks core Rust 1.89/1.90 and desktop Rust 1.90, including individually isolated GTK tests. It does not execute the normal-binary AT-SPI suite. CI and local automation do not replace the owner walkthrough, Debian login validation, or a separately approved real-provider trial.

## Contributing

Keep personal notes outside this repository and use synthetic examples for tests. Report the reproduction steps, expected behavior, observed behavior and relevant version when opening an issue. Distinguish product goals from implemented functionality and verified results. Start with the [documentation index](docs/README.md) and [Community slice decision](docs/adr/0004-community-slices.md).

## License

No license has been selected.
