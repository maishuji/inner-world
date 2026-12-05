# Debian desktop invitations — Product Requirements Document

Status: Draft (M3), dependent on the [community requirements](community.md). The examples specify desired behavior; neither desktop integration nor compatibility with the owner’s session is assumed.

## User and outcome

The owner may opt into occasional invitations during their Debian graphical session. An invitation points to an existing local thread. It is not permission to generate a turn remotely, disclose a conversation or start a service at system boot.

## Requirements and acceptance examples

| ID | Requirement | Given / When / Then |
| --- | --- | --- |
| DSK-01 | Graphical-login startup is off by default and independent of manual launch. Opting in starts quietly. | **Given** a fresh install, **when** the owner logs in graphically, **then** no invitation listener, window or banner starts. Repeat after opt-in with an empty queue: delivery becomes available without presenting a window, startup banner or provider request. |
| DSK-02 | Check current permissions at delivery and activation. Require per-persona interruption permission; respect mute, quiet hours and the community block (COM-03), including relays. | **Given** a queued local invitation, **when** permission is revoked, the persona is muted or blocked, or quiet hours begin before delivery, **then** no banner or sound occurs. If an already displayed invitation is clicked after a block, it does not open the thread. Muting alone still allows voluntary in-app reading. |
| DSK-03 | Hide previews by default on every desktop surface, including history. Keep locked-session content private even if unlocked previews are enabled. | **Given** distinctive text in the nickname, topic and message, **when** an eligible invite arrives with defaults, **then** none of those strings appears in the banner, lock screen or notification history. If lock-screen redaction cannot be assured, withhold detailed notifications rather than expose text. |
| DSK-04 | One eligible invitation opens its exact local thread once, without an archive or network connection. | **Given** two threads, no library, no network and an invitation for the second thread, **when** the owner activates it twice and restarts the app, **then** only the second thread opens, once; no duplicate invitation, window or archive entry appears. |
| DSK-05 | Explicit Quit stops delivery for this session; disabling login startup persists. Neither action authorizes a fallback sender. | **Given** startup enabled, **when** the owner quits and another invitation becomes due, **then** nothing is delivered until deliberate relaunch or the next opted-in login. Disable startup and log out and back in: delivery stays off, while manual launch still works. |

## Actual-target acceptance gate

Use a scripted local invitation for repeatable eligibility and routing checks. Then repeat DSK-01 through DSK-05 on the owner’s **actual Debian graphical login**: record Debian version, desktop/session type, notification settings and observed outcomes, including lock/unlock, notification history, click routing, restart and the next login after opt-out. Use synthetic text for the privacy check. Record unsupported actions or surfaces explicitly; if privacy cannot be verified, keep previews hidden. A mock notification sink or headless pass does not establish desktop acceptance. The autostart and notification mechanisms remain implementation decisions.
