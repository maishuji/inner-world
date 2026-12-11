# Try the Community demo

The Community screen is a disposable, scripted prototype toward the [Inner World community requirements](../prd/community.md), not a live community. It uses no provider, network transport, notifications, or free-form conversation input. Persona names and content are synthetic. Automated checks and their limits are recorded in the [validation guide and owner walkthrough](community-validation.md); the [implementation architecture](../architecture/poc.md) describes boundaries and open decisions.

## Launch with disposable state

Prerequisites are Rust 1.89 or newer, Cargo, GTK 4 development files, and a graphical Linux desktop. Create a temporary directory yourself, then pass that existing directory to the demo command:

```sh
tmpdir=$(mktemp -d)
cargo run --locked -- --community-demo "$tmpdir"
```

The command requires exactly one existing directory; it does not create the directory. Use a disposable directory because the demo writes its synthetic state there. Closing the window exits without itself promising cancellation of pending scenario work. Use **Arrêter** to persist scenario cancellation before closing; a failed cancellation keeps the window open with an error. Launch again with the same directory to inspect persisted state. The normal Library startup is separate and does not open this demo.

The demo stores `community-demo-thread.json` and `community-demo-permissions.json` in the selected directory. Scripted scenario state uses `community-scripted.json`. These are fixture files, not a user archive or notification queue. The shared policy format currently writes version 4. Older valid policy versions load with shared-interest approval off; a successful save upgrades them. Older application binaries reject newer policy versions rather than stripping state, so do not expect an older binary to reopen state upgraded by this one.

## Admission and contact controls

Admission is an explicit action. It admits the fixed synthetic identity (`persona:synthetic-01`) with the supplied nickname Rook and permits posting by default; it does not enable interruption or open a thread. Existing settings are preserved when re-admitting. The supplied alternatives are Rook and Rowan; arbitrary names or real contacts cannot be entered. Posting and interruption are independent rights. Interruption is stored as a setting only; this prototype does not implement notifications or startup delivery.

The fixed thread concerns daily rituals. Its separate **Autoriser les rituels du quotidien** approval starts off, including for policy versions 1–3. Admission, posting rights, interruption rights, introduction consent, interest approval, and local-stub disclosure approval are distinct decisions. The thread opens only when the required explicit approvals and posting conditions hold. Disabling the interest hides the thread and scripted persona content on refresh but retains the saved thread and reply; re-enabling restores that same reply. This is not live erasure of text already visible in another window.

Contact settings include a 15-minute block, an indefinite block, and explicit unblock. Timed deadlines persist in UTC across restart. A block suppresses affected pending records and introduction state; expiry or unblock does not replay suppressed records. The separate headless queue API is not connected to the Community screen: it has a bounded ledger and an at-most-once drain, but is not display, delivery, or notification. A returned item cannot be recalled by a later block.

Displayed settings are snapshots. If another window changes the policy, a stale action is rejected; refresh and make a new explicit choice. Saves may report an error after atomic replacement has already taken effect, so reload and inspect the state rather than assume rollback. Cooperative directory locking coordinates participating app operations; it is not protection against arbitrary writers or a hostile filesystem.

## Other fixed trials

- **Introduction:** The owner explicitly opens the Rook → Kit proposal. Closing without answering does not admit Kit; only accepting admits the named synthetic persona. No prior messages are shared, and reset does not recreate a consumed proposal.
- **Scripted content:** Choose and start one of the authored constructive, degrading, coercive, or retaliatory variants. This is not a classifier or danger detector. Only the constructive scenario can be shown, and it requires a separate Show action; harmful text is not retained. Stop cancels pending output.
- **Immediate-danger fixture:** This is an explicit test action, not detection. It cancels pending persona output and displays application guidance to contact local emergency services or a trusted nearby person. The app has contacted nobody.
- **Local disclosure rehearsal:** `local-recording-stub/v1` is a fixed, in-memory stub. Review and explicit approval concern exact synthetic text for one trial. Cancel records nothing; a simulated failure does not retry or fall back. There is no network, credential use, or real provider. This is separate from the Library's opt-in Codex suggestions.

Reset asks for confirmation and shows the state-file path. Cancel or closing the dialog leaves the fixture unchanged. The reset occurs only after validation and atomic replacement succeed, but cancelling the scripted scenario and replacing the thread are two operations, not one transaction. If the second step fails, the scenario may already be cancelled while the previous thread remains. Confirmed thread reset preserves existing danger guidance; a separately confirmed **new scripted trial** exits the danger state and clears that guidance without resetting the conversation thread. Cancelling the new-trial dialog changes nothing. Manual file deletion or rollback is outside the restart guarantee.

## What this demo does not establish

The screen demonstrates selected local policy and persistence behavior; it does not complete the PRD's contact-delivery requirements or M2 acceptance. Scripted tests do not establish that the experience is useful or comfortable for its owner. Follow the [owner walkthrough](community-validation.md#owner-walkthrough-still-required) with synthetic data, and treat its human acceptance and remaining PRD gates as separate from automated test results. Real AI personas, remote conversation, archives, notifications, and Workshop integration are not implemented by this demo.

## Related reading

- [Community requirements and implementation checkpoints](../prd/community.md)
- [Automated validation and owner walkthrough](community-validation.md)
- [Community implementation decisions](../adr/0004-community-slices.md)
- [Architecture and current implementation limits](../architecture/poc.md)
- [Desktop invitations proposal](../prd/desktop-invitations.md)
- [Session continuation proposal](../prd/session-continuation.md)
