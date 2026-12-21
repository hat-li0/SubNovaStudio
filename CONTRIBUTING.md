# Contributing to SubNova Studio

Thank you for your interest in contributing to **SubNova Studio**. We welcome bug reports, documentation improvements, localization fixes, and feature pull requests.

## License

SubNova Studio is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. By submitting a contribution, you agree that your work will be licensed under the same terms. See [`LICENSE`](LICENSE) for the full text.

## Local Development Setup

Prerequisites:

- **Rust** (stable toolchain via `rustup`)
- **Node.js** (18+) and `npm`
- **Tauri v2 system prerequisites** (WebView2 Runtime and C++ Build Tools on Windows)
- **FFmpeg / FFprobe** (optional, required for track extraction, waveform generation, and soft-muxing)

Install frontend dependencies and run the desktop app in development mode:

```bash
npm --prefix frontend install
npx --prefix frontend tauri dev
```

## Architectural Invariants

Please keep these project invariants intact when opening a pull request:

1. **Zero-Panic Rust lints across all 9 crate roots**: Avoid `unwrap()`, `expect()`, and panicking indexing in production paths across all 7 workspace crates (`crates/subnova-core`, `crates/subnova-db`, `crates/subnova-media`, `crates/subnova-subtitles`, `crates/subnova-ai`, `crates/subnova-research`, `crates/subnova-server`) and both `src-tauri` crate roots (`lib.rs` and `main.rs`). Propagate structured errors instead.
2. **1:1 EN/AR i18n parity**: Every user-facing string belongs in `frontend/src/core/locales.ts` with matching English (`en`) and Arabic (`ar`) keys. Keep zero hardcoded Arabic strings inside `.tsx` components.
3. **Dynamic RTL/LTR direction**: Layouts must adapt cleanly when `dir` switches dynamically between `ltr` and `rtl`. Use logical Tailwind spacing and alignment classes (`ms-*`, `me-*`, `ps-*`, `pe-*`, `text-start`, `text-end`) where appropriate.
4. **No secrets or personal data**: Never commit API keys, `.env` files, local databases, media dumps, or personal filesystem paths. Shared test fixtures live under `tests/fixtures/`.

## Pre-PR Verification

Run these checks before submitting a pull request:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix frontend run typecheck
npm --prefix frontend run build
```

When reporting issues or opening PRs on [GitHub](https://github.com/hat-li0/SubNovaStudio), include your OS version, reproduction steps, and the output of the checks above for code changes.
