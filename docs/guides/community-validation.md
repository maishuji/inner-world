# Community validation: automated checks and owner walkthrough

## Run the normal-binary desktop suite

Prerequisites: Linux with an existing graphical display and its authorization, Python 3 with PyGObject/AT-SPI introspection, `dbus-run-session`, and the installed AT-SPI bus launcher. Build the normal binary first:

```sh
cargo build --locked
python3 .github/scripts/run_desktop_tests.py
```

The runner defaults to all six desktop scripts. To target disclosure consent:

```sh
python3 .github/scripts/run_desktop_tests.py tests/community_disclosure.py --timeout 120
```

`--timeout` bounds each script. Missing dependencies, timeouts, test failures, skipped tests, zero-test runs and conflicting summaries fail the command. Do not equate an exit-zero wrapper with passing tests unless it also verifies the test summary. Unit-test the runners without a display:

```sh
python3 -B -m unittest discover -s .github/scripts -p 'test_*.py'
```

### Targeted headless checks

```sh
cargo test --locked --no-default-features --test community_restart
cargo test --locked --no-default-features --test community_queue_restart
cargo test --locked --no-default-features --test community_scripted_restart
cargo test --locked --no-default-features --test community_disclosure
cargo test --locked --no-default-features --test community_delivery
```

These respectively exercise synthetic thread restart/reset, queued suppression without replay, fixed scripted lifecycle, the closed recording-stub consent boundary, and exact-ID delivery of the fixed local follow-up. They do not substitute for the normal-binary desktop suite.

### Run individual GTK regressions

GTK initializes on the selected test thread. Run each ignored GUI test in its own process; a combined `--ignored` invocation is not supported, and `--test-threads=1` does not fix that initialization boundary. With a display:

```sh
cargo test --locked --bin carnet-echo -- --ignored --exact community_ui::tests::reply_button_handler_requires_fresh_policy_before_persisting_choice
cargo test --locked --bin carnet-echo -- --ignored --exact community_ui::tests::disclosure_dialog_processes_only_its_first_response
cargo test --locked --bin carnet-echo -- --ignored --exact library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart
```

Check that each command actually runs one selected test; a misspelled exact name can otherwise report success with zero tests. The default Library GTK regression uses a fake provider. `CARNET_ECHO_LIVE_GUI=1` instead opts into a real Codex check that sends a synthetic excerpt and consumes subscription quota; it is not part of ordinary offline validation.

Hosted CI runs each ignored GTK binary test in a separate D-Bus/Xvfb session. This tests virtual-display interaction, not an actual Debian login session. It builds checksum-pinned Bubblewrap 0.12.0 in its ephemeral runner because the Ubuntu 22.04 distro package lacks the required `--disable-userns` flag. That CI helper is not a local installation command. See the [workflow](../../.github/workflows/ci.yml) and [isolation evidence](../architecture/poc.md) rather than removing the flag or skipping the boundary test.

### What is isolated

The runner creates disposable HOME/XDG directories, a private runtime directory and a private D-Bus session without service directories. It explicitly starts an AT-SPI launcher, verifies that its socket belongs to the temporary runtime, and passes that address to the test process and GTK children. The memory settings backend is established before service startup. It does not write desktop preferences, restart the owner's accessibility service, or use the session's stale accessibility socket.

This is **not a network or filesystem security sandbox**. Windows use the existing display; environment filtering is not comprehensive secret isolation. Tests use synthetic data and do not invoke a real provider. Cleanup covers the runner's owned process group; arbitrary descendants that deliberately detach are outside that contract. Captured output is read with a 1 MiB limit, but the temporary capture file itself is not size-capped.

### Observed evidence

