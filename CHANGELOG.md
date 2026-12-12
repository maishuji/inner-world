# Changelog

Notable user-facing changes are recorded here. Pre-release notes describe a source preview, not a stable release or compatibility promise.

## [Unreleased]

## [0.1.0-alpha.1] - 2026-12-12

### Added

- **Local Community conversation POC:** talk freely with Rook, a clearly artificial persona, through an existing local Ollama installation. Start with `make run` or `--community-local`. Choose an installed GGUF chat model from the model menu (`qwen2.5:14b` by default); no Library context, tools, automatic model downloads or remote fallback are used.
- **Independent conversation threads:** create, switch and explicitly delete threads, each with its own draft and context. All threads are kept in memory only and are discarded on close, with no automatic archive or restart recovery. Explicitly send or cancel requests; time, context and output are bounded. See the [local POC guide](docs/guides/community-local-poc.md) for limits and data handling.
- **Chat interface:** distinct speaker cards, formatted Markdown replies, immediate pending messages and a visible waiting indicator. Long replies open at their beginning with an option to scroll for more. Enter sends unless disabled; Shift+Enter adds a line. System, Dark and Cherry themes are available.
- **Markdown Library:** browse local notes, search text and reviewed themes, and revisit chronology and session statistics without modifying source notes. Remote theme suggestions are a separate optional action requiring explicit excerpt confirmation; see [Library usage](docs/guides/library-usage.md).
- **Separate scripted Community demo:** use a disposable directory to explore supplied conversations and contact controls without a live model. It is not the free-form POC or a general multi-person environment; see the [demo guide](docs/guides/community-demo.md).

[Unreleased]: https://github.com/maishuji/inner-world/compare/v0.1.0-alpha.1...HEAD
[0.1.0-alpha.1]: https://github.com/maishuji/inner-world/releases/tag/v0.1.0-alpha.1
