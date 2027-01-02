# Documentation

## User guides

- [Integrated Web search](guides/community-local-poc.md#integrated-web-search) — approved modes, setup and privacy; [service lifecycle](architecture/community-models.md#integrated-search-lifecycle) and [acceptance walkthrough](guides/community-validation.md#integrated-web-acceptance).

- [Try the local Community POC](guides/community-local-poc.md) — [model selection](guides/community-local-poc.md#choose-a-model), [Luna selection and disclosure](guides/community-local-poc.md#choose-luna), [appearance settings](guides/community-local-poc.md#appearance-and-accessibility), saved threads, limits and owner feedback.
- [Use the Library](guides/library-usage.md) — browse and search local Markdown, manage accepted themes, and understand optional Codex suggestions.
- [Try the Community demo](guides/community-demo.md) — launch the disposable synthetic screen and understand its explicit controls and limits.
- [Retrieval walkthrough](guides/retrieval-walkthrough.md) — compare plain text against approved themes after restart.
- [Community validation and owner walkthrough](guides/community-validation.md) — normal-binary desktop checks, observed evidence, limitations and remaining human acceptance.

## Product requirements

- [ACP model connections](prd/acp-model-connections.md) — proposed subscription pilot, disclosure and acceptance checks.
- [POC: find a previous discussion](prd/poc.md) — experiment and acceptance scenario.
- [Library and themes](prd/library-and-themes.md) — proposed topic search, chronology and statistics.
- [Inner World community](prd/community.md) — requirements and synthetic implementation checkpoints for threads, introductions, consent and block rules.
- [Community memory](prd/community-memory.md) — restart, archive, block and reset acceptance criteria.
- [Community conversation bubbles](prd/community-bubbles.md) — compact default, optional names, adjustable inner margins and pending human checks.
- [Debian desktop invitations](prd/desktop-invitations.md) — proposed opt-in delivery and actual-login acceptance checks.
- [Session notes and continuation](prd/session-continuation.md) — proposed in-app workshop, approved excerpts and linked follow-ups.
- [Discovery graph](prd/discovery-graph.md) — proposed evidence, metrics and comparison fixtures.

## Architecture and decisions

- [Shared ACP client](adr/0008-acp-client.md) and [provider qualification](adr/0009-acp-provider-boundary.md) — proposed protocol and isolation boundaries.
- [Architecture and decisions](architecture/poc.md) — Library implementation, restrictions, validation evidence and ADR index.
- [Community model routing](architecture/community-models.md) — Ollama and Codex Luna routes, selection rules, disclosure and acceptance tests.
- [Persona model selection](adr/0007-persona-model-selection.md) — accepted design for persistent persona preferences, temporary thread overrides and the warning when selecting Luna.
- [Community bubble styling](adr/0006-community-bubbles.md) — accepted design for attribution and settings placement, implementation notes and deferred choices.
- [Local Community storage](adr/0005-community-memory.md) — snapshot, single-writer lock and pending-reply boundaries.
- [Developing community slices](adr/0004-community-slices.md) — component boundaries, TDD, BDD and model-driven engineering tradeoffs.
