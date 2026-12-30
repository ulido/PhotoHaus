<div align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="PhotoHaus icon" width="128" height="128" />

  <h1>PhotoHaus</h1>

  <p>
    <strong>A calm, modern home for your photo library — and a welcoming replacement for Picasa.</strong><br />
    Organize huge photo, video, and collage collections without ever touching your original files.
  </p>

  <p>
    <a href="https://github.com/ulido/PhotoHaus/releases/latest">
      <img src="https://img.shields.io/github/v/release/ulido/PhotoHaus?label=Download%20Latest&color=1d4ed8&style=for-the-badge" alt="Download Latest Release" />
    </a>
    <img src="https://img.shields.io/badge/Platforms-macOS%20%E2%80%A2%20Windows%20%E2%80%A2%20Linux-374151?style=for-the-badge" alt="macOS, Windows, and Linux" />
    <img src="https://img.shields.io/badge/Languages-Deutsch%20%26%20English-059669?style=for-the-badge" alt="German and English" />
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/License-GPL--3.0-4b5563?style=for-the-badge" alt="GPL-3.0 License" />
    </a>
  </p>

  <br />
  <img src="docs/screenshots/01-album-view.png" alt="PhotoHaus main album view with pinned folder, albums sidebar, collages, and timestamps" width="900" />
</div>

---

## Why PhotoHaus?

Many people loved **Google Picasa** because it was fast, simple, and kept photos neatly organized in albums without hiding them inside a complicated cloud library. **PhotoHaus** brings that same calm, straightforward experience to modern Macs — designed from the ground up to be obvious at a glance, even for non-technical users.

### What You Can Do

- **Your original photos are 100% safe** — PhotoHaus is strictly read-only. It never modifies, renames, or deletes your original photos or videos. Albums, photo order, rotations, descriptions, and date corrections are stored safely in PhotoHaus alone.
- **Bring your old Picasa collection with you** — A guided one-time import transfers your Picasa albums, exact photo order, captions, rotations, and collages (including text overlays).
- **Effortless organizing** — Drag and drop photos into any order you like, add photos to albums with one click, pin your favorite folders (such as your iPhone sync folder) to the top, and undo mistakes up to 50 steps back.
- **Fullscreen TV presentation mode** — Plug your laptop into the TV and enjoy your albums edge-to-edge with an album title card, clean caption subtitles, manual click-through or optional slideshow, and zero distractions.
- **Find any memory in seconds** — Search across albums, folders, descriptions, and dates with clearly grouped results, or browse all photos by year, month, or custom date range.
- **One-click USB stick export** — Automatically detects attached USB drives, copies your album in your exact order (`001_…`, `002_…`), applies rotations to the exported copies, and optionally shrinks large photos to TV-friendly Full HD.
- **Built for large libraries & network drives (NAS)** — Tested on collections of 90,000+ photos, automatically detects newly added photos, and lets you keep browsing previews even when your NAS is disconnected.
- **Clean, readable interface** — Clear buttons with both icons and text, warm Light Mode (plus Dark Mode), German and English languages, automatic backups, and one-click in-app updates.

### Screenshots

| Fullscreen TV Presentation | Browse by Date Range |
| :---: | :---: |
| <img src="docs/screenshots/04-presentation-slide.png" alt="Fullscreen TV presentation mode with caption subtitle" width="430" /> | <img src="docs/screenshots/05-timeline-date-range.png" alt="All Photos by Date Range with Year and Month chips" width="430" /> |
| **Categorized Search** | **One-Click USB Stick Export** |
| <img src="docs/screenshots/06-search-categorized.png" alt="Categorized search showing matching albums, folders, and photos" width="430" /> | <img src="docs/screenshots/07-export-usb.png" alt="One-click USB stick album export dialog" width="430" /> |

<details>
<summary>More screenshots (Lightbox &amp; Presentation Title Card)</summary>

| Single-Photo Lightbox &amp; Collage Overlay | Presentation Album Title Card |
| :---: | :---: |
| <img src="docs/screenshots/02-lightbox.png" alt="Single-photo Lightbox with Picasa collage text overlay and controls" width="430" /> | <img src="docs/screenshots/03-presentation-title.png" alt="Presentation mode album title card" width="430" /> |

</details>

---

## Download & Install

