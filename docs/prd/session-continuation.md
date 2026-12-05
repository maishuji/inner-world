# Session notes and continuation — Product Requirements Document

Status: Draft successor requirements, not implemented behavior. Builds on the [library and themes](library-and-themes.md) workflow. Integrated chat was outside the [retrieval POC](poc.md); that experiment tested retrieval, not conversation or archival.

## Problem and outcome

A solo user wants to pick up a discussion without rereading the entire exchange or flattening exploratory ideas into decisions. After a gap, they should be able to locate the original reasoning and start the next discussion with the right context.

## Scope and requirements

| ID | Requirement | Acceptance evidence |
| --- | --- | --- |
| SES-01 | Keep detailed structured notes and a short reading card. Distinguish alternatives, decisions, open questions and actions. Link important card items back to details and include the detailed notes in search. | A discarded option absent from the card remains findable; opening a card item restores its rationale. A suggested action is not shown as agreed without review. |
| SES-02 | Separate reading from continuing. Reading creates nothing. Continuing an open draft reopens it; continuing a closed session creates a new linked draft with the previous context. | Closing the app does not close the draft. Continuing a closed fixture leaves the previous bytes unchanged and shows the new session separately. |
| SES-03 | Distinguish the prior session from additional reference material. Let the user select source passages before starting a new discussion and see which note each passage came from. | Select two sources: one as predecessor, one as context. The new draft retains both roles, and the original notes remain readable. |
| SES-04 | Support a light opening and closing checklist: capture purpose and context before, review the card and unresolved questions after. Keep suggestions optional. | A free-form discussion can be saved without filling a form during the brainstorm. The user can correct the card and close the session without Codex. |

## In-app workshop and optional archive

| ID | Requirement | Acceptance evidence |
| --- | --- | --- |
| SES-05 | Enter Workshop (Atelier) directly in the app, or start from selected turns in an Inner World community thread. Selected turns are context, not a predecessor. | Start a blank draft without opening a thread, note or Zed. From a three-turn thread select only turn two: the draft cites that turn, and the original thread stays open and unchanged. |
| SES-06 | Saving a working draft or closing a workshop is not consent to archive a transcript. Let the owner review the card, detailed notes and any excerpts and choose what enters the Library. A community conversation need never be archived. | Decline archival: no new Library item. Keep one excerpt: after restart, Library search opens the approved text with its origin; a phrase unique to an unselected turn is absent from the archive. |
| SES-07 | Label external notes, community excerpts and workshop records separately. For a retained quotation, cite its source and passage (thread/session and turn IDs for native text), speaker and discussion date if known. Mark edited summaries as summaries, not transcripts. | Follow a card item to its reviewed detail and distinguish an owner's words from a persona's. If an external note's path or fingerprint no longer matches, show an unresolved citation; never substitute similar text. |
| SES-08 | Keep app-owned workshop data separate from external Markdown. Archival, persona access and remote processing are separate choices. Preview the exact context and recipient before disclosure. | Archive a passage and start an unrelated persona thread: the passage is not supplied. Cancel a remote context preview: nothing is sent, and the source bytes and local draft are unchanged. |

## Validation and scope limits

Test with one draft, one closed session and one related source. Verify reopened drafts, continued closed sessions, traceable card items and unchanged original files. Refuse an overwrite if the app detects an external change to the same draft; keep the unsaved work available.

Open decisions: Markdown interchange schema, ID and passage-reference format, whether verbatim transcripts can be retained by opt-in, snapshot versus live excerpt, backup/deletion behavior and whether a project-local skill should own checklist capture. Do not promise recovery of deleted text or retain raw turns just for the [discovery graph](discovery-graph.md). Automatic Git operations, multi-device synchronization, mobile, local model support and migration of old notes are outside this slice.
