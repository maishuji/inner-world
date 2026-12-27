# Repository instructions

## Independent UX review is mandatory

For every user-facing change, including defaults, copy, settings, keyboard behavior, errors and installation journeys, obtain two independent UX specialist reviews. **Both gates are blocking.** The reviewer at each gate must be a UX specialist independent of the author and implementer. Self-review, engineering review, automated checks and owner approval do not replace either review.

1. **Before implementation:** give the specialist the user goal, proposed flow, copy, alternatives, data disclosures, accessibility behavior, failure recovery and acceptance scenarios. Do not start UX implementation until the specialist explicitly approves the design. Reopen this gate if the interaction contract changes.
2. **After implementation:** have the specialist assess the actual implementation against the approved flow, using the normal entry point and reproducible evidence for success, failure, cancellation, keyboard navigation and zoom. Do not mark the work complete, merge or release until the specialist explicitly approves the implemented experience.

Record the reviewer, scope, revision or design reviewed, evidence, limitations, findings and explicit verdict for each gate in the handoff. If a specialist is unavailable, evidence is insufficient, a verdict is missing or a blocker remains, stop at that gate and report what is needed. Resolve findings and request re-review of the revised work. Never infer approval from silence or a previous revision.

Use isolated fixtures by default. See [Community validation](docs/guides/community-validation.md) for the integrated Web journey. Review permission does not authorize live searches, paid turns, installations or changes to user data.
