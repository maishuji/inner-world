# ADR 0009: Qualify subscription access and isolation per ACP profile

**Status: Proposed · 2027-01-02.** [Pilot requirements](../prd/acp-model-connections.md) · [Shared client](0008-acp-client.md)

## Context

An ACP agent is a program that can act independently of the client. A provider can support sign-in yet disallow a particular integration or charge beyond a subscription. Neither a successful handshake nor the existing direct Luna route answers these questions.

## Considered options

- Accept any local command: broad compatibility, but no stable execution, disclosure or billing contract.
- Rely on read-only mode and refuse ACP permissions: this restricts client services, not actions taken directly by the process.
- Admit only reviewed profiles with independent process restrictions. Leave all others unavailable, even when technically compatible.

## Decision

Use the third option. Ship no active profile until all of these conditions are met:

1. **Rights and cost.** Record the permitted use, adapter and runtime versions, provider, account class, sign-in method, model, effort, service tier, quota, overage controls and retention. Require external sign-in. Do not collect login tokens, inherit API keys, use a custom gateway, allow paid fallback or interpret a model list as entitlement. If subscription-only operation cannot be verified, do not send.
2. **Execution.** Pin the trusted executable chain and arguments. No shell, package runner, automatic download or arbitrary path. Start with a clean environment and empty isolated working directory. Exclude host home, project files, inherited settings, hooks, plug-ins, tools, agents, MCP servers, native search and unrelated credentials. Require a reviewed minimum sign-in boundary. Never log prompts, credentials, agent stderr or raw responses.
3. **Containment.** Enforce restrictions on the entire process tree. Permit only necessary reviewed provider traffic; prevent access to other services including loopback and local sockets. [Current Codex isolation](../../src/isolation.rs) shares networking and pins a different executable. It is not sufficient for this purpose. Refuse all client permission and tool requests as an additional check, not as the sandbox.
4. **Lifecycle.** Bound I/O, wall time and descendants. Tear down on success, error, cancellation and parent exit. Confirm local session retention and deletion separately from provider retention. Cancellation cannot recall data already sent or guarantee quota recovery.

## Evidence and open decisions

Public documentation reviewed 2027-01-02. These are research leads, not verified account or runtime results. Recheck terms and pin versions before qualification.

| Candidate | Documented capabilities | Pilot decision |
| --- | --- | --- |
| Codex | The [ACP adapter](https://github.com/agentclientprotocol/codex-acp) starts Codex App Server, offers [multiple authentication methods](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/authentication.md) and exposes [session options](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/session-options.md). See [plan usage](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) and [app-server authentication](https://developers.openai.com/codex/app-server/). | First candidate for comparison with direct Luna. Hold until the intended noncoding use, subscription-only billing including credit controls, approved runtime, tools-off operation, traffic and retention are verified. |
| Claude Code | The [ACP adapter](https://github.com/agentclientprotocol/claude-agent-acp) uses the Agent SDK. Anthropic distinguishes [Claude Code use and third-party products](https://code.claude.com/docs/en/legal-and-compliance) and restricts [subscription authentication for SDK products](https://code.claude.com/docs/en/agent-sdk/overview). | Do not offer consumer subscription login or reuse OAuth tokens. Require affirmative evidence for this exact integration and account path before considering it. An API-only solution is outside scope. |
| Mistral Vibe | Deferred. | No prerequisite for this pilot. Qualify separately if requested; do not infer Vibe access from Le Chat branding. |

## Consequences

No installation or live probe follows from this proposal. Test each profile with isolated sentinel files, controlled endpoints and a synthetic child tree. Verify no forbidden reads, writes, connections or surviving processes, including failure and timeout. Require independent security review before a separately authorized synthetic subscription trial. Requalify on changes to executable, privileges, account terms, billing, destinations or retention. If no profile qualifies, keep the current providers without an ACP control.
