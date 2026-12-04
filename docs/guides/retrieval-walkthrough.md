# Check whether themes improve retrieval

This walkthrough closes the user-acceptance gate in the [POC requirements](../prd/poc.md). It checks whether an accepted theme helps you find a note using words you would actually search for, not whether a model can generate plausible labels.

## Run the comparison

1. Start Carnet Echo with `cargo run --locked`, then open your brainstorming folder. Choose a real note you would want to find again. Before asking for suggestions, write down a natural search phrase that does not occur in its title or body and is not already assigned. Search for it and confirm the target is missing. Search once for a literal phrase to confirm that the source itself is indexed.
2. Open the target note. Select a short excerpt, choose **Proposer des thèmes…**, and inspect the preview. First cancel it. Reopen it and confirm only if you are comfortable sending that text to ChatGPT. You can instead add a theme manually and assess retrieval offline; record that this did not assess the quality of Codex suggestions.
3. Keep or edit a useful label and discard at least one other suggestion if available. Ask whether the label matches the phrase you would have searched for. If you have to invent an unnatural label to make it work, record that as friction, not success.
4. Quit and restart the app. Search for the planned phrase, or record explicitly if you had to change it. The target should appear by its accepted theme. Uncheck **Inclure les thèmes acceptés** to compare title and text only without retyping the query; the target should disappear. Recheck it and verify the card identifies the accepted theme as the match. Verify the rejected label is absent from the accepted themes. Confirm the original Markdown bytes did not change; for a stricter check, compare `sha256sum` on the selected file before and after the walkthrough.

## Record only the outcome

| Check | Result to record |
| --- | --- |
| Original phrase | Target found by text before tagging: yes / no |
| Theme provenance | Accepted as suggested / edited / manual / none |
| After restart | Target found with the original phrase: yes / no |
| Review and source | Rejected label absent from accepted themes; source unchanged: yes / no |
| Usefulness | What helped or what got in the way, without copying private excerpts |

A successful synthetic rehearsal proves mechanics only. If the real note is not easier to find, keep the gate open and record which part failed before adding aliases or semantic search.
