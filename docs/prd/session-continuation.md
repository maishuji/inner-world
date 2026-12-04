# Session notes and continuation — Product Requirements Document

Status: Draft. Builds on the [library and themes](library-and-themes.md) workflow.

## Problem and outcome

A solo user wants to pick up a discussion without rereading the entire exchange or flattening exploratory ideas into decisions. After a gap, they should be able to locate the original reasoning and start the next discussion with the right context.

## Scope and requirements

| ID | Requirement | Acceptance evidence |
| --- | --- | --- |
| SES-01 | Keep detailed structured notes and a short reading card. Distinguish alternatives, decisions, open questions and actions. Link important card items back to details and include the detailed notes in search. | A discarded option absent from the card remains findable; opening a card item restores its rationale. A suggested action is not shown as agreed without review. |
| SES-02 | Separate reading from continuing. Reading creates nothing. Continuing an open draft reopens it; continuing a closed session creates a new linked draft with the previous context. | Closing the app does not close the draft. Continuing a closed fixture leaves the previous bytes unchanged and shows the new session separately. |
| SES-03 | Distinguish the prior session from additional reference material. Let the user select source passages before starting a new discussion and see which note each passage came from. | Select two sources: one as predecessor, one as context. The new draft retains both roles, and the original notes remain readable. |
| SES-04 | Support a light opening and closing checklist: capture purpose and context before, review the card and unresolved questions after. Keep suggestions optional. | A free-form discussion can be saved without filling a form during the brainstorm. The user can correct the card and close the session without Codex. |

## Validation and scope limits

Test with one draft, one closed session and one related source. Verify reopened drafts, continued closed sessions, traceable card items and unchanged original files. Refuse an overwrite if the app detects an external change to the same draft; keep the unsaved work available.

Open decisions: Markdown interchange schema, stable identifiers and passage references, whether to retain verbatim transcripts, and whether a project-local skill should own checklist capture. Not included: embedded chat, automatic Git operations, multi-device synchronization, mobile or local model support. No migration of old notes is implied.
