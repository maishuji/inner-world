# ADR 0007: Separate persona identity, model choice and permission to send

**Status:** Accepted design, 2026-12-20. Ollama and Codex Luna use the same conversation controls; selecting Luna warns once before that route is accepted.

## Context

The owner prefers Luna for some exchanges but also wants to chat offline and conserve subscription quota. The owner accepts a one-time warning when choosing Luna rather than a confirmation dialog for every message. A single model for the whole window cannot express these choices. Binding identity to a provider would split a conversation whenever the owner changed models.

Before this decision, normal sends and continuations used one window-wide Ollama selection. The owner reported success with an earlier standalone Codex test. That does not verify in-thread sends, continuations, quota cost or general account eligibility.

## Decision

**The persona owns its identity. The thread owns its history. The user chooses the model and sees a clear disclosure warning when selecting a remote provider.** These are independent decisions.

- A saved preference belongs to a stable persona ID, not a display name. It stores an Ollama model or the fixed `codexluna` route. Ollama is the initial default for personas without a preference.
- A temporary override belongs to one thread in the current session. It wins over the persona preference. Returning to that thread restores its override until cleared or the session ends. It never changes another thread, even with the same persona.
- Saving a preferred model is an explicit action. It clears the current thread’s override and updates all threads of that persona that inherit the preference. Other explicit overrides survive. Changing a preference never launches inference.
- Restoring a saved remote preference restores a selection, not permission to send automatically. Opening a conversation, switching models and restarting make no remote request. Choosing Luna in the picker displays a warning before applying the selection. Once chosen, explicit user-initiated sends and continuations dispatch without per-turn confirmation; the persistent picker notice identifies OpenAI, Internet disclosure and subscription quota. Selection alone never sends text.
- An unavailable choice stays visible as unavailable. Never substitute another model, raise effort, retry automatically or fall back to API billing. Preserve the draft and let the user choose another model or try again explicitly.

## Consequences

The local [conversation store](0005-community-memory.md) remains authoritative for completed turns, summaries and blocks. Model selection neither changes authorship nor moves, resets or shares memory. The same persona may sound different on different models. Saving a preference must not write the conversation snapshot or include credentials, prompts or consent grants.

A preference for a remote provider may require an explicit choice when offline. The warning makes the remote data flow visible; silent fallback would obscure where text went and which model replied. A single window-wide preference and persistent per-thread overrides were rejected because they make a temporary change affect unrelated or future conversations.

## Scope and follow-up

Use the same picker and thread lifecycle for Ollama and [Luna turns](../guides/community-local-poc.md#choose-luna). Codex requests `gpt-6-luna` at low effort. Claude Haiku is a future candidate, not an available route. This decision does not change Library suggestions, the scripted demo, proactive contact rights or cross-thread access. See the [routing contract and acceptance cases](../architecture/community-models.md) for implementation boundaries and open decisions.
