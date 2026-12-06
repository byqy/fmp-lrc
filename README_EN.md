# fmp-lrc — Lyrics Plugin for FlashMusic

[中文](./README.md) | English

A Rust-based lyrics plugin for [FlashMusic](https://github.com/byqy/FlashMusic) (protocol `api_version = 1`, plugin ID: `lrclib-lyrics`).

## Features

- **Automatic Download for Missing Lyrics**: When switching tracks without lyrics, automatically matches and downloads synced lyrics based on the filename and track duration, with track-switch protection and repeat-request caching.
- **Manual Search & Replace**: Provides a "Download Lyrics" button when no lyrics are present, and a right-click context menu entry ("Search / Replace Lyrics") when lyrics already exist—opening a search modal pre-filled with the filename so you can freely edit keywords and pick a replacement.

## Installation

### Option 1: One-Click `.fmplugin` Install (Recommended)
1. Download the latest `.fmplugin` package from [Releases](https://github.com/byqy/fmp-lrc/releases).
2. **Double-click to install**: Double-click the downloaded `.fmplugin` file to launch FlashMusic and automatically validate, install, or upgrade in place (preserving your settings and enabled state). You can also import it manually via FlashMusic → Settings → **Plugins** → **Import Plugin**.
3. Enable the plugin toggle to start using it.

### Option 2: Build & Package Locally

```powershell
cargo test
cargo build --release
Copy-Item .\target\release\lrclib-lyrics.exe .\lrclib-lyrics.exe -Force

# Package into an importable .fmplugin archive
$stage = ".\target\package\lrclib-lyrics"
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item .\plugin.json, .\lrclib-lyrics.exe, .\README.md, .\LICENSE $stage -Force
Compress-Archive -Path $stage -DestinationPath .\lrclib-lyrics.zip -Force
Move-Item .\lrclib-lyrics.zip .\lrclib-lyrics.fmplugin -Force
```

For local development, you can also create a directory junction with `mklink /J "%APPDATA%\xyz.byqy.flashmusic\plugins\lrclib-lyrics" "<repo-path>"` and click **Refresh** in Settings.

## License

[MIT](./LICENSE)