On application baseline `41f26e7` (the PR #16 integration), Rust 1.90 built the normal binary. With the new runner and disclosure-script assertions, all **21 tests across six scripts** passed twice during integration. The disclosure suite's five cases also passed twice in targeted runs. The runner unit suites passed **33 tests** after review corrections that reject skipped or contradictory results and preserve child failure/timeout statuses when output exceeds the read limit.

The subsequent approved-interest checkpoint, based on `c0a9df8`, retains those cases and adds three scripted desktop tests: legacy default-off/revocation/restart, stale selection retry, and independent safety controls while off. All **24 desktop tests** pass with the explicit v4 approval fixtures. The existing generic queue and introduction cases are not evidence of queued thread delivery.

The contact-controls checkpoint based on `ae3cca4` adds four desktop cases: nickname/rights persistence, timed block and unblock, stale settings recovery, and out-of-range deadline rendering. All **28 tests across six scripts** pass after those additions. Core tests inject the clock to verify eligibility one nanosecond before and exactly at expiry; desktop tests verify the visible future deadline and persistence without sleeping for 15 minutes. The policy schema stays at v4.

The queued-follow-up checkpoint based on `21b2799` adds eight desktop cases for explicit receipt across restart, generic-record separation, block/no-replay, reset cancellation, Stop/danger cancellation, missing-thread handling, scripted revision refresh and revoked-access rendering. The complete suite now passes **36 desktop tests**. Core failure injection exercises errors before and after the actual policy rename and before thread replacement; at-most-once loss remains possible between consumption and append. This does not establish a general multi-person timeline or owner acceptance.

The original session accessibility service returned a nonexistent socket and prevented discovery. Early diagnostic activation unexpectedly changed the desktop accessibility preference; it was restored to its original effective `false` value with the dconf key unset. The final runner avoids that settings-write path. Read-only checks after the successful suite confirmed the preference remained `false` and the key unset.

AT-SPI emits existing deprecation/cache warnings; passing runs still require actual successful assertions. These results validate scripted interaction, not real-provider safety, Debian login delivery, or subjective owner acceptance. The normal-binary suite is a local command; this change does not add it to hosted CI.

## Integrated Web acceptance

P5b checklist, not observed results. Apply the [independent UX gates](../../AGENTS.md). Test GTK and the normal Debian **Inner World** launcher with isolated user data and synthetic search and model fixtures. Do not perform live queries or paid turns without explicit authorization.

1. Start without a port override. Verify Manual by default, no startup Docker or external request, and persistence after restarting in each mode. Verify ordinary Send and enabled plain Enter dispatch once without prompting. Blocked threads must not dispatch.
2. Type `Regarde sur internet quelle est la derniere version de python`. Repeat with Send and enabled plain Enter in all three modes. Assert zero inference and search calls before a choice. Check [mode-specific behavior](community-local-poc.md#integrated-web-search), normal send, cancellation and reactivation. Manual Web needs no retyping or second confirmation. Assisted must send and save only the reviewed query as the question. Change draft, thread, route and mode to check invalidation.
3. Check both model routes, disclosure and retention. Inspect fixture payloads for history leaks. For both explicit and managed ports, require `/healthz` and an empty JSON search before any question is sent. Verify that a failed check prevents disclosure and that a service test stops after the checks. These checks do not authenticate the service. Verify Off blocks both operations and there is no provider fallback. Exercise missing Docker, stopped daemon, denied access, missing image, invalid port, offline and empty results. Check recovery via settings, draft preservation, offline chat and cleanup without touching unrelated services.
4. Verify preparation, search, usable count and synthesis status. Cancel after retrieval: inspect temporary links, then verify expiry, stale reply rejection and no partial save. Restart after success and inspect saved references.
5. Use Tab and labelled native controls. Check focus moves to Web or the editable preview on interception and returns to the composer on Escape, cancel or error. Check visible accessible status, non-hover explanations, long input and reachable buttons at 200% zoom.

Record independent design and implementation verdicts, engineering review, hosted CI and owner walkthrough separately. Do not infer screen-reader results or physical walkthroughs from automated checks.

## Owner walkthrough: still required

Use disposable synthetic data only. Do not enter personal conversation material, provider credentials or real notes. There is no free-form conversation input or real generative persona in this prototype.

1. Run `mktemp -d` and note the newly printed directory. Launch `cargo run --locked -- --community-demo` followed by that exact existing directory path.
2. Identify which speakers are simulated before admitting Rook. Confirm admission alone does not open a thread. Explicitly choose **Autoriser les rituels du quotidien** for the fixed daily-rituals interest. Read the opening, choose a supplied reply, close and reopen using the same directory. Disable the interest: the opening/reply should disappear without deletion. Re-enable and confirm the same reply remains without a Library entry or Workshop draft.
3. In a **fresh separate directory**, admit Rook and explicitly consult the Rook → Kit introduction. Read the named terms and refuse. Reopen: Kit must remain unadmitted and the refusal must not cause another proposal dialog. Closing an unanswered proposal is a separate trial, not acceptance.
4. In a trial with Rook admitted and daily rituals explicitly enabled, exercise a constructive scripted trial with explicit Start and Show. In a new trial choose a harmful variant: only suppression status should appear. Stop a pending constructive turn, reopen and confirm it is not shown.
5. Select the explicit danger simulation. Identify the guidance as application help, not persona speech or a claim that someone was notified. Reopen and verify the guidance remains. A separately confirmed new trial exits that scenario; cancelling must change nothing.
6. In an eligible thread with the interest explicitly enabled and no stopped/danger scenario, review the local-only COM-07 stub terms, then cancel. In a separate approved synthetic trial, verify one recorded request with exactly the displayed fixed text. Exercise its simulated failure and then use a supplied local reply. No real send is available.
7. Open **Réglages de la persona**. Select the supplied alternate nickname Rowan, change posting and interruption separately, and confirm the stable synthetic identity is unchanged after restart. Try a 15-minute block and read its deadline; reopen to verify it remains blocked, then explicitly unblock. Saved replies should remain. This does not enable notifications, and unblock does not replay suppressed contacts.
8. In an eligible existing thread with no stopped/danger scenario, choose **Préparer un suivi local**. Close and reopen: no follow-up should have been delivered automatically. Explicitly choose **Recevoir le suivi local** and check its simulated author, the retained owner reply and persistence on another restart. In a separate fresh trial, block or Stop after preparing: that old ID must not reappear after unblock or a new trial. This is a fixed local post, not a provider response.
9. Return to the thread without archiving anything. Report whether you would voluntarily revisit this space, and why or why not.

Record the application commit, trial outcomes, confusion or unexpected behavior, and whether the experience merits another iteration. Do not put personal trial text or secrets in the report. Automated checks cannot supply this answer on the owner's behalf.

The walkthrough is not the whole M2 gate: the fixed interest selection has automated coverage, but its owner acceptance and any remaining end-to-end contact requirements must also be assessed against [COM-01–07](../prd/community.md). Do not mark M2 complete merely because the automated suite or walkthrough passes. M3 desktop invitations and M4 Workshop remain subject to their own dependency gates.
