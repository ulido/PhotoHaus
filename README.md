# PhotoHaus

Modern, lightweight, cross-platform native replacement for **Picasa** — built with **Tauri v2 (Rust + React/TypeScript + Tailwind CSS v3)** and designed specifically for managing a large (~2 TB) NAS photo/video/collage library with a calm, senior-friendly German-first interface.

## Core Principles
- **Strict Read-Only Originals**: Original files on the NAS are never modified, renamed, or deleted. All album orders, captions, and non-destructive 90° rotations are stored strictly in a local SQLite database.
- **Crash-Proof Persistent Ordering**: SQLite in `WAL` + `synchronous=FULL` mode on the local SSD + 50-step persistent Undo log + automatic atomic backups (`VACUUM INTO` + human-readable JSON) into a separate `_PhotoHaus_Backup/` folder.
- **Complete Picasa Import**: Imports `.picasa.ini`, `.pal` XML album orders, `Picasa2/db3` `.pmp` tables, and rendered Picasa collages (`.cxf` + `.jpg`, with macOS NFD ↔ Windows NFC normalization and automatic album linking).
- **2016 Intel MacBook Pro (macOS 12 Monterey+) Ready**: Compiles as a Universal macOS binary (`x86_64` + `arm64`), targets Safari 15.6 / macOS 12 `WKWebView`, caps thumbnail concurrency for quiet thermals, and supports bundled `ffmpeg`/`ffprobe` sidecars for legacy AVI/WMV/MPG/MTS videos.

## Local Development

```bash
# 1. Install frontend dependencies
npm install

# 2. Generate a local offline dev photo library (combines real testdata/ collages + synthetic photos/videos/Picasa metadata)
npm run dev:fixture

# 3. Run PhotoHaus with an isolated dev database (never touches your real library!)
PHOTOHAUS_DATA_DIR=/tmp/photohaus-dev npm run tauri dev
```

## Automated Tests

```bash
# Rust backend & integration tests (includes real testdata/ collages, crash recovery, offline NAS & SHA-256 read-only checks)
cd src-tauri && cargo test

# Frontend TypeScript & unit tests
npm run typecheck && npm test
```

## Building a Universal macOS Release (Intel 2016 MBP + Apple Silicon)

```bash
# One-time setup on Apple Silicon dev Mac:
rustup target add x86_64-apple-darwin

# Build Universal .app & .dmg (macOS 12+ compatible):
MACOSX_DEPLOYMENT_TARGET=12.0 npx tauri build --target universal-apple-darwin
```

## Private GitHub Releases & Signed NAS Updates

1. Generate a free **Minisign** signing keypair once (`brew install minisign && minisign -G -p photohaus.pub -s photohaus.key`).
2. Store `PHOTOHAUS_UPDATE_PUBKEY` (contents of `photohaus.pub`), `MINISIGN_SECRET_KEY` (contents of `photohaus.key`), and `MINISIGN_PASSWORD` in your **private** GitHub repository's **Actions Secrets**.
3. Push a version tag (`git tag v1.0.0 && git push origin v1.0.0`) — `.github/workflows/release.yml` builds and signs the Universal macOS release into a private GitHub Release.
4. Download the release artifacts and deploy them atomically to the NAS update folder:
   ```bash
   ./scripts/deploy-update-to-nas.sh ./release-artifacts /Volumes/Photos/_PhotoHaus_Updates
   ```
5. PhotoHaus automatically verifies the cryptographic Minisign signature and prompts the user with a one-click **"Jetzt aktualisieren"** button.
