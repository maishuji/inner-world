# Community model selection and routing

[ADR 0007](../adr/0007-persona-model-selection.md) records the accepted design. This page separates the current implementation from the target behavior. For instructions that work today, see the [Community guide](../guides/community-local-poc.md).

## Current implementation

The [model picker](../../src/community_local_ui/model_picker.rs) and [router](../../src/community_local/routing.rs) represent Ollama and Codex Luna as regular thread choices. [UI integration](../../src/community_local_ui.rs) uses the normal worker and thread store; the in-thread route has not been verified live. [Persona profiles](../../src/community_local/profile.rs) supply the voice independently of the model.

The [local context builder](../../src/community_local/context.rs) can make additional summarization calls. The [Codex adapter](../../src/codex.rs) bypasses it. `CodexTurn` builds one immutable prompt of at most 16,384 UTF-8 bytes, including persona instructions and a request for at most 120 words. It never includes a saved summary.

- Ordinary send: include the current message and the newest contiguous suffix of up to three complete exchanges, with at most 8,192 bytes of prior message content. Stop at the first pair that does not fit.
- Continuation: include the original question and up to the last 8,192 bytes of the interrupted reply, starting at a UTF-8 boundary. Join the extension locally.

Choosing Luna displays a one-time warning before the route is selected. It explains Internet disclosure and subscription quota; selection itself dispatches nothing. The persistent picker detail reminds the owner that each send can disclose current and recent thread text. There is no per-turn modal. The adapter passes its locally constructed bounded prompt to ephemeral Codex with ChatGPT authentication, OpenAI model `gpt-6-luna` and `low` effort. It allows 60 seconds and rejects empty, NUL-containing or over-4,096-byte replies. The [filesystem boundary](../../src/isolation.rs) is not a network filter.

## Integrated search lifecycle

