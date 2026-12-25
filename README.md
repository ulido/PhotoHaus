# PhotoHaus

A modern, lightweight, cross-platform native desktop replacement for **Picasa** — built with **Tauri v2 (Rust + React + TypeScript)** and designed for organizing large photo, video, and collage collections with a calm, approachable interface.

## Highlights

- **Strictly Read-Only Originals**: Original photos and videos are never modified, renamed, or deleted. All albums, custom photo ordering, captions, and non-destructive 90° rotations are stored in a local SQLite database.
- **Crash-Proof Persistent Ordering**: Drag-and-drop album reordering is saved atomically to SQLite (`WAL` + `synchronous=FULL`) with a 50-step Undo stack and optional automatic backups (`VACUUM INTO` + portable JSON).
- **One-Time Picasa Import**: Imports Picasa albums, exact photo ordering, dates, descriptions, captions, non-destructive rotations, and rendered Picasa collages (`.picasa.ini`, `.pal`, `Picasa2/db3`, and `.cxf` + `.jpg`).
- **Built for Large NAS / Local Libraries**: Incremental `dir_mtime` scanning, live detection for pinned & recent folders, priority-queued local WebP thumbnails, offline preview browsing when a NAS is disconnected, and support for JPEG, PNG, HEIC/HEIF, MP4/MOV, and legacy AVI/WMV/MPG/MTS videos.
- **Simple Album Export**: One-click export to USB sticks or folders with sequential order prefixes (`001_...`), baked non-destructive rotations, optional Full HD resizing, and free-space checks.
- **Senior-Friendly UI (German & English)**: Warm, high-contrast Light Mode by default (optional Dark Mode), clear Icon + Text buttons, tabbed **Albums / Folders** sidebar with folder pinning, and a Picasa-style thumbnail zoom slider.
- **Automatic In-App Updates**: Checks GitHub Releases automatically and offers one-click verified updates.

## Download & Install (macOS)

Download the latest Universal macOS `.dmg` (Apple Silicon & Intel, macOS 12 Monterey or newer) from the [Releases](https://github.com/ulido/PhotoHaus/releases) page and drag **PhotoHaus** into your **Applications** folder.

## Local Development

### Prerequisites
- Node.js 20+
- Rust (`rustup`, `cargo`)
- `ffmpeg` / `ffprobe` (optional, for video thumbnails and legacy AVI/WMV/MTS playback)

### Run in Dev Mode

```bash
# 1. Install frontend dependencies
npm install

# 2. Generate a self-contained local sample library (photos, videos, Picasa metadata)
npm run dev:fixture

# 3. Launch PhotoHaus with an isolated dev database
PHOTOHAUS_DATA_DIR=/tmp/photohaus-dev npm run tauri dev
```

### Run Tests

```bash
# Rust backend & integration tests
cd src-tauri && cargo test

# Frontend typecheck & unit tests
npm run typecheck && npm test
```

### Build Locally (macOS Universal)

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
MACOSX_DEPLOYMENT_TARGET=12.0 npx tauri build --target universal-apple-darwin
```
