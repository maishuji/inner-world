# Carnet Echo

## Getting Started

From the repository root on Linux, run `make run`. It opens the sibling `my-research-repo/brainstorming` directory if present; otherwise, choose a folder in the app. Use `make run NOTES="/path/to/notes"` to open a different folder, or `make run NOTES=` to start without opening one. Without Make, use `cargo run --locked -- /path/to/notes`. To open the separate synthetic Community screen, first create a disposable directory yourself, then run `cargo run --locked -- --community-demo /path/to/existing-temporary-directory`. The command requires exactly one existing directory and never creates it. The screen uses a fixed synthetic persona and scripted opening with three supplied replies; it has no free-text entry and does not contact a provider. Its `community-demo-thread.json` state is stored only in that explicitly selected directory. **Supprimer le fil de démonstration et recommencer** asks for confirmation and displays the exact state-file path. Only **Supprimer** removes that fixture; **Annuler** or closing the dialog leaves it unchanged. The screen resets only after deletion and reopening both succeed. Stop or close the window to end the demo; relaunch with the same directory to reopen its state. This is a temporary fixture, not a claim about archive, provider, notifications, or admission behavior.

Search for a phrase in a Markdown note, add a theme manually, then restart and search for the theme. Use synthetic notes for the first walkthrough.

## Overview

A personal Rust desktop library for answering “Have I explored this before?” without rereading every brainstorming note. The first experiment is finding a note again by a theme you reviewed yourself.

## Installation

Build from source with Rust 1.89 or newer, Cargo, pkg-config and GTK 4 development files. The build was tested with Rust 1.90 and GTK 4.8 on Linux. A desktop display is needed to open the window. No installer or database server is required.

## Usage

Open a folder to browse session cards. Each card shows the title, a short text preview, and any known date or accepted themes. Select a card to read it in **Lecture** (formatted Markdown), or choose **Source Markdown** for the exact contents. Drag the divider to resize the list. Headings, lists, emphasis, quotes, code, and tables render locally. Wide tables can scroll horizontally in the reading pane; links are inert and images are not loaded. Dated sessions are listed newest first; undated sessions remain searchable in their own group. To supply an explicit discussion date, put a `date: YYYY-MM-DD` line in a `---`-delimited header at the top of the Markdown note. The app never uses modification or import time as a discussion date. Choose **Statistiques…** for total sessions, sessions per accepted theme and the latest known date in the selected period. Date bounds are optional and inclusive; a date filter excludes undated notes. Search matches titles, text and accepted themes. Use **Ajouter des thèmes manuellement…**, enter one per line and confirm. Notes are not modified. Assignments live in the user data directory under `carnet-echo/themes.json`, keyed by source path and content fingerprint. Moving or editing a note invalidates the association. If the theme file cannot be read, Carnet Echo warns you and keeps note browsing and text search available without it. It does not overwrite unreadable metadata.

For remote suggestions, select text and choose **Proposer des thèmes…**. The preview starts with the selected text from the active view. Select from **Source Markdown** if you want to send the original markup. If nothing is selected, paste an excerpt into the empty preview; confirmation stays disabled until it contains text. Confirm only the text you want to send. This requires Linux Bubblewrap at `/usr/bin/bwrap`, the pinned Codex CLI 0.173.0 installation, a compatible file-backed ChatGPT login, and Internet access. In the review dialog, check only the themes to add and edit their labels if needed. No theme starts checked. Cancelling leaves existing themes unchanged. To remove an accepted theme from a note, use **Gérer les thèmes associés…**, uncheck it, and save. There is no API-key fallback. See the [isolation and validation notes](docs/architecture/poc.md) for what is and is not isolated.

## Development / Testing

GitHub Actions runs core tests on Rust 1.89.0 (the declared MSRV) and 1.90.0, plus desktop formatting, check, lint and test gates on Ubuntu 22.04. Ignored GTK binary tests run one at a time in separate D-Bus/Xvfb sessions; this exercises GUI test behavior in a virtual display and is not validation of a real Debian desktop login. Pull requests and pushes to `main` or `feat/**` run without path filters so required statuses are not skipped. Feature pushes also let workflow changes run before reaching the default branch. See [CI](.github/workflows/ci.yml) for the exact commands and dependencies.

See the [documentation index](docs/README.md) and [community development decision](docs/adr/0004-community-slices.md) for the planned Community, Workshop and discovery work; the current Community screen is only a disposable synthetic fixture, not a contact or delivery implementation. See the [architecture and implementation sequence](docs/architecture/poc.md) for boundaries, tests and open choices. Run `cargo test --locked`, `cargo fmt --check` and `cargo clippy --locked --all-targets -- -D warnings`. For core-only tests without GTK, run `cargo test --locked --no-default-features`. GTK tests initialize GTK on their test thread, so run each ignored GUI test in a separate Cargo invocation; a generic `--ignored` run fails when separate tests initialize GTK on different threads, and `--test-threads=1` does not avoid that. With a desktop display, run the Community reply-handler test with `cargo test --locked --bin carnet-echo community_ui::tests::reply_button_handler_persists_choice_for_reopening -- --ignored --exact`. Run the library review-flow test separately with `cargo test --locked --bin carnet-echo library_ui::gtk_tests::confirmed_excerpt_and_review_survive_restart -- --ignored --exact`; it uses a fake provider and does not send anything over the network. Set `CARNET_ECHO_LIVE_GUI=1` only when intentionally exercising the library GUI with real Codex; that opt-in sends one synthetic excerpt and uses ChatGPT subscription quota.

To characterize the normal binary rather than the test harness, build with `cargo build --locked`, then run `python3 tests/desktop_launch.py` on a graphical desktop with Python GI and AT-SPI 2 introspection available. It uses synthetic notes and temporary user data, searches an existing theme, adds another through the UI and verifies both after process restart. It never clicks the remote suggestion action. This is not a notification, login or network-isolation test. Run `python3 tests/community_demo.py` separately to exercise the normal Community demo across process restart, verify cancel preserves its file, and confirm reset. `cargo test --locked --test community_restart` checks fixture persistence and deletion in fresh headless subprocesses without a display.

## Contributing

Keep personal notes outside this repository. Use synthetic examples for tests; distinguish proposed design from verified behavior.

## License

No license has been selected.
