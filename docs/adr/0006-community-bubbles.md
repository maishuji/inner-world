# ADR 0006: Separate message authorship from Community bubble styling

**Status: Accepted design · Decision date: 2026-12-19**

Acceptance records the design choice for live one-to-one Community. It does not certify implementation, accessibility, compliance with [COM-01](../prd/community.md) or an owner walkthrough. See the [product requirements](../prd/community-bubbles.md) and [operating guide](../guides/community-local-poc.md#appearance-and-accessibility).

## Context

The contact belongs to the thread; the author of each turn follows from its role. Neither depends on the selected Ollama model or palette. Repeating headings takes space in short exchanges, but removing them can make excerpts and mid-answer views harder to interpret. A reader must not need color alone to identify an author.

## Decision

1. **Default to A for known contacts.** Keep the contact and **Persona artificielle** visible outside the scrolling transcript. Omit the repeated speaker row and its spacing. Offer B through **Paramètres → Apparence → Afficher les noms dans les bulles** for readers who want explicit **Vous** and contact labels. Preserve accessible attribution on each turn in either mode, independently of the selectable body. Keep unknown personas visibly identified. Native contrast safety takes precedence over compact styling.
2. **Keep theme information out of the conversation.** Neither a theme name nor a selector belongs in the live title bar, contact header or transcript. Put the theme selector in **Paramètres → Apparence** only. The Library and scripted demo retain their title-bar selectors. This narrows the placement change to live Community, not the rest of the [desktop UI](0003-desktop-ui.md).
3. **Let the reader adjust left and right inner margins independently.** Each value applies to both roles, including notices and actions. This changes the space around content, not speaker alignment or the outer gutter. Keep persona messages left and user messages right.

## Implementation notes, not additional owner decisions

- [Appearance controls](../../src/community_local_ui/appearance.rs) and [theme styling](../../src/theme.rs) use local Community preferences restored on launch. **Thème** offers **Système**, **Sombre** and **Cerise**. **Couleur de vos bulles** offers **Selon le thème**, **Bleu**, **Vert**, **Violet**, **Ambre** and **Rose** for outgoing messages. Each known persona has an independent selector with the same choices, shared across that persona’s threads in the window. A separate outer offset moves outgoing bubbles inward without changing inner margins. Settings and transcript scrollbars occupy their own space. When native tinting is unsafe or high contrast is detected, keep native colors, force visible names and disable the names and accent controls.
- **Marges intérieures (px)** exposes **Gauche** and **Droite**, each 4–40 logical pixels, initially 14. **Rétablir les marges** restores both to 14 without resetting other controls. Apply changes live to the actual transcript, without a synthetic preview, confirmation or cancel step. Save explicit choices in a private `appearance.json` file under the Community writer lock, separate from the [conversation snapshot](0005-community-memory.md). Do not save automatic contrast overrides. Invalid or inaccessible preferences must not block opening conversations.
- [Message rows](../../src/community_local_ui.rs) retain the five-column grid: four columns (80%) available for a bubble and one opposite gutter. Fit short bubbles to content within that space. A 72-average-glyph width hint guides wrapping, not a fixed character limit or a guarantee of allocated width. This is not a centered conversation column. Verify actual GTK allocation and reading position after reflow.

## Alternatives and consequences

Always showing names makes excerpts clearer but costs a line per turn. Showing them only at the start of a speaker run adds grouping rules with little benefit in alternating exchanges. A with optional B keeps the compact view while allowing explicit attribution. The tradeoff is that cropped excerpts in A can lose context. Changing labels or margins can also shift the visible passage or squeeze an action at high zoom.

Defer arbitrary color pairs and a centered layout. Revisit authorship before any multi-speaker design. This decision does not relax simulation disclosure or authorize changes to inference, conversation storage or thread permissions.

## Color candidates and contrast

The [mockup](../prd/community-bubbles.png) illustrates alternatives, not measured GTK colors. Système follows the desktop rather than a fixed light palette. Target **7:1** for text and names on app-defined surfaces, **3:1** for meaningful control boundaries and focus indicators, and at least **4.5:1** for normal text before applying native-derived tints. Use [WCAG relative luminance](https://www.w3.org/TR/WCAG22/#dfn-relative-luminance) on the displayed color pairs. Check selected text separately. Contrast ratios alone cannot establish that people distinguish the speakers.

The fixed palette checks use the same role pairs as the design comparison. Ratios below are body and speaker text on the corresponding fill, not a measure of how different the two fills appear. The Système example is illustrative only; native colors must be checked at runtime.

| Example | Body | Persona fill / name | User fill / name | Body contrast (persona / user) | Name contrast (persona / user) |
| --- | --- | --- | --- | --- | --- |
| Système, light illustration | `#172536` | `#FFFFFF` / `#425873` | `#DAEAFE` / `#15477F` | 15.51 / 12.69 | 7.30 / 7.67 |
| Sombre | `#F3F6FE` | `#222936` / `#B9C9E1` | `#25436B` / `#C5E1FF` | 13.50 / 9.28 | 8.69 / 7.44 |
| Cerise | `#301721` | `#FFFAFB` / `#794354` | `#FFD4E1` / `#83173D` | 16.00 / 12.40 | 7.41 / 7.31 |

## Verification pending

Check palette and fallback behavior, window isolation, accessible author labels, pending turns, continuation, archive and unknown-persona cases. Complete the [human walkthrough](../prd/community-bubbles.md#how-to-decide-whether-it-works) for actual speech, attribution, disclosure, contrast and layout. If readers cannot reliably identify speakers, revisit the default rather than treating this decision as evidence that A works.
