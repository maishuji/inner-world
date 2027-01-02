# Community model connections over ACP

**Draft 2 · 2027-01-02.** Proposed Linux desktop pilot. No ACP provider is enabled. The existing [Community model choices](../architecture/community-models.md) remain Ollama and direct Codex Luna.

## Problem and outcome

A person chatting with Rook wants to use a model covered by an existing subscription without entering an API key, changing the speaker or losing a draft. The Agent Client Protocol (ACP) lets Inner World talk to a compatible local program. That program may send data over the Internet. ACP itself grants neither subscription access nor isolation.

Success means a person can identify the recipient and quota impact, send one ordinary message through a verified connection, then switch back to local chat in the same thread. A refused, failed or cancelled turn must never trigger another provider.

## Scope

Pilot one verified model on one connection. Evaluate Codex first against direct Luna, then Claude Code as an alternative. Defer Mistral Vibe. Qualification is per version, use case, account type and billing path; see [ADR 0009](../adr/0009-acp-provider-boundary.md). No provider is promised.

Only text chat on explicit Send. No tools, Web, continuations, attachments, background sends, automatic installation, API billing, remote summaries, Library access or saved ACP preferences. Do not change Ollama defaults, direct Luna, persona rights or the storage format. This extends [COM-07 and MODEL-01–05](community.md) with a temporary-only choice.

## Proposed interaction for design review

### Choose a connection

Keep **Connexions aux modèles** in the existing model picker, not in a permanent composer button or a settings-only workflow. Add **Utiliser un modèle avec un abonnement existant.** Tooltip and accessible description: **Choisir un modèle via un programme compatible ACP (Agent Client Protocol).** Show **Connexions ACP** inside the panel without requiring hover. Do not expose a placeholder when no profile qualifies.

List reviewed profiles only. Name the exact model and programs. **Programme installé** requires a local file check against the reviewed version, not execution. Otherwise show **Installation non vérifiée** and setup guidance, not a selectable route. **Connexion au compte non vérifiée** is independent of installation. Inspection and selection launch nothing and make no account or quota probe. Never ask for credentials.

Before applying a temporary choice, present the following visible sections. This example assumes a qualified Codex profile; substitute the actual model, persona and profile facts, never inferred values:

- **Utiliser Codex avec Rook ?** Rook reste votre interlocuteur. Ce choix vaut uniquement pour cette conversation, même si vous en ouvrez une autre. Il prend fin si vous changez de modèle ou quittez Inner World.
- **Données envoyées à OpenAI.** Sur cet ordinateur, l’adaptateur ACP et Codex traitent votre message. À chaque envoi, Codex transmet par Internet à OpenAI les consignes du personnage, votre message et jusqu’à trois échanges récents de cette conversation, même ceux effectués avec un modèle local. Inner World ne transmet ni les autres conversations, ni votre bibliothèque, ni les résumés enregistrés.
- **Compte et quota.** Vérifiez ou changez le compte actif dans Codex avant de le choisir ici. Chaque envoi peut utiliser le quota de votre abonnement ChatGPT. Inner World ne bascule pas sur une clé API ou des crédits payants. Show a locally verified, unambiguous account label for confirmation or block selection. Never imply that this label verifies entitlement. Bind the choice to the account; verify the same account, subscription path and model before disclosing text on each Send. A mismatch requires fresh selection.
- **Conservation des données.** Inner World conserve les échanges terminés dans cette conversation sur votre ordinateur. Show separate **Programme local**, **Fournisseur** and **Métadonnées** lines describing what each retains, for how long, deletion controls and what Inner World cannot erase. Obtain exact, independently reviewed French wording from the qualified profile before enablement. Missing facts block the profile; never promise zero retention by default.

**Utiliser pour cette conversation** applies once. **Annuler** applies nothing. Keep an accessible reminder such as **Modèle · Distant · Cette conversation** and **Via Codex (ACP) · OpenAI · Internet · Quota ChatGPT**, distinct from direct Luna. Show unavailable selections as **Indisponible**, never substitute. Offer **Utiliser le modèle préféré**. Explain unsupported actions in focusable text: **Avec cette connexion, vous ne pouvez pas enregistrer ce choix, rechercher sur le Web ou continuer une réponse.**

### Resolve Web intent before changing routes

Never change the saved Manuel, Assisté or Désactivé preference. Never dispatch through a selection dialog. Disable route changes during a running search or generation until completion or explicit cancellation and cleanup.

| State | Action and result |
| --- | --- |
| Ordinary draft | Preserve it byte for byte. Choosing the connection opens disclosure only. |
| Pending manual confirmation, assisted preview, Web checkbox or intercepted request in Off | Before disclosure show **Une recherche Web est en préparation. Si vous changez de modèle, votre brouillon initial sera conservé, mais les modifications de la question Web seront perdues.** Offer **Revenir à la recherche** or **Poursuivre le changement de modèle**. Preserve both versions until final acceptance. Cancelling either step restores the prior route and pending state, including edits. Accepting discards only the preview and clears the per-message Web choice. Never send. |
| Recognized search with ACP active, including Off | Keep early interception in Assisté and interception on Send in Manuel and Désactivé. **La recherche Web n’est pas disponible avec ce modèle. Envoyer sans recherche transmet votre message et le contexte récent au fournisseur indiqué.** Offer **Choisir un autre modèle**, **Envoyer sans recherche**, **Annuler**. Only explicit activation of the second sends the original visible draft. Enter from the draft focuses the choice, never sends it. Escape cancels. Off still blocks searches and probes. |

