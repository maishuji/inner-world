# ADR 0002: Use optional, subscription-backed suggestions with human review

Status: Accepted for the POC.

## Context

The owner wants to trigger categorization in the GUI without a separate API bill. Copy-and-paste would not test that interaction. A standalone Codex CLI experiment succeeded with ChatGPT sign-in; borrowing a Zed session is unnecessary.

## Decision

Use the official local CLI as the POC adapter. Only submit user-approved text through ChatGPT authentication. If subscription access is unavailable, stop: never fall back to API-key billing. Show candidates in the GUI and persist only the labels the owner explicitly accepts, including edits.

## Consequences

Browsing remains independent of network and CLI availability. Inference is remote, subject to account limits, and not an offline feature. The app must communicate disclosure, cancellation and errors. A local GPU provider may later implement the same review workflow; it is not an implicit fallback.
