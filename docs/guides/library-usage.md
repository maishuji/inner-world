# Use the Library

The Library is Carnet Echo's local Markdown reader and retrieval experiment. It helps answer “Have I explored this before?” by finding source notes through their text or themes you have reviewed. The [retrieval POC](../prd/poc.md) describes the original experiment; broader [Library and themes requirements](../prd/library-and-themes.md) remain a draft, not a promise that every proposed feature exists.

## Browse and find a note

Start the desktop app with `cargo run --locked`, then open a folder of Markdown notes, or pass its path with `cargo run --locked -- /path/to/notes`. The existing Make shortcut `make run` opens the sibling `my-research-repo/brainstorming` directory if present; otherwise choose a folder in the app. Use `make run NOTES="/path/to/notes"` for another folder, or `make run NOTES=` to start without opening one. The reader shows session cards with titles, previews, known dates, and accepted themes. Select a card for formatted **Lecture** or the exact **Source Markdown**. Markdown headings, lists, emphasis, quotes, code, and tables render locally; wide tables can scroll. Links are inert and images are not loaded.

Search matches titles, note text, and accepted themes. The result indicates whether a title, body, or accepted theme matched; turn off **Inclure les thèmes acceptés** to compare text-only results. Dated notes sort newest first; undated notes remain searchable in their own group. Carnet Echo does not infer a discussion date from file modification or import time. To provide one, put `date: YYYY-MM-DD` in a `---`-delimited header at the start of the Markdown file. This is a narrow date convention, not a general YAML parser.

Choose **Statistiques…** for total sessions, sessions per accepted theme, and the latest known date in a selected period. Date bounds are optional and inclusive. Filtering by date excludes undated notes; a note with multiple themes contributes to each theme's count.

## Review themes without changing source notes

Use **Ajouter des thèmes manuellement…** to enter one theme per line, or select an excerpt and choose **Proposer des thèmes…** for optional remote suggestions. In the suggestion preview, inspect and confirm only the excerpt you intend to send. Selecting from **Source Markdown** includes the original markup. With no selection, paste an excerpt into the empty preview; confirmation remains disabled until there is text. Proposed labels are not saved automatically and start unchecked: review, edit, and select which labels to accept. Cancelling leaves existing assignments unchanged. To remove an accepted theme later, choose **Gérer les thèmes associés…** and save the desired selection.

Accepted themes live outside the source folder in the app's user-data `carnet-echo/themes.json`, keyed by source path and content fingerprint. Editing or moving a note invalidates its association rather than silently transferring themes to other content. The Markdown source remains unchanged. If the theme file cannot be read, the app warns and keeps browsing and text search available; it does not overwrite unreadable metadata. The [retrieval walkthrough](retrieval-walkthrough.md) gives a synthetic-data procedure for comparing theme-assisted search with plain text after restart.

## Optional Codex suggestions

Remote suggestions require Linux Bubblewrap at `/usr/bin/bwrap`, the pinned Codex CLI 0.173.0 installation, a compatible file-backed ChatGPT login, and Internet access. There is no API-key fallback. If any prerequisite fails, suggestions are unavailable; browsing and local search remain separate. This operation uses the ChatGPT subscription and may consume its quota. The excerpt shown in the confirmation preview is the only note content supplied to Codex, not the selected folder or all notes; the adapter wraps that excerpt in task instructions. Do not select private content unless you have reviewed and approve that disclosure.

The local Bubblewrap setup is a filesystem boundary, **not a network sandbox**: the process shares networking and may reach local services. Do not treat it as suitable for private notes if a reachable service could expose them. See the [architecture and isolation notes](../architecture/poc.md) for the actual boundary, evidence, and limitations. The [suggestion-boundary decision](../adr/0002-suggestion-boundary.md) documents the user-review policy. The Community demo's `local-recording-stub/v1` is a different, local-only test and does not use this provider.

## Related reading

- [Retrieval walkthrough](retrieval-walkthrough.md)
- [Library and themes requirements](../prd/library-and-themes.md)
- [POC requirements](../prd/poc.md)
- [Architecture and isolation notes](../architecture/poc.md)
- [Suggestion-boundary decision](../adr/0002-suggestion-boundary.md)