Download the installer for your system from the [**Releases**](https://github.com/ulido/PhotoHaus/releases/latest) page:

### macOS (Apple Silicon & Intel, macOS 12 Monterey+)

1. Download the latest `PhotoHaus_…_universal.dmg`.
2. Double-click the `.dmg` file and drag **PhotoHaus** into your **Applications** folder.
3. Launch **PhotoHaus** and choose **Import from Picasa** or **Add Photo Folder Directly**.

> **First-launch note on macOS:** Because PhotoHaus is an independent open-source app without a paid Apple notarization certificate, macOS may show a warning on the very first launch (*"Apple could not verify PhotoHaus"*). Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** (only needed once).

### Windows & Linux (Experimental — Beta Testers Wanted!)

> **Experimental builds:** PhotoHaus is primarily developed and tested on macOS. Windows and Linux installers are currently **experimental** and we are actively looking for beta testers! Your original photos are strictly read-only on all platforms, and if you run into any quirks or issues, please let us know on the [**Issues**](https://github.com/ulido/PhotoHaus/issues) page.

#### Windows (10 / 11, 64-bit — Experimental)

1. Download the latest `PhotoHaus_…_x64-setup.exe` (or `.msi`) installer and run it.
2. *(Optional)* Install `ffmpeg` (e.g. `winget install Gyan.FFmpeg`) if you have iPhone HEIC photos or legacy AVI/WMV videos.

> **First-launch note on Windows:** Because the installer is unsigned, Windows SmartScreen may show *"Windows protected your PC"*. Click **More info → Run anyway** to proceed.

#### Linux (64-bit — Experimental)

1. Download the `.AppImage` (make executable with `chmod +x PhotoHaus_*.AppImage` and run) or the `.deb` package (`sudo apt install ./PhotoHaus_*.deb` on Ubuntu/Debian).
2. *(Optional)* Install `ffmpeg` (`sudo apt install ffmpeg`) for HEIC photos and legacy video formats.

---

## Technical Details & Architecture

<details>
<summary>Expand for architecture, file formats, Picasa compatibility, and storage details</summary>

- **Stack**: Native desktop app built with **Tauri v2** (Rust backend + React 19, TypeScript, Tailwind CSS v3 frontend).
- **Local Database & Durability**: Albums, persistent drag-and-drop ordering, non-destructive rotations (`user_rotation`), captions, date overrides (`user_taken_at`), and Picasa text overlays are stored in a local SQLite database (`WAL` + `synchronous=FULL` + `BEGIN IMMEDIATE` transactions) with a 50-step Undo log and automatic backups (`VACUUM INTO` + portable JSON snapshot).
- **Supported Formats**: JPEG, PNG, HEIC/HEIF (including proper EXIF orientation), TIFF, BMP, GIF, WebP, MP4, MOV, M4V, and legacy AVI/WMV/MPG/MTS videos (transparently transcoded on demand to a local cache when `ffmpeg` is available).
- **Picasa Import Coverage**: Parses `.picasa.ini` (albums, rotations, captions, `text=` / `textactive=` overlays), `.pal` XML album ordering, `Picasa2/db3/*.pmp` columnar metadata, and `.cxf` + `.jpg` collages (handling Windows `$My Pictures` paths and macOS APFS NFD/NFC Unicode normalization).
- **Large Library Performance**: Single-pass resilient SMB scanning, `dir_mtime`-skipping incremental scans, 30-second hot-folder live watching, priority-queued local WebP thumbnails, and polite background EXIF / QuickTime capture-date backfilling.
- **Updates**: Checks GitHub Releases (`latest.json`) and verifies downloaded archives using Minisign signatures before updating.

</details>

## Local Development

### Prerequisites

- Node.js 20+
- Rust (`rustup`, `cargo`)
- `ffmpeg` / `ffprobe` (optional, for video thumbnails, video capture dates, and legacy AVI/WMV/MTS playback)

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

# Regenerate comic showcase library & headless README screenshots (English default; pass -- --lang de for German)
npm run showcase:fixture && npm run screenshots
```

### Build Locally (macOS Universal)

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
MACOSX_DEPLOYMENT_TARGET=12.0 npx tauri build --target universal-apple-darwin
```

## License

PhotoHaus is free and open-source software licensed under the [GNU General Public License v3.0](LICENSE).
