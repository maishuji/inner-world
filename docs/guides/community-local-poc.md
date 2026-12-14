# Try the local Community POC

This trial tests one question: **is a conversation with a clearly artificial, familiar persona worth opening and returning to?** It is a small interactive experiment, not the complete Community product. Rook uses a real local language model, unlike the separate [scripted demo](community-demo.md).

## Start a conversation

Requirements: a Linux graphical session, the [Rust/GTK build dependencies](../../README.md#installation), `/usr/bin/curl`, and a running local Ollama service with an installed GGUF chat model. **`qwen2.5:14b`** is the default when available. Check availability with `ollama list`. The app does not start the service or download models. Model installation and service administration remain outside the app.

From the repository root:

```sh
cargo run --locked -- --community-local
```

The repository also provides `make run` as a shortcut for the same POC entry. After `cargo build --locked`, you can launch the built binary directly:

```sh
./target/debug/carnet-echo --community-local
```

No directory argument is accepted. Launching without arguments still opens the Library; `--community-demo <directory>` still opens the persistent synthetic validation screen.

1. Read the short local-session notice. Hover over **Rook** for an introduction, or open **À propos de Rook** with the mouse or keyboard. Rook is an artificial persona, not a real person or a professional adviser.
2. Write freely in **Votre message** and press **Enter** or choose **Envoyer**. Press **Shift+Enter** to add a line break. Uncheck **Envoyer avec Entrée** to make Enter insert a line break instead; the checkbox applies to the current window. For example: “J’aimerais trouver un petit rituel pour passer du travail au temps libre, sans en faire une nouvelle obligation.”
3. Your message appears immediately in the transcript with a notice that Rook is preparing a reply. The notice is replaced by the complete reply. Rook’s Markdown is formatted without loading linked resources. The transcript scrolls to the start of the latest reply; if more text is below, **Voir la suite ↓** advances by roughly one page. Rook’s cards sit on the left and yours on the right, with bold speaker labels. The Sombre and Cerise themes also distinguish the cards by tint. Text can be selected within each card, and your own messages are displayed as typed. The composer is temporarily read-only during generation; output is not streamed. You can disagree or change direction in your next message.
4. Choose **Annuler** to stop waiting. The submitted draft remains available for editing after request cleanup. If the request fails or is cancelled, the pending turn disappears from the transcript and returns to the composer as a draft. It is not added to the context of later messages.
5. Choose **Nouvelle conversation** to open a blank thread. Active threads and completed exchanges survive restart. Use **Archives** to read, restore, or permanently delete archived threads. Use **Paramètres** to block Rook or unblock a listed persona. Blocking keeps history readable and cancels an affected pending reply; unblocking does not resend it.

There is no automatic opening message, background follow-up, introduction, notification or obligation to return. Requests begin only with **Envoyer**.

## Appearance and accessibility

**Thème** in the title bar offers **Système** (default), **Sombre** (slate with cool blue accents), and **Cerise** (pale rose with raspberry accents). Switch at any time without interrupting the conversation. The choice is per window and is not saved. System mode leaves the palette to GTK, including a high-contrast desktop theme; the title bar, window controls, and native dialogs keep their system styling.

Both custom palettes preserve native controls, keyboard navigation and the desktop font setting. They use a visible focus outline and a leading bar for selected list rows, so selection is not conveyed by hue alone. Palette tests target at least 7:1 for the defined text pairs and 3:1 for the tested focus and control-border pairs, based on the [W3C contrast guidance](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) and [visible-focus guidance](https://www.w3.org/WAI/WCAG22/Understanding/focus-visible.html). GTK applies the styles via a scoped [CSS provider](https://docs.gtk.org/gtk4/class.CssProvider.html); the app does not change desktop preferences. These checks are not a full accessibility audit.

## Choose a local model

Open **Modèle : …** beside Rook, then use **Modèle local** to choose an installed model for subsequent sends in this window. **Actualiser les modèles** reloads Ollama’s inventory after an installation or removal. The model cannot change during a request. Switching models does not clear a thread; start a new one to compare models without sharing earlier turns as context. The choice is not saved across launches. No model is downloaded or chosen as a fallback.

The app lists installed GGUF candidates on startup and checks local GGUF text-generation capability before each send. It excludes cloud tags and metadata that indicates a remote model. This check trusts the local Ollama daemon; do not map local model names to remote aliases. Loopback and the metadata check do not enforce offline inference: the daemon can resolve a model name again when chat starts. For offline use, [disable Ollama cloud features](https://docs.ollama.com/faq#how-do-i-disable-ollama-s-cloud-features) on the daemon and use a trusted local configuration.

## What is sent and kept

Model inventory (`/api/tags`) and inspection (`/api/show`) send no conversation text. Chat goes directly to **`http://127.0.0.1:11434/api/chat`**, bypassing HTTP proxy settings and curl configuration. The request contains Rook's French persona instruction with the selected model name, the completed exchanges in the active thread, and the message you explicitly send. There are no tools, Library excerpts, filesystem browsing, credentials, remote connectors, automatic retries or provider fallback.

Live Community saves threads, archives and persona blocks in `carnet-echo/community/world.json` under the desktop user-data directory (normally `$XDG_DATA_HOME`, or `~/.local/share`). Drafts and pending replies are not saved. Only one writable Community instance can open this store. An unreadable store is not replaced with an empty one.

**Paramètres → Débogage → Réinitialiser le monde…** clears the live Community store and its in-memory drafts after confirmation. It does not touch Library metadata, source Markdown, demo fixtures or installed Ollama models. Permanent deletion and reset offer no in-app recovery and are not secure disk erasure. Daemon logs, external backups, swap and crash dumps are outside this guarantee.

Cancellation terminates and reaps the local curl client before normal app shutdown completes. Disconnecting the client does **not** prove that Ollama immediately stops inference. This is not a real-time crisis service, arbitrary-text safety classifier, or guarantee that generated replies follow the persona instruction. Stop using a reply that is inappropriate or unhelpful.

## Trial limits and troubleshooting

- One active request per window; no concurrent Send while cancellation is being cleaned up.
- Up to **12 conversations per window**. Each send uses only the current thread’s completed exchanges, never another thread or its draft.
- At most **8 completed exchanges per thread**, **4,096 UTF-8 bytes per user message**, and **24 KiB for the serialized request**, including history and instructions. The context limit may be reached before exchange 8. Shorten the message or start a new conversation; history is never silently truncated.
- At most **512 generated tokens**, **16 KiB reply text** and **128 KiB captured response**. Long replies may end at the token limit.
- A **120-second total request deadline** and **5-second connection timeout**. First model loading may be slow. The app does not retry automatically.
- If unavailable, check the local Ollama service, `ollama list`, and `/usr/bin/curl`. There is no automatic remote fallback or model download.
- If context is too large, an unchanged retry will not help. Edit the draft or start again. On a request error the draft stays visible.

Future optional ChatGPT/Luna and Claude Code/Haiku subscription connectors are requested, **not implemented or verified integrations**. They must be separately selected and approved; local mode never silently sends to them. A subscription is not assumed to include a paid API key or arbitrary API access.

## Give useful feedback, then pause

Use the app in your own time. Record feedback outside the trial state; there is no telemetry or built-in feedback/transcript store. Do not publish personal conversations merely to report a problem.

- What did you want to discuss? Did Rook's replies help, distract or misunderstand?
- Where did you hesitate, feel pushed, or want a different control?
- Would you reopen it without a task? What would bring you back?
- Did the waiting time, eight-exchange limit or loss of history prevent a useful trial?
- For a bug: record the version/commit, action, expected result and actual result. Use a short synthetic reproduction where possible.

Technical readiness and passing tests do not establish product usefulness. After this POC handoff, implementation pauses for the owner's independent trial; Workshop, notifications, the discovery graph and exhaustive remaining Community scenarios are deferred.

## Validation boundaries

The default Rust tests use synthetic requests and fake processes/loopback HTTP listeners; they do not call Ollama. Ignored GTK tests inject a fake engine and run one test per process. The normal-binary desktop check exercises entry, disclosure, thread persistence and restart without drafts without calling a model:

```sh
cargo build --locked
python3 .github/scripts/run_desktop_tests.py tests/community_local.py --timeout 120
```

The runner needs a display, Python GI/AT-SPI and D-Bus tools; it isolates its accessibility bus/preferences but is not a filesystem or network sandbox. See [Community validation](community-validation.md) for existing regression checks. A separately opted-in local-model smoke test validates real transport and multi-turn completion, not the usefulness of the conversation or an immediate server-side stop guarantee:

```sh
CARNET_ECHO_LIVE_LOCAL=1 cargo test --locked --no-default-features --test community_local_live -- --ignored --exact real_local_model_completes_two_synthetic_turns --nocapture
```

This explicitly submits two synthetic turns to the fixed local model and prints only reply sizes and timings. In the 2026-12-12 local trial, both completed: about 29 seconds for the first reply and 1.7 seconds for the second. These are one machine's observations, not latency guarantees or owner acceptance.
