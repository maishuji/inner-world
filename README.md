# Inner World

**A personal space for conversation, deliberate thinking, and rediscovering ideas.**

## Getting Started

Inner World is an early Linux desktop project, growing out of Carnet Echo. Its Community proof of concept (POC) lets you chat with two artificial personas, Rook and Kit, in separate one-on-one threads. Each persona can have a [preferred model](docs/guides/community-local-poc.md#choose-a-model). You can override it temporarily for one thread. Changing models doesn’t change their identities. Threads don’t share history or summaries, and there are no group chats or automatic introductions. This is a source-based preview, not a packaged release or the complete product.

### Try the local Community POC

You need Linux with a graphical session, Rust and Cargo 1.89 or newer, GTK 4 development libraries, `pkg-config`, `/usr/bin/curl`, and a local Ollama service with an installed GGUF chat model, such as `qwen2.5:14b` (the default). The app does not download the model or start Ollama. For offline use, [disable cloud features on the Ollama daemon](https://docs.ollama.com/faq#how-do-i-disable-ollama-cloud-features); a loopback address does not enforce offline inference.

```sh
git clone https://github.com/maishuji/inner-world.git
cd inner-world
cargo run --locked -- --community-local
# or
make run
```

Choose **Nouvelle conversation** to preview the profiles in a French modal dialog. Select **Avec Rook** or **Avec Kit** to start a thread, or **Annuler** to cancel. Blocked contacts are disabled. Write a message and choose **Envoyer**. You can switch among separate conversations and drafts in the same window. Completed exchanges and explicit thread actions are saved locally. Closing the window discards unsent drafts and pending requests, not saved threads. There is no Library access or remote fallback.

Ollama is the default. [Codex · Luna · Distant](docs/guides/community-local-poc.md#choose-luna) is the optional remote choice in the same model picker. Choosing Luna shows a warning once; each explicit send or continuation then uses the ChatGPT subscription without a per-turn confirmation. The prompt may include recent messages from that thread and is sent to OpenAI over the Internet. Selecting or saving Luna alone sends nothing.

The current source integrates [Web search](docs/guides/community-local-poc.md#integrated-web-search) (P5b) into the normal **Inner World** launcher. An earlier installation may still show **Rechercher sur le Web** instead of **Paramètres → Recherche Internet**. Manual is the default, Assisted is opt-in and Off blocks search, not Luna. Docker and the pinned image are needed only for on-demand hosting, not ordinary chat. Before sending your question, the app checks readiness on both managed and explicitly configured ports. These checks do not verify service identity.

[Earlier port-only builds](docs/guides/community-local-poc.md#ask-a-web-question) require a trusted local SearXNG instance with JSON enabled. In either workflow, confirming a Web search sends your public question (up to 1,024 UTF-8 bytes) to SearXNG, which may query multiple external engines even when you choose Ollama. Your selected model (Ollama or Luna) answers from untrusted snippets without thread history. The app does not open the linked pages. If the snippets omit a detail, check the original source yourself.

## Overview

Inner World is intended to be a personal space with recurring, clearly artificial personas—not a productivity funnel or a system that pressures you to produce, share, or return. Conversation can be worthwhile without becoming a task. The person using the app chooses what, if anything, to carry forward.

The longer-term direction brings together three complementary spaces:

- **Community — a place to enter without a task.** A small recurring community of artificial personas should have recognizable identities, shared interests, and distinct perspectives. They could start relevant conversations or propose introductions, subject to your choices. Joining a conversation should not silently grant permission to post, interrupt, access earlier material, or introduce someone.
- **Workshop — choose to explore an idea.** The intended in-app workspace supports brainstorming from a blank draft or selected conversation turns. Continuing a thought should not automatically archive it or disclose its context.
- **Library — rediscover what you chose to keep.** Local Markdown notes and deliberately retained material should make earlier thinking easier to retrieve. A future discovery view could reveal recurring interests and connections over time. The Library remains useful on its own; using Community does not require importing an archive.

These are product aims, not a claim that all three spaces are implemented. Today, the local conversation POC and the working Library are available, alongside an older synthetic Community developer demo. The full multi-person Community, in-app Workshop, notifications, and discovery graph are not delivered. The demo is a separate scripted prototype, not a live multi-person AI environment; its details belong in the [demo guide](docs/guides/community-demo.md).

The app keeps the `carnet-echo` executable and data identity for compatibility. See the [changelog](CHANGELOG.md) for the source preview's capabilities and the [documentation index](docs/README.md) for guides, requirements, and architecture notes.

## Installation

The supported path for this POC is to build from source on Linux. Use Rust/Cargo **1.89 or newer**, `pkg-config`, GTK 4 development libraries, and a graphical session to run the desktop app. The local Community POC additionally requires `/usr/bin/curl`, a running local Ollama service, and at least one installed GGUF chat model. Choose it under **Local · …** in an active thread. The POC requires a 12,288-token context window. Install and administer Ollama and its model separately; the app does not start the service or download models.

From the cloned repository, build the GTK application with:

```sh
cargo build --locked
```

This produces `target/debug/carnet-echo`. Compatibility identifiers are unchanged: executable `carnet-echo`, GTK application ID `org.carnetecho.CarnetEcho`, and Library metadata under the user-data directory at `carnet-echo/themes.json`. The [local POC guide](docs/guides/community-local-poc.md) covers its runtime requirements; the [Library guide](docs/guides/library-usage.md) explains opening a Markdown folder.

### Install an optimized local build on Debian 12

With the build prerequisites above plus `make`, Python 3.11+, `dpkg-dev` and `binutils`, run `make deb` from the checkout. This builds the current working tree, including uncommitted changes, and writes a timestamped `.deb` and SHA-256 checksum under `target/debian/`. Run the exact `sudo apt install ./target/debian/…` command printed by the build. The package is for local testing, not a signed public release.

Close the development app first. Search for **Inner World** in the application menu to open local Community, or use the launcher’s **Open Library** action where supported. The package uses the same local data as `make run`. If you need to downgrade, back up `carnet-echo/community/world.json` under your user-data directory before first launch: older builds may reject saved summaries or reply length-limit markers. This build reads older snapshots without those fields. Ollama and models are not bundled.

**Upgrades:** Close the app and install the newer `.deb` directly. Keep the package name `inner-world` and increase the Debian version for each upgrade. APT replaces the old executable and launcher in place; do not uninstall first. `sudo apt remove inner-world` removes the application and launcher without deleting your conversations.

**Data compatibility:** Packages must not modify users’ home directories. Before shipping an incompatible data change, document the affected versions, downgrade limits and recovery steps. The app must warn each affected user before conversion or make a verified, private backup before writing the new format. Never silently reset an incompatible store. For a manual backup, close all instances and copy `carnet-echo/community/world.json` and `carnet-echo/themes.json` (if present) from `$XDG_DATA_HOME` (default `~/.local/share`) to a private directory. To roll back, close the app, preserve the newer files separately, then restore the matching backup to the original paths. Restoring an older snapshot will not include later changes.

## Usage

In live Community, open **Paramètres → Apparence** to choose **Thème** (**Système**, **Sombre** or **Cerise**), show speaker names, set separate bubble colors for yourself and each persona, move your bubbles inward or adjust both inner margins. Appearance changes apply immediately and are saved locally for the next launch. The Library and scripted demo keep their title-bar theme selector. See [appearance and accessibility](docs/guides/community-local-poc.md#appearance-and-accessibility).

- **Local conversation:** launch with `cargo run --locked -- --community-local` or `make run`. Each explicit send uses your message and a bounded window of the selected thread. When older exchanges no longer fit, the same local model can summarize them without replacing the original transcript. Inspect the saved summary under **Mémoire du fil**. There is no remote fallback, automatic archiving, background follow-up, or automatic Library export. See the [local POC guide](docs/guides/community-local-poc.md) for limits and data handling.
- **Ollama reply length:** In **Paramètres → Longueur maximale des réponses**, choose **Courte** (512 tokens), **Normale** (1,024), **Détaillée** (2,048, the default each session) or **Étendue** (4,096). Summaries use a separate 512-token limit. Each inference has a 600-second deadline.
- **Interrupted replies:** Web answers cannot be continued. Only the latest ordinary reply can be continued, and only if Ollama reported a length stop. Choose **Continuer la réponse** to ask the currently selected model to extend it in place. This sends the original question and a bounded tail of the reply, not your draft. **Annuler** keeps the saved reply and draft intact. The [combined reply limit](docs/guides/community-local-poc.md#reply-length-and-continuation) is 16 KiB.
- **Library:** run `make run-library` to preserve the Library entry path; set `NOTES=/path/to/markdown` to open a folder. Launching the binary without arguments also preserves the existing Library behavior. Open a Markdown folder to browse and search notes. Theme suggestions are a separate optional remote action: review and explicitly confirm an excerpt before sending it. See [Library usage](docs/guides/library-usage.md).
- **Synthetic Community demo:** a separate, older developer validation screen uses authored content and supplied replies. It is not the local model POC; see the [demo guide](docs/guides/community-demo.md) before trying it.

The interface is currently French. Claude Haiku is not connected. There is no paid API fallback.

## Development / Testing

The project uses Rust 2021 and requires Rust 1.89 or newer. The standard tests also need a native C toolchain and a compatible `/usr/bin/bwrap` supporting `--disable-userns` for the Linux isolation tests. These are test prerequisites, not requirements for running the local conversation POC. See the [validation guide](docs/guides/community-validation.md) before substituting a distro Bubblewrap package.

From the repository root, run the standard checks:

```sh
cargo test --locked
cargo test --locked --no-default-features
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

GTK desktop checks require a graphical display and additional Python GI/AT-SPI and D-Bus tools. Their runner is not a network or filesystem sandbox. See [Community validation](docs/guides/community-validation.md) for the available checks and their limits. Default tests do not invoke a real model or establish that the POC is useful to people. The [local POC guide](docs/guides/community-local-poc.md#validation-boundaries) also documents a separately opted-in local-model smoke check.

## Contributing

Follow the [independent UX review gates](AGENTS.md) before and after UX implementation.

Use synthetic examples for tests and keep personal notes outside the repository. When reporting an issue, include concise reproduction steps, expected and observed behavior, and the relevant version or commit. Distinguish implemented behavior from product goals and verified results. Start with the [documentation index](docs/README.md) and [Community slice decision](docs/adr/0004-community-slices.md).

## License

This project is licensed under the MIT License; see [`LICENSE`](LICENSE) for the full text. The license applies to this project's code and documentation. Dependencies, Ollama, and model weights have their own terms. See the [changelog](CHANGELOG.md) for upgrade notes and [GitHub Releases](https://github.com/maishuji/inner-world/releases) for published source previews.
