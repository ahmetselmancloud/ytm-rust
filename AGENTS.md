# ytm-rust: project rules

**Purpose:** The YouTube Music app for Windows that Selman uses every day. It must not stutter. Replaces the Electron-based YouTube Music Desktop App.
**Stack:** Rust, `tao` (windows), `wry` (WebView2), `ureq` (lyrics and update requests). Features and file structure: `README.md`.

## Commands
- Test: `cargo test` (real request to YouTube: `cargo test -- --ignored`)
- Install or update: `install.ps1` with the app closed
- Live inspection: start it with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9334`. Point `LOCALAPPDATA` to a test folder to leave the real session alone.

## Rules
- `src/page.js` only listens to events. Never add a `MutationObserver` or polling to the page: they made the old app stutter.
- Themes are CSS only. No `backdrop-filter`, blur or animations. Colours, fonts and corners live in `src/themes.css`; how the page uses them lives in `src/page.css`.
- `Gündüz` (Daylight) is the hardest theme, because YouTube hard-codes white text in places. Check home, search, artist, playlist, menu and player pages in it after any theme change.
- Both web views must use the same `BROWSER_ARGS`, otherwise the second one does not open.
- `ureq` with `native-tls` needs `RootCerts::PlatformVerifier`, otherwise every HTTPS request fails with a certificate error.
- Processes started from the Claude desktop app may see a private copy of AppData. Installing and using the real session are done from Selman's own terminal.
- Everything on GitHub (README, releases, commits) is written in English. The app's interface is in English by default with Turkish as an option: every text in the code has both versions.

## Data safety for sub-models
- **Level 1 (never shared with any sub-model):** `%LOCALAPPDATA%\ytm-rust` (Google session cookies), `.env*`, `CLAUDE.local.md`
- **Level 2:** `src/`, `README.md`, this file
- **Level 3:** only anonymous snippets without paths or project names

## Release
- Repository: `ahmetselmancloud/ytm-rust` (public). Raise the version in `Cargo.toml`, then publish a GitHub release tagged `v<version>` with `ytm-rust.exe` attached.

## Status (2026-12-17)
- 0.2.0: five themes next to the original look.
- 0.3.0 (never released on its own): settings panel on `Ctrl+T` with themes, downloads to the PC and the version. HTTP/3 is off because library downloads were faster over TCP.
- 0.4.0: mini player, keeps playing when closed, continues where it stopped, sleep timer, global shortcuts, start with Windows, updates from the GitHub releases, English interface.
- The page starts the reopened song by itself, sometimes with an advert much later. `silent` in `src/page.js` pauses it until the user acts; do not replace that with a time limit.
- The player cannot be stopped while it loads the next song, so the sleep timer stops half a second before the end.
- Open: measure the old app against this one again (see Performance in `README.md`). Accept the "leave site?" dialog in the script, otherwise runs hang.
- **Next step:** feedback from a few days of use.
- Downloads to the PC come from the separate project `youtubemusic-downloader`. The app starts it through `ytm-downloader.cmd` next to `ytm-rust.exe` and talks to it over stdin and stdout (`src/downloader.rs`). The switch in the settings is hidden when that file is missing.
