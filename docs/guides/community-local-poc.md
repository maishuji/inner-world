# Try the local Community POC

This trial tests one question: **is a conversation with a clearly artificial, familiar persona worth opening and returning to?** It is a small interactive experiment, not the complete Community product. Rook uses a real local language model, unlike the separate [scripted demo](community-demo.md).

## Start a conversation

Requirements: a Linux graphical session, the [Rust/GTK build dependencies](../../README.md#installation), `/usr/bin/curl`, and a running local Ollama service with **`qwen2.5:14b` already installed**. Check availability with `ollama list`. The app does not start the service or download models. Model installation and service administration remain outside the app.

From the repository root:

```sh
cargo run --locked -- --community-local
```

Or, after `cargo build --locked`:

```sh
./target/debug/carnet-echo --community-local
```

No directory argument is accepted. Launching without arguments still opens the Library; `--community-demo <directory>` still opens the persistent synthetic validation screen.

1. Read the local-model and session-discard notice. Rook is an artificial persona whose starting interest is everyday rituals, not a real person or a professional adviser.
2. Write freely in **Votre message** and choose **Envoyer**. For example: “J’aimerais trouver un petit rituel pour passer du travail au temps libre, sans en faire une nouvelle obligation.”
3. Wait for the complete reply. The composer is temporarily read-only during generation; output is not streamed. You can disagree or change direction in your next message.
4. Choose **Annuler** to stop waiting. The submitted draft remains available for editing after request cleanup. A failed or cancelled exchange is not added to the context of later messages.
5. Choose **Nouvelle conversation** to discard the current conversation and draft. During generation, cancel first and wait for cleanup. **Quitter** or closing the window cancels an active request and discards the session.

There is no automatic opening message, background follow-up, introduction, notification or obligation to return. Requests begin only with **Envoyer**.

## What is sent and kept

Each send goes directly to **`http://127.0.0.1:11434/api/chat`**, bypassing HTTP proxy settings and curl configuration. The request contains Rook's fixed French persona instruction, the completed exchanges in this window, and the message you explicitly send. There are no tools, Library excerpts, filesystem browsing, credentials, remote connectors, automatic retries or provider fallback.

The app does not intentionally write a conversation, draft or session history to disk. A new window or a restart starts empty. No transcript is automatically archived to the Library, and there is no recovery after closing. Clearing or closing releases application-held text; this is **not secure memory erasure**. The Ollama daemon is a separate process: its logging/configuration, OS swap and crash dumps are outside this app's retention guarantee. A loopback address does not authenticate the listening service or establish how it is configured.

Cancellation terminates and reaps the local curl client before normal app shutdown completes. Disconnecting the client does **not** prove that Ollama immediately stops inference. This is not a real-time crisis service, arbitrary-text safety classifier, or guarantee that generated replies follow the persona instruction. Stop using a reply that is inappropriate or unhelpful.

## Trial limits and troubleshooting

- One active request per window; no concurrent Send while cancellation is being cleaned up.
- At most **8 completed exchanges**, **4,096 UTF-8 bytes per user message**, and **24 KiB for the serialized request**, including history and instructions. The context limit may be reached before exchange 8. Shorten the message or start a new conversation; history is never silently truncated.
- At most **512 generated tokens**, **16 KiB reply text** and **128 KiB captured response**. Long replies may end at the token limit.
- A **120-second total request deadline** and **5-second connection timeout**. First model loading may be slow. The app does not retry automatically.
- If unavailable, check the local Ollama service, `ollama list`, and `/usr/bin/curl`. There is no automatic remote fallback or model download.
- If context is too large, an unchanged retry will not help. Edit the draft or start again. On a request error the draft stays visible.

The initial model choice is intentionally fixed for this POC. Future optional ChatGPT/Luna and Claude Code/Haiku subscription connectors are requested, **not implemented or verified integrations**. They must be separately selected and approved; local mode never silently sends to them. A subscription is not assumed to include a paid API key or arbitrary API access.

## Give useful feedback, then pause

Use the app in your own time. Record feedback outside the trial state; there is no telemetry or built-in feedback/transcript store. Do not publish personal conversations merely to report a problem.

- What did you want to discuss? Did Rook's replies help, distract or misunderstand?
- Where did you hesitate, feel pushed, or want a different control?
- Would you reopen it without a task? What would bring you back?
- Did the waiting time, eight-exchange limit or loss of history prevent a useful trial?
- For a bug: record the version/commit, action, expected result and actual result. Use a short synthetic reproduction where possible.

Technical readiness and passing tests do not establish product usefulness. After this POC handoff, implementation pauses for the owner's independent trial; Workshop, notifications, the discovery graph and exhaustive remaining Community scenarios are deferred.

## Validation boundaries

The default Rust tests use synthetic requests and fake processes/loopback HTTP listeners; they do not call Ollama. Ignored GTK tests inject a fake engine and run one test per process. The normal-binary desktop check exercises entry, disclosure, unsent-draft discard and blank restart without calling a model:

```sh
cargo build --locked
python3 .github/scripts/run_desktop_tests.py tests/community_local.py --timeout 120
```

The runner needs a display, Python GI/AT-SPI and D-Bus tools; it isolates its accessibility bus/preferences but is not a filesystem or network sandbox. See [Community validation](community-validation.md) for existing regression checks. A separately opted-in local-model smoke test validates real transport and multi-turn completion, not the usefulness of the conversation or an immediate server-side stop guarantee:

```sh
CARNET_ECHO_LIVE_LOCAL=1 cargo test --locked --no-default-features --test community_local_live -- --ignored --exact real_local_model_completes_two_synthetic_turns --nocapture
```

This explicitly submits two synthetic turns to the fixed local model and prints only reply sizes and timings. In the 2026-12-12 local trial, both completed: about 29 seconds for the first reply and 1.7 seconds for the second. These are one machine's observations, not latency guarantees or owner acceptance.
