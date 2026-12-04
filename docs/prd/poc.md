# Product requirements: find a previous discussion

## User and outcome

One person keeps detailed French brainstorming notes in a separate Git repository. They remember topics more often than filenames. Success is retrieving the original reasoning, not generating a convincing summary of it.

## First experiment

1. Select the brainstorming directory. Open an existing Markdown note with no required front matter. Missing dates stay unknown; importing today does not mean the discussion happened today.
2. Search across the note body, not just titles. A result opens the matching note with passage context.
3. Choose **Proposer des thèmes**. Inspect the selected text and explicitly confirm sending it to the remote service. Cancelling sends nothing.
4. Review the suggestions in the GUI. Edit one, accept it and discard another. No suggestion becomes an assigned theme before approval.
5. Close the app. Offline, reopen it and find the same note using the accepted theme. The discarded theme is absent from assigned themes and the Markdown source is byte-for-byte unchanged.

Use the [retrieval walkthrough](../guides/retrieval-walkthrough.md) for the comparison and evidence to record.

## Failure criteria

An unreadable note must not hide the rest of the library. Missing CLI, wrong authentication, exhausted quota, timeout or malformed response must leave browsing available and previous theme assignments intact. No automatic retry using a paid provider. The app must report a failed save rather than claim success.

## Product direction beyond the experiment

- Keep detailed structured notes (arguments, alternatives, decisions, actions and open questions) plus a short reading card. A card should lead back to details, not replace them. Raw transcript retention is undecided.
- Show recent discussions by known session date. Count distinct sessions per topic, not repeated mentions. Distinguish shared themes from an explicit continuation relationship.
- Continue an open draft in place; continuing a closed session starts a linked discussion and preserves the original. Select additional relevant sessions as context.
- Later evaluate a reusable brainstorming skill for opening prompts and closing reviews. No skill or research-repository migration is required for the POC.

## Outside this POC

No integrated chat, generated session summaries, Git operations, synchronization, mobile client, GPU requirement, semantic index or statistics dashboard. These are not prerequisites for testing retrieval.
