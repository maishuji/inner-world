# ADR 0008: Use one short-lived ACP client for ordinary Community turns

**Status: Proposed · 2027-01-02.** [Pilot requirements](../prd/acp-model-connections.md) · [Provider boundary](0009-acp-provider-boundary.md)

## Context

Community owns persona identity and local history. A second persistent transcript inside a coding agent could reintroduce deleted or unrelated context. A local ACP process is not necessarily local inference. The accepted [model selection decision](0007-persona-model-selection.md) continues to govern existing routes.

## Considered options

- Keep only direct integrations: simplest today, but each new connection needs its own message and cancellation code.
- Keep an ACP session per thread: lower setup latency, but duplicated conversation state, ambiguous reset and retained process privileges.
- Use one shared protocol implementation with one fresh connection per turn. Pay setup costs to keep the application in control of the prompt and lifetime.

## Decision

Prototype the third option outside GTK. Keep direct Luna separate. A future temporary thread override holds a reviewed profile ID and exact model, not an executable, credentials or provider session. Do not serialize it into version 1 preferences. On restart use the unchanged saved choice. While running, an unavailable override stays unavailable until explicitly changed.

Use the stable [ACP v1 initialization](https://agentclientprotocol.com/protocol/initialization) and [stdio framing](https://agentclientprotocol.com/protocol/transports) subset. Start with the existing Serde dependencies and recorded frames to characterize the contract. The [Rust SDK](https://crates.io/crates/agent-client-protocol) is an alternative for actual asynchronous process I/O. Evaluate its resource limits, cancellation, dependency tree and Rust 1.89 build before adding it. Do not implement the whole standard in parallel.

1. After an explicit send, bind request generation, persona, thread, profile and model. Build one bounded prompt using the remote limits in [Community routing](../architecture/community-models.md). Recheck cancellation and eligibility immediately before disclosure and before committing.
2. Initialize with no optional client capabilities. Reject unsupported versions. Create a [fresh session](https://agentclientprotocol.com/protocol/session-setup) in an empty absolute sandbox directory with no MCP servers. Never load or resume. Confirm a unique active model using [session configuration](https://agentclientprotocol.com/protocol/session-config-options). For the first subset, require the reviewed default to match exactly rather than changing it automatically.
3. Send one text block. Accept assistant text only from that session during the [prompt turn](https://agentclientprotocol.com/protocol/prompt-turn). Discard thought content. Reject unexpected requests, tools, unsupported events and configuration changes. Require the matching successful end of turn and a nonblank reply of at most 4,096 UTF-8 bytes. Never show raw protocol errors.
4. On cancellation invalidate the result immediately. Notify the active session, then close and reap on a deadline even if ignored. Apply byte, frame count, startup, idle and total limits outside GTK. No partial transcript, retry or provider substitution. Follow [local commit rules](0005-community-memory.md).

## Consequences

The initial offline codec is deliberately narrower than ACP. A conforming agent may emit additional events or omit model configuration; that profile remains incompatible until reviewed. Model metadata is not proof of account, actual billing or sandboxing. Fresh sessions do not prevent the agent or provider from retaining data.

Use synthetic transcripts to test request order, exact selection, malformed frames, Unicode boundaries, cross-session output and cancellation. Before a live route, separately test process deadlines, host containment, cancellation races, worker integration and the picker through the normal launcher. Revisit only with evidence that setup latency or interoperability warrants a broader contract.
