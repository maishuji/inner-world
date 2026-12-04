# Library and themes — Product Requirements Document

Status: Draft. Extends the [retrieval POC](poc.md); these are not claims of implemented behavior.

## Problem and outcome

A solo user needs to answer “Have I discussed this topic before?”, “What have I discussed recently?” and “Which topics recur?”. Retrieval should find a source passage or a reviewed theme, not present a model guess as a fact.

## Scope and requirements

| ID | Requirement | Acceptance evidence |
| --- | --- | --- |
| LIB-01 | Search note text, reviewed themes and theme aliases. Distinguish why each result matched; open the source in place. | A query in the original wording finds the passage. An alias absent from the source finds the note via an accepted theme. |
| LIB-02 | Show sessions by discussion date. Unknown dates remain visible in a separate undated group. | An old note imported today does not become recent. An undated note remains searchable. |
| LIB-03 | Let the owner review a proposed theme or cross-session grouping before applying it. Support many themes per session and allow aliases without changing original prose. | Reject a suggestion and verify it never appears as applied. Confirm an alias and verify that it does not duplicate the underlying theme or its assignments. |
| LIB-04 | Show distinct session count, sessions per theme and latest known discussion per theme for a selected period. | Multiple mentions or matching aliases in one session count once per theme. The view makes clear that a multi-theme session contributes to several theme totals; undated sessions are excluded from date filters. |
| LIB-05 | Work offline for search, date filters and stats. Recover safely from unreadable notes or unavailable AI. | Disconnect the optional provider; results, tags and statistics still work and the source files remain unchanged. |

## Validation and decisions still open

Use a small corpus with a known date, an unknown date, a multi-theme note and an alias absent from the actual text. Compare the same queries with text-only and theme-assisted retrieval. Run the owner walkthrough on a separately selected note; do not treat synthetic matches as evidence of usefulness.

The first chronology slice reads an optional, unquoted `date: YYYY-MM-DD` field in a `---`-delimited header at the start of the note. Missing, invalid or duplicate dates remain unknown. This is a narrow read convention, not a general YAML parser or a decision on the future session schema. The identity schema, alias management UI, and persistent annotation handling after external rename remain open. Do not infer date from import time or transfer annotations to a different file without evidence. Semantic search is deferred until the fixture or owner walkthrough shows a concrete retrieval gap.
