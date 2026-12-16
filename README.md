# ytm-rust

A lightweight YouTube Music desktop app for Windows. It is written in Rust and uses the web engine that comes with Windows (WebView2) instead of Electron, so the whole app is a single 1.6 MB file.

![The home page in all six looks: Original, Velvet, Vinyl, Polar, Console and Daylight](docs/themes.jpg)

## Why?

YouTube Music has no official desktop app. The Electron app I used stuttered while scrolling and opened off screen after I unplugged my external monitor. This app was written to fix those two problems.

## Features

- **Opens on the right screen.** It remembers its size and position. If that monitor is gone, the window moves to one you can see.
- **Six looks.** The original YouTube Music design and five themes, each with its own colours, font and corner shapes. The lyrics window, the mini player and the Windows 11 title bar follow the theme.
- **Synced lyrics.** A separate window follows the song line by line. Click a line to jump to it.
- **Lyrics window settings.** Text size, "always on top" and the window position are remembered.
- **Mini player.** A small window that stays on top, with the cover, the song, its position and the main buttons.
- **Continues where you left off.** It opens with your last song at the same second, paused.
- **Keeps playing when closed** (optional). The window closes, the music goes on and an icon next to the clock brings it back.
- **Sleep timer.** Stops after 15 to 90 minutes or at the end of the song.
- **Shortcuts that work everywhere** (optional). Change, pause or like a song and set the volume from any program.
- **Updates itself.** When a new version is out, the settings show a button that installs it.
- **Fits into Windows.** It shows up in the media controls, supports full screen and runs only one copy at a time.
- **Stays focused.** Links that leave YouTube Music or the Google sign-in pages open in your normal browser.

The app is in English and can be switched to Turkish in the settings. YouTube Music itself uses the language of your account.

<img src="docs/settings.png" alt="The settings panel next to the mini player in all six themes" width="720">

## Themes

Open the settings with the sliders button at the top right, or press `Ctrl+T`.

| Theme | In Turkish | Look |
|---|---|---|
| Original | Orijinal | YouTube Music as it is |
| Velvet | Kadife | Burgundy and rose, serif headings, floating player bar |
| Vinyl | Plak | Warm brown and amber, narrow lettering |
| Polar | Kutup | Navy and ice blue, crisp corners |
| Console | Konsol | Black and green, monospaced, square corners |
| Daylight | Gündüz | Light background, crimson accents, floating player bar |

<img src="docs/lyrics.png" alt="The lyrics window in all six themes: the current line is centred and the sung words are highlighted" width="720">

## Install

### Ready-made file

1. Download `ytm-rust.exe` from the [latest release](../../releases/latest).
2. Put it in any folder and run it.
3. Sign in to your Google account with the button at the top right.

The file is not signed, so Windows SmartScreen may warn you the first time. Windows 11 includes WebView2. On Windows 10 you may have to install it [from Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

### From source

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools. With the app closed, run:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

The script builds the app, installs it to `%USERPROFILE%\.cargo\bin` and adds **YTM Rust** shortcuts to the desktop and the Start menu. Run the same command to update.

## Usage

| Action | How |
|---|---|
| Open the settings | Sliders button at the top right, or `Ctrl+T` |
| Open or close the lyrics window | Lyrics button in the player bar, or `Ctrl+L` |
| Jump to a line of the song | Click the line in the lyrics window |
| Change the lyrics text size | `A−` / `A+` in the lyrics window |
| Keep the lyrics window on top | **On top** in the lyrics window |
| Open or close the mini player | Mini player button in the player bar, or `Ctrl+M` |
| Move the mini player | Drag it anywhere except its buttons |
| Pause or play from any program | `Ctrl+Alt+P` |
| Previous or next song from any program | `Ctrl+Alt+←` / `Ctrl+Alt+→` |
| Change the volume from any program | `Ctrl+Alt+Page Up` / `Ctrl+Alt+Page Down` |
| Like the song from any program | `Ctrl+Alt+L` |
| Bring back a window that is off screen | Start the app again |

The shortcuts for any program are off until you switch them on in the settings.

## Performance

Compared with the app it replaces (YouTube Music Desktop App 2.0.12, a custom build with lyrics added): the same scroll on the home page, clean profile without signing in, 144 Hz display, 15 December 2026. Averages of 4 valid runs for the old app and 5 for version 0.1.0 of this one:

| During about 7 seconds of scrolling | Old app | ytm-rust |
|---|---|---|
| Total time in long tasks | 2205 ms | 400 ms |
| Frames longer than 50 ms | 14.5 | 5 |
| Longest frame | 328 ms | 185 ms |

Memory use is similar (700–800 MB) because both use a Chromium-based engine.

**These numbers are not confirmed yet.** When version 0.1.0 was measured again on 16 December in a slightly larger window, its long tasks added up to about 2,400 ms instead of 400 ms. The old app had no valid run that day, so the difference between the two apps still has to be measured again.

Themes add little. On 16 December, averages of 4 runs each, taken in turns:

| Total time in long tasks | |
|---|---|
| Version 0.1.0 | 2430 ms |
| Version 0.2.0, original look | 2308 ms |
| Version 0.2.0, Velvet | 2429 ms |
| Version 0.2.0, Daylight | 2654 ms |

## How it works

| File | Purpose |
|---|---|
| `src/main.rs` | Windows, messages between them, and which addresses open inside the app |
| `src/placement.rs` | Saves the window position and fits it to a visible screen |
| `src/lyrics.rs` | Fetches lyrics from YouTube, parses them and caches them for 7 days |
| `src/page.js` | The only script added to YouTube Music: player events, the buttons and the settings panel |
| `src/themes.css` | Colours, fonts and corners of each theme |
| `src/page.css` | Applies a theme to the YouTube Music page |
| `src/settings.css` | The settings panel |
| `src/downloader.rs` | Starts an optional, separately installed downloader (`ytm-downloader.cmd` next to the program) and passes messages between it and the page |
| `src/lyrics.html` | The lyrics window |
| `src/mini.html` | The mini player |
| `src/events.rs` | The icon next to the clock and the shortcuts that work everywhere |
| `src/update.rs` | Installs new versions from the GitHub releases and starts the app with Windows |

To add a theme, add a block to `src/themes.css` and its name to `THEMES` in `src/page.js`.

Your session, lyrics, settings and last song stay on your computer, in `%LOCALAPPDATA%\ytm-rust`. At every start the app asks GitHub for the latest version number; it sends nothing about you.

## Development

```powershell
cargo test
```

`cargo test -- --ignored` also runs the test that sends a real request to YouTube. The development rules are in [AGENTS.md](AGENTS.md).

## Known limits

- YouTube only provides the time of each line. The word highlighting is an estimate based on word length.
- Lyrics come from undocumented YouTube addresses. If YouTube changes them, lyrics need an update.
- Themes depend on the current YouTube Music page. If YouTube redesigns it, parts of a theme may stop applying until they are updated. The original look is not affected.
- Right after the start, the media keys on the keyboard cannot start the reopened song. Start it once in the app or with `Ctrl+Alt+P`.
- There is no Discord or Last.fm support.

## License

[GPL-3.0](LICENSE). The code that finds and parses lyrics was adapted from the lyrics feature developed for [ytmdesktop](https://github.com/ytmdesktop/ytmdesktop), originally contributed by ShorMeneses and Nactrimo.

YouTube and YouTube Music are trademarks of Google LLC. This project is not affiliated with Google.
