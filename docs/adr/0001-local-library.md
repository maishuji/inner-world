# ADR 0001: Keep the library local and separate from the application

Status: Accepted for the POC.

## Context

The owner already keeps brainstorming notes in Markdown under version control. The first target is a single laptop; a second device does not yet justify reconciliation logic.

## Decision

Build a Rust desktop GUI that reads these files in place. Keep accepted POC annotations in local app-owned storage separate from the source corpus. Do not require a database service, rewrite historical notes or run Git commands on the owner’s behalf.

## Consequences

Reading and retrieval work offline. The research repository retains its own history. Annotations need their own backup; cross-device consistency, rename handling and the on-disk schema are not solved by this decision. Revisit when multi-device editing is a real requirement.