Bind pending choices to the original draft, thread, mode and route. Invalidate stale decisions, never replay them. Reconcile this contract with the composer revision before implementation and reopen review for any change.

### Send, stop and recover

**Envoyer** initiates one attempt. Announce progress, expose **Arrêter** immediately and show a completed exchange only on success. Keep the route and original editable draft after failure or stop. Choosing another model never resends. Use a dispatch marker, not a guess based on an error code:

| Evidence | Status |
| --- | --- |
| Prompt definitely not sent, including stop before dispatch | **Votre message n’a pas été envoyé. Votre brouillon est conservé.** |
| Dispatch possible, including timeout | **Réponse indisponible. Votre message a peut-être déjà été transmis et votre quota utilisé. Votre brouillon est conservé.** |
| Stopped after possible dispatch | **Réponse arrêtée. Votre message a peut-être déjà été transmis et votre quota utilisé. Votre brouillon est conservé.** |

Add a known remedy only: **Raccourcissez votre message.** (before launch), **Connectez-vous dans Codex.**, **Compte différent. Choisissez à nouveau la connexion.**, **Impossible de vérifier l’accès avec votre abonnement.** or **Quota de votre abonnement atteint.** Show reset time only when reliable. Offer **Choisir un autre modèle** without exposing raw diagnostics.

### Keyboard, focus and layout

Tab follows visual order. Focus the current choice on picker open, announce the panel title and focus the first connection or setup guidance. Name and describe dialogs for assistive technology. Focus the safe return or cancel action first. No default acceptance. Enter or Space activates only the focused button; consume the event. Escape closes only the innermost layer: disclosure to its invoking row, panel to the connections entry, picker to its opener. On a Web conflict, return to the pending decision and preserve edits.

Announce accepted model and scope and return to the draft without sending. In the draft respect **Envoyer avec Entrée** and Shift+Enter except for intercepted intent. Give **Arrêter** focus on dispatch in the active thread. Announce progress, success, failure and cancellation once. Restore draft focus after cleanup only if still in that thread and no other interaction has taken focus. Never steal focus after a thread change.

Wrap names, grow rows vertically, stack actions and scroll disclosure vertically with visible focus. Keep recipient, quota and decisions reachable without horizontal scrolling. The reminder must leave room for editing; never hide essential text behind a tooltip.

## Required acceptance checks

| ID | Requirement | Evidence required |
| --- | --- | --- |
| ACP-01 | Selection does not grant permission to act in the background. | Record zero starts and zero disclosures on launch, inspection, selection, dismissal, thread changes and restart. Existing preference bytes do not change. |
| ACP-02 | The choice is temporary and thread-specific. | Switch between two Rook threads and Kit. Only the chosen thread changes. Clearing the override or restarting restores inheritance. No change to identity, blocks, drafts or saved history. |
| ACP-03 | Only the intended model receives a bounded turn. | Verify model before sending. With unique markers, capture only persona instructions, current question and the newest contiguous suffix of up to three complete exchanges (8,192 prior bytes; 16,384 total UTF-8 bytes). No summaries, other threads, notes or paths. Reject oversized input before launching. |
| ACP-04 | One complete reply or no new exchange. | Join only assistant text. Save once after successful completion and eligibility recheck. Drop partial, wrong-session, blocked, reset, cancelled and late results. Switching threads never redirects an answer. |
| ACP-05 | Failure cannot change the cost or destination. | Simulate expired login, missing model, quota exhaustion, offline, timeout, malformed output and cancellation at startup and mid-reply. Preserve the draft on recoverable failure. No retry, substitute, API key, purchased credit fallback or silent effort increase. |
| ACP-06 | Chat cannot perform unrelated actions. | Refuse permission requests and tool activity. Independently verify filesystem, network, credential and child-process restrictions with isolated fixtures. A protocol transcript is insufficient. |
| ACP-07 | Normal Community controls stay usable. | Verify Tab order, visible focus, screen-reader names and status, Enter preference, Escape, keyboard stop and recovery. Check long names, narrow reflow at 320 logical pixels, 720×700 and 100/150/200% zoom. Exercise local and direct Luna with fixtures. |
| ACP-08 | Informed selection and recovery. | With three local exchanges, confirm disclosure covers past local text. Test unknown sign-in, changed account, unavailable profile, pre-dispatch failure and post-dispatch timeout. Stop then select Ollama without sending. Switch threads during failure without stealing focus. |
| ACP-09 | No implicit Web transition. | In all three modes test intercepted intent, edited preview where applicable, nested Escape, Enter on confirmation, deliberate ordinary send, and running search. Assert preserved draft, unchanged preference and zero unintended sends. |

## Release gates and open questions

- Follow [both independent UX gates](../../AGENTS.md). Review this flow against the current composer before UI changes. After implementation use the [normal entry point](../guides/community-validation.md) with isolated data and reproducible evidence for success, failure, cancellation, keyboard and zoom. Record explicit verdicts and reopen design review if the contract changes.
- Can the chosen profile prove subscription-only billing, appropriate rights for noncoding chat, bounded retention and isolation? If not, stop before enabling it. An advertised model does not establish entitlement.
- Start with the [offline protocol slice](../adr/0008-acp-client.md). Before any live trial obtain explicit authorization for the provider, synthetic payload, model, quota limit and attempt count. Require independent security review, regression checks, hosted CI and evidence for the actual profile before advertising support.
