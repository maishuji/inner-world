# Discovery graph — Product Requirements Document

Status: Draft, beyond the [retrieval POC](poc.md). The owner should be able to ask “Did I return to this theme, or discuss it intensely once?” and inspect the evidence for either answer. Activity is not a measure of interest or personal preference.

## Measures and period comparison

Label each view with its measure, unit, actor scope and date range. For a theme, use accepted assignments at the granularity being counted: a session tag alone does not establish which messages discussed it. Count an ID once per theme, even if several aliases match.

| Measure | Count in the selected period |
| --- | --- |
| Owner-message volume (turns) | Distinct dated, owner-authored turns attributed to the theme. Repeating a word in one turn adds nothing. Persona turns are not owner turns. |
| Owner recurrence (active weeks) | Distinct Monday–Sunday calendar weeks with at least one such owner turn in the period. More turns in the same week add nothing. |
| Library frequency (distinct sessions) | [LIB-04](library-and-themes.md): distinct sessions with that accepted theme and a known session date in the period. Count by session date, not turn date. An excerpt or alias is not another session. |

Keep shared nodes in the same positions and use the same labelled scale when comparing periods under one measure. Provide exact values in a table without relying on color or node size. Keep undated evidence inspectable outside date filters; never use import time. Unknown speakers stay unattributed. Where turn-level evidence is missing, show coverage as unknown or partial, not measured zero.

## Relationships, branches and consent

- Show themes, personas, sessions and passages. Label each edge by meaning and origin: for example, **continues** (owner chose predecessor), **references** (owner selected passage), or **shares theme** (derived from accepted assignments). Mark a proposed link as a suggestion; co-occurrence or model output never establishes lineage, agreement or approval.
- Selecting an edge shows why it exists and the supporting records: source kind (external note, community excerpt or workshop), ID or note path and fingerprint, passage/turn where applicable, known speaker and discussion date. A missing or changed source is unresolved, not a prompt to guess a replacement.
- Follow [workshop continuation](session-continuation.md): two later drafts may independently continue the same closed session. Display both branches without merging them. A preference expressed on one branch stays attributed to its speaker and context, not a standing owner preference.
- Graph inclusion uses only material approved for that view. Following an edge is local inspection, not consent to archive a thread, introduce a persona or send context. Preview recipient and selected passages before sharing; declining sends nothing. Do not collect transcripts to fill graph gaps.

## Acceptance fixtures (proposed, not results)

1. **Burst versus recurrence.** Use four workshops dated June 1, 2, 8 and 15, 2026. Each has one accepted theme, and all turns have explicit theme attribution. June 2 has eight owner turns on Optics; each other workshop has one owner turn on Maps. In June, Optics/Maps must read **8/3 turns**, **1/3 active weeks**, **1/3 sessions**. Add four persona turns and one unknown-speaker turn to June 2: none increases owner volume. Add an undated legacy note tagged Maps: it remains findable but does not change June totals or supply a historical turn count.
2. **Two branches, one reference.** Drafts B and C both continue A. Only B cites community turn T; only C records “prefer paper for this trial.” Inspect B: its predecessor is A, its reference opens T, and C's preference is absent. A shared theme between B and C creates no continuation edge. Decline to share T with a persona: the reference remains locally readable and the persona receives no text.

Open decisions: calendar timezone for timestamped turns, how owners review turn-level attribution, how to display incomplete coverage, and what provenance survives source deletion. Test ranking with dated fixtures; whether the graph helps the owner rediscover a useful branch requires a separate walkthrough.
