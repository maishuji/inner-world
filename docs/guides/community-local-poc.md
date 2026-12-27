# Try the local Community POC

This trial tests one question: **is a conversation with a clearly artificial, familiar persona worth opening and returning to?** It is a small interactive experiment, not the complete Community product. Unlike the [scripted demo](community-demo.md), both personas use local Ollama by default. Rook is calm and curious, with a fondness for daily rituals and logic puzzles. Kit is a playful creative partner who suggests ideas and alternatives. Neither is a real person or a professional adviser.

## Start a conversation

For the local walkthrough: a Linux graphical session, the [Rust/GTK build dependencies](../../README.md#installation), `/usr/bin/curl`, and a running local Ollama service with an installed GGUF chat model. **`qwen2.5:14b`** is the default when available. Check availability with `ollama list`. The app does not start the service or download models. Model installation and service administration remain outside the app.

From the repository root:

```sh
cargo run --locked -- --community-local
```

The repository also provides `make run` as a shortcut for the same POC entry. After `cargo build --locked`, you can launch the built binary directly:

```sh
./target/debug/carnet-echo --community-local
```

No directory argument is accepted. Launching without arguments still opens the Library; `--community-demo <directory>` still opens the persistent synthetic validation screen.

1. Read the short local-session notice. To start a blank thread, choose **Nouvelle conversation**. The French modal dialog **Avec qui souhaitez-vous discuter ?** previews the profiles. Choose **Avec Rook** or **Avec Kit** to start, or **Annuler** to close without creating a thread. Blocked contacts are disabled until you unblock them in **Paramètres**.
2. Write freely in **Votre message** and press **Enter** or choose **Envoyer**. Press **Shift+Enter** to add a line break. Uncheck **Envoyer avec Entrée** to make Enter insert a line break instead; the checkbox applies to the current window. For example: “J’aimerais trouver un petit rituel pour passer du travail au temps libre, sans en faire une nouvelle obligation.”
3. Your message appears immediately in the transcript with a waiting notice. The complete reply replaces the notice, with Markdown formatted without loading linked resources. The transcript scrolls to the start of the latest reply; if more text is below, **Voir la suite ↓** advances by roughly one page. The persona’s bubbles sit on the left and yours on the right. By default, the header identifies the contact without repeating names in each bubble. You can [show names](#appearance-and-accessibility) if you prefer. Text can be selected within each card, and your own messages are displayed as typed. The composer is temporarily read-only during generation; output is not streamed. You can disagree or change direction in your next message.
4. Choose **Annuler** to stop waiting. The submitted draft remains available for editing after request cleanup. If the request fails or is cancelled, the pending turn disappears from the transcript and returns to the composer as a draft. It is not added to the context of later messages.
5. Both active and archived lists show `name · thread ID` (for example, `Kit · 2`). Active threads and completed exchanges survive restart. Use **Archives** to read, restore, or permanently delete archived threads. Threads with unknown persona IDs are read-only.
6. Hover over the selected persona’s name for a preview. Use the information icon (**À propos de Rook** or **À propos de Kit**) to view or block that persona, or the gear icon (**Paramètres**) to unblock a listed persona. Blocking keeps history readable and cancels an affected pending reply; unblocking does not resend it.

Each thread is one-on-one. Rook and Kit never share messages, drafts or summaries across threads. There are no group chats, automatic introductions, opening messages, background follow-ups, notifications or obligations to return. Generation requires an explicit send, continuation or [Web question](#ask-a-web-question).

## Reply length and continuation

For Ollama, under **Paramètres → Longueur maximale des réponses**, choose **Courte** (512 tokens), **Normale** (1,024), **Détaillée** (2,048) or **Étendue** (4,096). Each window starts at **Détaillée**. The choice lasts only for that session and sets a maximum per generation, not a target. Reserving more tokens for a reply leaves less room for conversation history. Each summary has its own **512-token** limit regardless of this setting.

If Ollama reports a length stop (`done_reason: length`), the app marks the saved reply as interrupted. **Voir la suite ↓** only scrolls. To generate more text, choose **Continuer la réponse** on the latest reply in the active thread. Older replies and truncated Web answers cannot be continued, even if marked. The latest reply must still be outside the saved summary and below the size cap.

Each click asks the **currently selected model** (which may differ from the original one) to resume. It receives the original question, as much of the end of the reply as fits, and a continuation instruction, not earlier exchanges, the thread summary or your draft. A successful continuation extends the same reply without adding a user turn. If it stops at the token limit again, you can explicitly continue again. Nothing continues automatically.

Your unsent draft stays in the composer. **Annuler** or a failed continuation leaves both the draft and the previously saved reply intact. The original reply and all extensions together must fit in **16 KiB of UTF-8 text**. For Ollama near that cap, the app reduces the continuation budget using an estimate of three bytes per token, down to **Courte**. If the extension still exceeds the cap, it is not saved. With fewer than 512 bytes left, the button is hidden. Ask for the rest in a new message instead.

## Choose Luna

Luna requires Internet access, the [pinned Codex CLI and Bubblewrap setup](library-usage.md#optional-codex-suggestions), a compatible file-backed ChatGPT login and access to `gpt-6-luna`. Ordinary messages and continuations cannot start a web search.

Open the model picker in an active, unblocked thread and select **Codex · Luna · Distant**. A one-time warning explains that messages and recent conversation context may be sent to OpenAI over the Internet and consume ChatGPT subscription quota. Choosing Luna itself sends nothing. After acknowledging the warning, **Envoyer** and **Continuer la réponse** dispatch directly, without a confirmation dialog on each turn. The picker continues to show the provider and disclosure reminder while Luna is selected. Restoring a saved preference does not reopen the warning or contact the provider. Check the active model before sending.

A normal message can include the persona instructions, your new message, and up to three recent complete exchanges from this thread, including locally generated text. Continuation includes the original question and interrupted answer tail. Neither includes saved summaries, other threads or Library notes. The exact application input is bounded and generated locally; Codex or OpenAI may apply additional instructions or metadata not displayed by the app. A successful response is saved in the originating thread, and a continuation extends the prior response.

Luna uses low reasoning effort and requests at most 120 words; the Ollama reply-length control does not apply. If a request fails, check your login, connection, quota and model access. Choose Ollama to work offline. There is no automatic retry, model substitution or API-key fallback. Cancelling an in-flight request cannot retract data already sent or recover quota. Local deletion does not erase provider-side records. The owner previously reported success with the standalone Luna test; no live in-thread request has been verified.

## Integrated Web search

The current source includes integrated Web search (P5b). If your previous installation shows **Rechercher sur le Web** but has no **Paramètres → Recherche Internet**, follow the [earlier port-based workflow](#ask-a-web-question).

Open **Inner World** as usual. Search needs no second launcher, startup connection or environment variable. In **Paramètres → Recherche Internet**, check the saved mode, provider and service status. **SearXNG** is a local intermediary that forwards the question to external search engines. It is not your persona or the model that writes the answer.

| Mode | How to use it |
| --- | --- |
| **Manuel** (default) | Choose **Web** to search the visible draft as written. If you send a recognized French search request, **Rechercher sur Internet ?** appears inline. Choose **Web**, **Envoyer sans recherche**, or cancel. |
| **Assisté** (opt-in) | As you type a recognized request, the app removes only the request prefix in a separate editable preview. Review the exact public question. Send or Enter focuses the suggestion; only **Web** confirms. You can still send normally or cancel. |
| **Désactivé** (Off) | No searches or service tests. **Web** opens settings. A recognized request still pauses before inference and offers ordinary send. Turning search back on submits nothing. |

Ordinary messages need no confirmation. Enter in the composer never confirms a search. Press Escape to dismiss a suggestion. Changing the draft, thread, model route or mode clears the suggestion.

**Use public text only** (maximum 1,024 UTF-8 bytes). Check the displayed question and model before choosing **Web**. Only the question goes to external engines. Ollama processes the question and snippets locally; Luna sends them with persona instructions to OpenAI and uses ChatGPT quota. Neither Web route includes thread history. Ordinary sends may include history, even with Web off and Luna selected.

Follow preparation, search, usable result count and answer generation. Inspect links separately from the answer. Cancellation cannot recall a sent query. Failure or cancellation preserves the original draft. After retrieval, cancelling keeps links only in this thread until you edit the draft, switch threads or send again. No partial exchange is saved. Success saves the submitted question (including preview edits), answer and references. Later turns may reuse the question and answer, not the reference list or raw snippets.

### Prepare the local service

For the standard Debian launcher, have an administrator install Docker (`docker.io`), start its daemon and verify authorized access to `/usr/bin/docker` and `/var/run/docker.sock`. Docker socket access is highly privileged. Do not run Inner World as root. With approval, download the exact [service image](../../src/community_local/web/service.rs) once into that daemon’s cache:

```sh
docker pull searxng/searxng@sha256:56b2e6d3c3d1ba7dc91d85404a84fadf9138e7ccb88bdd55571f2840390354e6
```

This explicit download contacts the registry. The app never pulls images or grants privileges. Each test or search starts a temporary loopback-only container and cleans it up afterward. Alternatively, set `CARNET_ECHO_SEARXNG_PORT` to the port of a trusted JSON-enabled SearXNG on `127.0.0.1`. This bypasses Docker and leaves the existing service running.

On both managed and explicitly configured ports, the app checks local health and JSON support with an empty query before sending your question. These checks show readiness, not service identity or Internet access. Use only a port you trust.

Choose **Tester le service local** to run just those checks. The test sends no draft and calls no model. If unavailable, open settings from the error, check Docker, daemon access and the exact cached image, or correct the configured port and JSON support. Retry explicitly with the test or **Web**. Empty results skip inference. Local chat remains available with a working offline model.

## Ask a Web question

**Earlier port-only builds:** Web is unavailable until configured. **Use only public questions.** Even with local Ollama, SearXNG may forward one query to several external search engines. Cancellation cannot retract it.

1. Run a trusted SearXNG instance on `127.0.0.1:8080`. In its `settings.yml`, add `json` to the existing `search.formats` list (for example, `formats: [html, json]` under `search:`). Restart SearXNG after changing the settings. The app does not start it.
2. From the source checkout matching that earlier build, launch Community:

   ```sh
   CARNET_ECHO_SEARXNG_PORT=8080 cargo run --locked -- --community-local
   ```

3. [Choose a model](#choose-a-model). Type a self-contained question of at most **1,024 UTF-8 bytes**, then choose **Rechercher sur le Web**. Starting the app, selecting a model, **Envoyer**, Enter and continuation never trigger a search.

Only the question goes to SearXNG, not history, summaries, persona instructions or Library notes. If retrieval fails or yields no usable snippets, the app keeps your draft and skips inference. Otherwise the selected model receives persona instructions, the question and snippets without thread history. [Luna](#choose-luna) sends that prompt to OpenAI and may consume subscription quota.

Expand **Recherche Web** to inspect up to five HTTPS references. Snippets are untrusted and may contain misleading instructions. Neither the links nor the answer prove a claim. Check the original sources yourself.

The thread saves the question, answer and references, not the snippets themselves. Text the model repeats in its answer can persist and enter later conversation context; the separate reference list cannot. A truncated Web answer cannot be continued. Ask a new Web question to search again.

**Before downgrading:** keep a backup from before your first saved Web exchange. Older builds cannot read snapshots with Web entries. See [live adapter checks and their limits](../architecture/community-models.md#one-shot-web-search) for what was tested with each model.

## Appearance and accessibility

In live Community, open the gear menu **Paramètres → Apparence**. Changes apply directly to the transcript in this window. There is no separate preview or cancel step. **Retour aux paramètres** returns to the main settings. **Fermer** stays below the scrolling controls. You can also press Escape, click the gear again or click in the conversation. Appearance changes save automatically on this device and return the next time you open Community. Arrows mark navigation, bold captions identify fields and a downward arrow opens a list of choices. Neither the theme name nor its selector appears in the conversation title bar, header or transcript. The Library and scripted demo still use a title-bar selector.

- **Thème:** choose **Système** (default, follows GTK), **Sombre** or **Cerise**. Native window controls and dialogs keep their system styling.
- **Afficher les noms dans les bulles:** check this to show **Vous** and the contact’s name on individual turns. An unknown persona stays visibly labeled **Persona indisponible**.
- **Couleur de vos bulles:** choose **Selon le thème** (default), **Bleu**, **Vert**, **Violet**, **Ambre** or **Rose**. This changes your bubbles, not the persona’s. Choose **Selon le thème** to undo the override.
- **Couleur des bulles de Rook** and **Couleur des bulles de Kit:** choose from the same colors independently. For example, set Rook to **Vert** and Kit to **Violet**. Each choice applies to existing and new messages in all threads with that contact in this window. Select **Selon le thème** to reset just that contact.
- **Retrait de vos bulles (px):** move your bubbles inward from the right edge by 0–96 logical pixels (default 24). Set it to 0 for the previous alignment. This does not move persona bubbles or change the padding inside messages.
- **Marges intérieures (px):** set **Gauche** and **Droite** independently from **4 to 40 logical pixels** (default **14** each). These are the spaces inside both speakers’ bubbles, including around notices and actions such as **Continuer la réponse**. They do not move the conversation or change the outer gutter. **Rétablir les marges** resets only these two values to 14.

If the app detects high contrast or cannot safely tint the native palette, it keeps native colors and shows names even with the box unchecked. The name and bubble color controls are disabled during this fallback. See the [bubble requirements and pending walkthrough](../prd/community-bubbles.md#how-to-decide-whether-it-works) for checks that still need human review.

To resize text when moving the Community window between displays, hold **Ctrl** and scroll up or down, or press **Ctrl++** or **Ctrl+−**. **Ctrl+=** and the numeric keypad also work. Choose **Paramètres → Taille du texte** to see the percentage and adjust it in 10% steps from 70% to 200%. Press **Ctrl+0** or use the reset button for 100%. Zoom is relative to the desktop font, applies only to this Community window and resets when you reopen it. Normal scrolling and system settings are unchanged. The Debian package uses GTK 4.8’s scroll units to distinguish touchpad pixels from wheel steps. With GTK 4.8 or newer you can also build from source with `cargo run --locked --features gtk48 -- --community-local` for the same behavior.

Both custom palettes preserve native controls, keyboard navigation and the desktop font setting. They use a visible focus outline and a leading bar for selected list rows, so selection is not conveyed by hue alone. Palette tests target at least 7:1 for the defined text pairs and 3:1 for the tested focus and control-border pairs, based on the [W3C contrast guidance](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) and [visible-focus guidance](https://www.w3.org/WAI/WCAG22/Understanding/focus-visible.html). GTK applies the styles via a scoped [CSS provider](https://docs.gtk.org/gtk4/class.CssProvider.html); the app does not change desktop preferences. These checks are not a full accessibility audit.

## Choose a model

In an active, unblocked thread, open the model picker beside the persona’s name. The panel identifies the current choice as **Par défaut**, **Préféré** or **Cette conversation**. Select **Actualiser les modèles** to query the local Ollama inventory. Opening the panel does not contact a provider. Before a refresh, the list contains the initial local default and saved Ollama choices, not a verified inventory.

1. Select a row to change the model for sends, Web answers and continuations in this thread only. Switching away and back retains that choice until you close Community.
2. To keep it for future sessions and other threads with the same persona, choose **Définir comme modèle préféré de Rook** (or **Kit**). This clears the current override, not overrides in other threads.
3. Choose **Utiliser le modèle préféré** to discard a temporary choice. With no saved preference this restores `qwen2.5:14b`.

For example, set Rook’s preferred model to Qwen 3, then select Qwen 2.5 temporarily in one Rook thread. Other Rook threads still inherit Qwen 3. Kit is unaffected. No change sends a message or clears the draft. The same preference and override rules apply to [Codex Luna](#choose-luna).

For Ollama, if the refreshed list lacks your selection, **Indisponible** keeps its name visible. Refresh again or select another model, then send explicitly. The app does not download, substitute or automatically retry a model. You cannot switch models during generation. Close the picker with **Fermer**, Escape or the header button.

The app lists installed GGUF candidates only on explicit refresh and checks local GGUF text-generation capability before each inference. The required context window is **12,288 tokens**. The app rejects models advertising a smaller window, even for **Courte**. If the model does not advertise a context size, the requested window is not proof of capacity. The app excludes cloud tags and metadata that indicates a remote model. This check trusts the local Ollama daemon; do not map local model names to remote aliases. Loopback and the metadata check do not enforce offline inference: the daemon can resolve a model name again when chat starts. For offline use, [disable Ollama cloud features](https://docs.ollama.com/faq#how-do-i-disable-ollama-cloud-features) on the daemon and use a trusted local configuration.

## What is sent and kept

For Ollama, model inventory (`/api/tags`) and inspection (`/api/show`) send no conversation text. Chat goes directly to **`http://127.0.0.1:11434/api/chat`**, bypassing HTTP proxy settings and curl configuration. An ordinary reply request contains the selected persona’s French instructions, the model name, a bounded context from the active thread, and the message you explicitly send. The Ollama path has no tools, Library excerpts, filesystem browsing, credentials, remote connectors, automatic retries or provider fallback.

### How long conversations work

On Ollama, **Envoyer** reserves space for the new message and response, then selects the most recent complete exchanges that fit. When necessary, the same local model first summarizes a contiguous block of earlier exchanges, incorporating the previous summary if available. The pending message is not part of that summary. This usually adds one inference; a single oversized exchange can take up to four summary calls. **Annuler** cancels the send, including compaction. Opening a thread or inspecting memory never starts inference.

**Mémoire du fil** appears beside **Votre message** once a summary is saved. It shows the original exchange range and the generated text. Check the original transcript for exact details: summaries can be inaccurate, and later summaries can lose information. The status after sending reports when prior exchanges were omitted from the reply context. If summarization fails, the app can still reply with a smaller context, keeping the previous saved summary. The newest complete exchange takes priority over a summary when only one fits. No other thread is searched.

A successful send saves the new exchange and any updated summary together. Original messages remain readable; deleting the thread or resetting Community also removes its summary from the active store. Older snapshots without summaries or length-limit markers still open. Unmarked replies are treated as complete, so they cannot be continued. Older builds that reject unknown fields may not open snapshots containing summaries or markers; back up the store before trying this build if you need to downgrade.

### Local storage

Saved model choices live in `carnet-echo/community/models.json` under the desktop user-data directory, separately from messages and appearance. Resetting the world clears thread overrides but keeps persona preferences. If this file is unreadable, the app leaves it untouched and requires a manual temporary choice. See [model routing](../architecture/community-models.md).

Community keeps appearance settings in a private `carnet-echo/community/appearance.json` file under the desktop user-data directory. It contains the theme, your color, each persona’s color, the names toggle, the outgoing offset and both inner margins. It does not contain messages, drafts, zoom or model selection. An unreadable preferences file is left intact: the Appearance page warns you and changes remain temporary. If a save fails, the page also reports it.

Live Community saves threads, summaries, archives and persona blocks in `carnet-echo/community/world.json` under the desktop user-data directory (normally `$XDG_DATA_HOME`, or `~/.local/share`). Drafts and pending replies are not saved. Only one writable Community instance can open this store. An unreadable store is not replaced with an empty one.

**Paramètres → Débogage → Réinitialiser le monde…** clears the live Community store and its in-memory drafts after confirmation. It does not touch Library metadata, source Markdown, demo fixtures or installed Ollama models. Permanent deletion and reset offer no in-app recovery and are not secure disk erasure. Daemon logs, external backups, swap and crash dumps are outside this guarantee.

Cancellation terminates and reaps the local curl client before normal app shutdown completes. Disconnecting the client does **not** prove that Ollama immediately stops inference. This is not a real-time crisis service, arbitrary-text safety classifier, or guarantee that generated replies follow the persona instruction. Stop using a reply that is inappropriate or unhelpful.

## Trial limits and troubleshooting

- One active request per window; no concurrent Send while cancellation is being cleaned up.
- Storage: up to **256 threads**, **256 completed exchanges per thread** and a shared **4 MiB** snapshot ceiling. The shared storage budget can fill earlier. Summarizing does not free storage.
- Each user message is limited to **4,096 UTF-8 bytes**, each summary to **3,072 bytes**, and each serialized Ollama request to **24 KiB** including instructions. The app requests a 12,288-token context from Ollama and conservatively estimates prompt cost from UTF-8 bytes and message overhead. This is not exact tokenization or a guarantee of available model capacity.
- The [reply length setting](#reply-length-and-continuation) limits each Ollama generation. The combined reply is limited to **16 KiB** and each captured Ollama response to **128 KiB**.
- Ollama has a **600-second deadline per inference** (a send with compaction can take longer) and **5-second connection timeout**. First model loading may be slow. The app does not retry automatically.
- If unavailable, check the local Ollama service, `ollama list`, and `/usr/bin/curl`. There is no automatic remote fallback or model download.
- If context is too large, an unchanged retry will not help. Edit the draft or start again. On a request error the draft stays visible.

For [Luna](#choose-luna), the Codex process has a 60-second deadline. Claude Haiku is not available.

## Give useful feedback, then pause

Use the app in your own time. Record feedback outside the trial state; there is no telemetry or built-in feedback submission. Transcripts are saved locally; explicit Luna sends also disclose the bounded same-thread prompt to OpenAI. Do not publish personal conversations merely to report a problem.

- What did you want to discuss? Which persona did you choose? Did the replies help, distract or misunderstand?
- Where did you hesitate, feel pushed, or want a different control?
- Would you reopen it without a task? What would bring you back?
- Did compaction delay replies or lose details? Compare the saved summary with the original exchanges.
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

To test compaction and exact recall with an already installed local model, run this separately for each chosen model. This sends a synthetic 49-exchange history in bounded requests and asks for a decision from the first exchange. It does not read saved conversations. Success on one fixture is not a general recall guarantee.

```sh
CARNET_ECHO_LIVE_LOCAL=1 CARNET_ECHO_TEST_LOCAL_MODEL=qwen2.5:14b cargo test --locked --no-default-features --test community_local_live -- --ignored --exact real_local_model_recalls_a_synthetic_decision_after_compaction --nocapture
```
