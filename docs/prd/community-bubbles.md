# Community conversation bubbles — product requirements

**Design agreed 2026-12-19 · Human verification pending**

Scope: live, one-to-one Community in the Linux desktop app. [ADR 0006](../adr/0006-community-bubbles.md) records the decision and its limits. For current controls, see the [appearance guide](../guides/community-local-poc.md#appearance-and-accessibility).

## Problem and outcome

When returning to a long conversation, the reader should be able to find their last question, identify the contact and follow the answer without reading the same names over and over. A short question should look like a short question. A detailed reply should remain comfortable to read at laptop and desktop widths.

In the owner’s wide, light screenshot, similar fills made the sides harder to distinguish, short questions occupied roughly the width of long replies, and bold speaker headings competed with Markdown. These are design observations, not measured usability findings. The screenshot does not establish the GTK theme, scale or a rendering defect. No personal messages are reproduced here.

## Chosen views

![A omits repeated names and B adds Vous and Rook. In all three color examples, the persona is on the left and the user on the right.](community-bubbles.png)

*Concept with synthetic French messages, not a GTK capture.* The rows illustrate light, dark and rose palettes. Système is not a fixed light palette. The conversation itself has no theme captions or selectors.

- **A — default for known contacts.** The persistent header identifies the contact. Removing repeated labels saves space, especially at high zoom. A cropped excerpt may lose context.
- **B — optional in settings.** Check **Paramètres → Apparence → Afficher les noms dans les bulles** to identify each turn explicitly. This helps readers who cannot easily distinguish sides or who read isolated excerpts.

The owner also requested independent left and right inner margins and no theme name or selector in the conversation. These choices do not establish that the result satisfies [COM-01](community.md) or passes the walkthrough below.

## Scope and requirements

The following acceptance criteria cover active, archived and blocked threads, existing messages, pending turns and interrupted replies. They describe expected behavior, not test results. No changes to inference, persona identity, Markdown syntax or storage are required.

| ID | Requirement | Acceptance example |
| --- | --- | --- |
| BUB-01 | Keep the contact and **Persona artificielle** visible outside transcript scrolling. Never use the model as the contact. | Switch from Rook to Kit, open Archives, scroll and change models. Header, profile and messages agree. An unknown persona remains visibly labeled **Persona indisponible** and the thread stays read-only. |
| BUB-02 | Keep persona turns left, user turns right and text left-aligned in both. Reinforce roles with fills where safe. | In grayscale or without tints, opposing gutters still distinguish roles for both contacts. |
| BUB-03 | Fit short messages to content, bound long lines and wrap on narrow displays. | Compare “Oui.” with a long list, URL, code and CJK text. No clipping, overlap or horizontal scrolling. |
| BUB-04 | A omits the speaker row and its spacing. B shows **Vous** or the contact’s name. Both retain accessible authorship. | Toggle during a pending reply. Existing and new turns agree. A screen reader identifies each author without repeating the body. Copying body text does not insert a label. |
| BUB-05 | Put **Thème** only in **Paramètres → Apparence** in live Community. Show neither theme name nor selector in its title bar, header or transcript. | Cycle all themes. On unsafe native colors or detected high contrast, use native colors and visible names. Library and scripted demo retain title-bar selectors. |
| BUB-06 | Preserve persona Markdown, literal user text, waiting and interruption notices, **Continuer la réponse** and **Voir la suite ↓**. | Send `**mot**`, cancel, retry and simulate a length stop. Continuing extends the same reply; scrolling does not generate more text. |
| BUB-07 | Respect 70–200% zoom, desktop scaling, keyboard navigation and selection. | Resize a long reply. Keep the composer, settings and actions reachable, with no clipped final line. New long answers open at their beginning. |
| BUB-08 | Appearance changes must not affect conversation state. | With a fake request pending, change settings, then cancel the request. Check for draft or reading-position loss, extra requests, conversation snapshot writes, thread switches or changed permissions. |
| BUB-09 | Apply outgoing color choices directly to the transcript in this window. | Change the accent, then return to **Selon le thème**. Persona bubbles, text zoom and other windows are unaffected. |
| BUB-10 | Adjust left and right inner margins independently for both roles, including labels, notices and actions. | Set left to 4 and right to 40, then reverse them. Check **Continuer la réponse** and both message bodies. Reset margins without changing names, theme or accent. |
| BUB-11 | Give each known persona an independent saved bubble color. | Pick different colors for Rook and Kit, switch threads, then reset only Rook. Check existing and pending replies. |
| BUB-12 | Reserve space for settings and transcript scrollbars. Allow a separate outgoing offset (0–96 px, default 24). | Check the longest setting at high zoom. Move outgoing bubbles inward without moving the persona or changing text padding. |

## Current control and layout details

These are implementation choices, not separate owner approvals. In **Paramètres → Apparence**, **Thème** offers **Système**, **Sombre** and **Cerise**. **Couleur de vos bulles** offers **Selon le thème**, **Bleu**, **Vert**, **Violet**, **Ambre** and **Rose**. **Marges intérieures (px)** provides **Gauche** and **Droite** (4–40 logical pixels each, default 14 each). **Rétablir les marges** restores both to 14. Changes apply live and are saved locally. Reopen Community to verify that all Appearance values return without altering conversation history. If preferences cannot be loaded, show a warning and keep changes temporary. There is no separate synthetic preview or cancel step.

The existing grid reserves up to four of five columns (80%) for a bubble, leaving an opposite gutter. Short bubbles should fit their content within that allocation, not in a centered column. Treat 72 average glyph widths as a sizing hint, not a hard limit. Check actual wrapping and action widths at high zoom. Arbitrary colors and a centered layout are deferred.

## How to decide whether it works

Use the same synthetic transcript for both variants. Include a short exchange, a screenful of Markdown, a pending reply, an interruption, a very long unbroken token and a thread switch. Never use a saved private conversation as a screenshot fixture.

1. On 1080p and 4K displays, record window size, scaling, zoom and desktop theme. Compare compact and maximized views at 70%, 100%, 150% and 200%. Exercise native light, dark and high contrast plus both app palettes. Check asymmetric margins and reset.
2. Start mid-answer. Ask **“Who am I talking to?”**, **“Which was my last question?”** and **“Where do I continue the reply?”** Repeat with the other contact and reverse A/B order. Record attribution errors, scrolling effort and reading comfort.
3. Check keyboard, selection and screen-reader access with names off and on. Review text, focus and selection against the [ADR contrast targets](../adr/0006-community-bubbles.md#color-candidates-and-contrast). Record failures separately from subjective preferences.
4. **Pending acceptance:** verify all criteria and confirm with the owner that both sides and the artificial nature of the active contact are unambiguous. Revisit A if attribution fails. Approval of the design is not visual or accessibility sign-off.
