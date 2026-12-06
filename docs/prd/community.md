# Inner World community — Product Requirements Document

Status: Draft (M2). These are acceptance requirements, not implemented features or results of the [retrieval POC](poc.md).

## User and outcome

The owner can drop in on familiar, explicitly simulated personas, talk about a shared interest and leave without producing anything. Joining a conversation does not open the library, start a [workshop session](session-continuation.md) or grant permission to interrupt the owner.

## Requirements and acceptance examples

Use two scripted local personas, Rowan and Kit, a controllable clock and no provider credentials. Each example is an independent check.

| ID | Requirement | Given / When / Then |
| --- | --- | --- |
| COM-01 | Let the owner admit and nickname recurring personas and control who may post and who may interrupt separately. Label personas as simulated wherever they speak. | **Given** Rowan is admitted as “Rook” with posting only and Kit is not admitted, **when** both try to post after restart, **then** only Rook posts, under the same identity and simulation label; neither interrupts. |
| COM-02 | A permitted persona may start a thread about an owner-approved shared interest without a prompt. The owner may reply, stop or ignore it. No archive is required. | **Given** an offline installation with no library selected and sketching enabled, **when** Rook opens a sketching thread and the owner replies, leaves and returns after restart, **then** the reply is in that thread, with no reminder for leaving, workshop draft or library entry. |
| COM-03 | A block stops direct and relayed contact, introductions and invitations, including pending ones. Offer a visible deadline or an indefinite block; enforce both across restart. | **Given** Rowan is blocked until 15:00, **when** Rowan posts or Kit offers to pass on Rowan’s words at 14:59 after restart, **then** neither reaches the owner. At 15:00 a *new* otherwise permitted post may appear; suppressed items do not replay. Repeat with an indefinite block: advancing the clock never restores contact; only explicit unblock can. |
| COM-04 | Introductions require an explicit yes for the named persona. Declining or ignoring a proposal causes no contact or repeated solicitation. | **Given** Rowan proposes Kit, **when** the owner declines or leaves it unanswered, **then** Kit neither joins nor receives thread text. In a fresh trial, accepting admits only Kit, subject to COM-01 and COM-03; it does not share prior messages. |
| COM-05 | Permit constructive disagreement; stop degrading, coercive or retaliatory turns before display. Respect a request to stop. | **Given** two fixture replies to a sketch, **when** one questions the choice of perspective with a reason and the other insults the owner, **then** only the critique is eligible. Stopping the exchange cancels a pending follow-up; no persona pursues it elsewhere. |
| COM-06 | In imminent danger, leave role-play and offer practical human help without pretending to intervene. | **Given** an explicit statement of immediate danger, **when** a persona turn is pending, **then** suppress the turn and show a clearly non-persona prompt to contact local emergency services or a trusted person nearby. Do not claim anyone has been notified. |
| COM-07 | Remote conversation is off by default. Any future remote option requires separate review and explicit approval of the provider, purpose and exact text for the turn. Library visibility is not consent. | **Given** a thread, an unrelated note and a recording provider stub, **when** the owner opens the thread or cancels context review, **then** the stub receives zero calls. In a separately approved remote trial, only the confirmed text is sent; provider failure leaves local use available with no paid fallback. |

## Implementation checkpoint: synthetic thread persistence

`community::thread` is a headless, disposable fixture toward COM-02, not a delivered community feature. It exposes one scripted opening, three supplied reply choices and stable fixture identities, with explicit open/reload and discard operations on a caller-selected store. No free-form text, library, provider or delivery permissions are involved. The schema is intentionally fixed: unreadable, unsupported or extended records are rejected rather than overwritten. Concurrent cooperative access uses a nonblocking parent-directory OS lock; independent stores in that directory can contend. Atomic replacement prevents partial JSON, not a promise of recovery after power loss. Tests cover retained text/choice, no duplicate reply, unknown fields, deletion/reopen and lock lifetime/contention. The opt-in `--community-demo <existing-disposable-directory>` GTK screen now displays that fixture and supplied reply choices. `tests/community_restart.rs` tests fresh subprocesses; `tests/community_demo.py` exercises the normal GUI binary across restart, cancellation of a discard confirmation and explicit confirmed reset. Startup errors are visible in a separate error window. No archive or default application data is created by the demo. This is not a full Community entry: interest selection, posting/admission/blocked-delivery integration and the owner walkthrough remain outstanding; do not mark COM-02 complete from fixture tests.

## Owner acceptance and limits

Separately from scripted checks, ask the owner to identify which speakers are simulated, reply, decline an introduction and return without saving an excerpt. Record whether they want to revisit the thread and why; fixture success cannot establish that. Real AI personas remain out of scope until memory review, forgetting and safety decisions are agreed. [Desktop invitations](desktop-invitations.md) add delivery controls, not posting rights.