The current source integrates P5b into the normal Inner World launcher, extending the [earlier one-shot retrieval workflow](#one-shot-web-search). This does not establish which version is installed. The [mode guide](../guides/community-local-poc.md#integrated-web-search) describes the user decisions.

1. Restore the mode locally. Starting the app does not contact search services or Docker. Recognize French intent locally before ordinary inference, without history or a remote classifier. Bind previews to draft, thread, mode and model route. Only explicit Web confirmation dispatches the displayed question. Off also blocks probes.
2. For a test or confirmed search, the [service adapter](../../src/community_local/web/service.rs) uses an explicit loopback port without Docker, or creates a private container from the cached digest on a dynamically assigned `127.0.0.1` port. Never pull, elevate, expose a public listener or fall back from a broken configuration. On both port paths, [retrieval](../../src/community_local/web.rs) checks `/healthz` and posts an empty query (`format=json&q=`) to `/search` before disclosing the question. Failure or cancellation during either check prevents disclosure. These checks establish readiness, not service identity. A service test stops after the checks.
3. Clean up only the operation’s own container on success, error or cancellation, before synthesis. Surface unconfirmed cleanup. Keep actionable French recovery guidance in settings and raw diagnostics out of the composer. Never retry automatically or switch providers.
4. Render references independently of generation. Reject stale replies and commit only a completed exchange with the confirmed question. Cancellation after retrieval leaves thread-local links only until the draft or thread changes or another send starts. The original draft survives failed and cancelled operations.

## One-shot web search

At `d17ad82`, retrieval is independent of inference. Codex tools and native Web search stay disabled. [Configuring a trusted local SearXNG instance](../guides/community-local-poc.md#ask-a-web-question) enables the Web action, not automatic searches.

1. Only **Rechercher sur le Web** starts [retrieval](../../src/community_local/web.rs). The app posts the public question (at most 1,024 UTF-8 bytes) as `q` with `format=json` to `http://127.0.0.1:<port>/search`. No thread context goes to search. One POST can fan out to multiple external engines.
2. Limit retrieval to 15 seconds and 256 KiB. Accept up to five distinct eligible HTTPS URLs with nonempty snippets, each capped at 500 characters within the prompt budget. The app does not fetch the pages. Failure or no usable results stops the turn before inference.
3. Send the question and JSON-encoded snippets with persona instructions to the user-selected Ollama model or Luna, without history or summaries. Luna discloses this prompt to OpenAI. Instructions to ignore untrusted snippet content cannot prevent all prompt injection. References do not prove the answer.
4. [Save the exchange and URLs](../adr/0005-community-memory.md), not the retrieval prompt. Model prose may reproduce snippets. A truncated Web answer cannot be continued because the retrieval context is not retained.

**Decision:** Keep snippet retrieval independent of the model. Do not retry with another provider or open pages automatically. Three earlier native Luna trials did not establish a usable search; their cause remains unknown.

**Live adapter checks (2026-12-22, `a876636`):** Kit was asked for the latest stable Rust version and release date, once per route, without history. Both searches returned five references. Both models identified 1.100.1 from a releases.rs snippet and explicitly withheld the missing date. The [official release notes](https://doc.rust-lang.org/stable/releases.html) independently confirmed 1.100.1 on 2026-11-27. A link to those notes was returned, but its snippet did not include the date.

| Selected model | SearXNG | Generation |
| --- | ---: | ---: |
| Ollama `qwen2.5:14b` | 2.21 s | 15.22 s |
| Codex `gpt-6-luna`, low effort | 1.38 s | 11.90 s |

These are single observations with different snippets, not a benchmark. The live checks exercised retrieval and inference, not GTK or persistence. Separate GTK tests used local fixtures.

## Picker contract: choose a model without changing the contact

The header shows the effective provider and model with a text distinction between **Local** and **Distant**, including an accessible label. Keep model information out of message bubbles. Group local and remote choices in the same picker. Show whether the active choice is inherited or temporary. Do not query a remote provider just to display this menu.

| Owner action | Effect |
| --- | --- |
| Select an Ollama or Luna row | Set an in-memory override for the active thread only. |
| Choose **Définir comme modèle préféré de Rook** | Save the selection for `rook`. Clear the active override only after a successful save. Use the actual persona name in the UI. |
| Choose **Utiliser le modèle préféré** | Clear this thread’s override without modifying the saved preference. |
| Switch threads | Resolve the destination thread independently. Keep drafts and overrides keyed by thread ID. |
| Restart | Discard overrides. Restore saved preferences, without connecting to a provider. |

**Example:** Rook prefers Luna and Kit prefers local Qwen. Offline, the owner selects Qwen temporarily in Rook A. Rook B still shows Luna, even if unavailable. Kit is unchanged. Clearing the override or restarting restores Luna in A. The initial Luna selection displays a warning; subsequent sends dispatch without a per-turn confirmation.

## State and responsibilities

| Owner | State and boundary |
| --- | --- |
| Community store | Stable thread and persona IDs, turns, summaries, archive state and blocks. Never derive identity from the model. |
| Preference store | One validated route per persona ID. No secrets, text, provider session IDs or approvals. A failed save must leave the prior preference intact. |
| Session | Temporary choices by thread ID, drafts and pending requests. Drop overrides on thread deletion, world reset or session end. Never reuse an override for a new thread. |
| Resolver | Pure lookup: thread override → persona preference → initial local default. Advance only when a value is absent, **not** when invalid or unavailable. Unknown personas stay read-only. |
| Provider adapter | Enforce the selected model and effort. Report failures without deciding what to try next. |

`community/models.json` is a private, atomically replaced sidecar under the existing writer lock, bounded to 8 KiB. Version 1 stores `personas` keyed by stable ID, with either `{"provider":"ollama","model":"qwen2.5:14b"}` (example) or `{"provider":"codexluna"}`. Luna’s model and effort are fixed by the adapter, not stored fields. It is created only on explicit save. The absence of this file requires no migration and preserves the initial local default. Invalid settings disable inheritance and saving, not reading history or manually choosing a local model. A world reset keeps saved settings but drops temporary overrides. An inventory refresh updates availability, never preferences.

## Contract for one explicit turn

1. Check that the thread is writable, the persona is known and unblocked, and no generation is pending. Resolve the choice once. Bind the operation to the thread, persona, model, effort and request generation. Do not retarget work in flight.
2. **Local:** use the explicitly selected Ollama model after normal capability checks. Keep local requests usable without a subscription or Internet access when the local model is installed and the daemon is configured for offline use.
3. **Remote:** build a bounded prompt locally. Persona instructions, the new message and recent same-thread text may leave the device on each send. Exclude other threads, Library data and unrelated drafts. The user sees the persistent provider/quota reminder and acknowledges a warning when choosing Luna; no per-turn prompt or approval token is retained. The app must not imply that Codex/provider-added metadata is included in its local disclosure notice.
4. Recheck thread eligibility, identity and cancellation immediately before dispatch. No automatic remote compaction, background generation or retries. Disable unsupported operations rather than switching engines. A Luna continuation is a new remote request and includes the original question and interrupted-answer tail.
5. On completion, recheck request identity, thread eligibility and cancellation. Commit a valid reply to the originating local thread under [ADR 0005](../adr/0005-community-memory.md). Discard stale results. A cancelled request may already have reached the provider and consumed quota.

If offline, out of quota, signed out, missing a model or unable to reach Ollama, keep the draft and offer **Choisir un modèle**. Do not resend after selection. Distinguish a known provider error from an unknown failure; show reset times only when supplied. Count application attempts separately from provider usage. Low effort and short replies are not billing guarantees.

## Delivery and acceptance

Use synthetic threads, a recording adapter and fake CLI processes before any separately authorized live test.

| Gate | Required evidence |
| --- | --- |
| Local selection | Two Rook threads and one Kit thread demonstrate inheritance, overrides, explicit save, failed save, unavailable model and restart. Selection alone leaves the conversation snapshot byte-identical. |
| Disclosure | Opening, switching and acknowledging the Luna-selection warning produce zero calls. Each explicit send dispatches one bounded payload with no foreign-thread markers. The persistent notice names provider, Internet and quota effects. |
| Failure and cancellation | Simulate offline, expired login, exhausted quota, timeout, cancellation and late replies after block/reset. No alternate provider call, duplicate turn or draft loss on recoverable failure. |
| Continuity | Switch local → remote → local in one thread. Identity, history and blocks survive. Verify direct dispatch of an eligible continuation and an in-place extension. |

GTK tests with injected replies cover warning-on-selection, two consecutive sends without duplicating the current question and in-place continuation. Desktop tests verify that a restored Luna preference shows the persistent notice without opening a per-turn prompt. These checks do not exercise live provider failures.

Live account eligibility, quota consumption and provider retention remain unverified. Claude is not connected.
