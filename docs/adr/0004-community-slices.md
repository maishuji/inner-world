# ADR 0004: Build the community in testable slices inside Carnet Echo

Status: Working decision for the first local prototype. Not approval for remote personas, transcript retention or login startup. Preserves [local data ownership](0001-local-library.md), the [suggestion boundary](0002-suggestion-boundary.md) and the [GTK decision](0003-desktop-ui.md).

## Context and choice

Community, Workshop and Library share a desktop installation, not an unrestricted pool of text. Keep one package and binary. The GTK shell will route to screens; local modules own contact policy, workshop lifecycle and library retrieval respectively. Pass selected, attributed passages across those boundaries rather than a corpus path. Desktop delivery must consult community policy; neither GTK nor a notification adapter should implement a second block rule. Changing the package name, adding a plugin ABI or splitting into services does not help test the first thread and would create compatibility work. Preserve the existing application ID, CLI and metadata location.

## From a behavior to a check

Use **BDD** (behavior-driven development) for interactions where wording changes the outcome. Example: *given* a queued introduction to a now-blocked persona, *when* delivery is attempted, *then* no contact reaches the owner, even though the introducer is allowed. “Was allowed when queued” is not equivalent to “allowed now.” Review such examples with the owner in the [community PRD](../prd/community.md). Do not require Given/When/Then for string formatting or every internal function.

Use **TDD** for implementation: select one observable part of the example, run a focused test that fails for that behavior, then make the smallest change that passes. Refactor with the test green. Keep dates and inputs under fixture control. Run the core suite without GTK, then the desktop build/tests and lints. A policy unit test, persistence round-trip, GTK routing test and target-login walkthrough prove different things. No Cucumber runner or parallel `.feature` files for now: examples are easy to discuss, and native Rust tests give immediate feedback. Revisit executable Gherkin if contributors need to run/edit shared scenarios independently of Rust.

| Requirement | Smallest executable check | What remains to prove |
| --- | --- | --- |
| COM-03: direct and indirect contact | [Contact policy tests](../../src/community.rs): direct, relay, introduction, exact deadline and explicit unblock | Call policy with trusted stable identities before delivery. Persist/reload blocks, discard suppressed queue entries without replay, check desktop activation as well as dispatch. An `allows` result here is not consent to post, notify or share. |
| COM-02: return without archiving | Next vertical slice: script a local persona and reply, close and reopen using temporary app-owned data | Demonstrate a thread with no open library or network, then separately ask whether it is worth revisiting. |
| SES-02: continue a closed session | Future fixture: continue twice; verify separate successor IDs and the same unchanged predecessor | Disk conflict handling and a restart with both branches visible. |

## Does model-driven engineering (MDE) pay off here?

In MDE a model is an input to a transformation or analysis (for example generating transition tests or checking invariants), not just an explanatory diagram. **Use small domain models now, not a model-to-code pipeline.** The contact rule has a useful finite abstraction: for each involved identity it is unblocked, blocked before a deadline, or blocked indefinitely. Evaluate all participants at delivery. Inject time and test immediately before, at and after the deadline. The Rust types and tests are the executable artifact; the PRD owns intent. This is model-informed design, not a claim that code is generated or formally verified.

A stronger MDE candidate is the interaction of *queued / suppressed / delivered* invitations with *block / unblock / restart*. Before adding a generator, try a bounded transition table as a test oracle for event sequences. Example invariant: an invitation suppressed under a block cannot be delivered by unblocking and replaying the queue; a new invitation may be eligible. Adopt this only if it finds an overlooked sequence or removes duplicated transition logic. If used, version the model and derived checks together, run them in tests, and reject drift. Do not generate GTK screens, infer a storage schema from the interest graph, or model subjective conversation quality as a state machine. Those costs buy no evidence of usefulness or safety.

Revisit module boundaries when there is a second concrete consumer. Revisit provider consent, archival retention and Debian lifecycle separately before their respective integrations.
