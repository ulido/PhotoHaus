#!/usr/bin/env bash
set -euo pipefail

# Downloads static macOS ffmpeg & ffprobe binaries for x86_64 and arm64
# and places them in src-tauri/binaries/ for Tauri externalBin bundling.
# If download is skipped/unavailable, PhotoHaus still builds and falls back to system ffmpeg.

BIN_DIR="src-tauri/binaries"
mkdir -p "$BIN_DIR"

fetch_pair() {
  local arch="$1"
  local url_base="$2"
  echo "Fetching ffmpeg/ffprobe for ${arch}..."
  if curl -fsSL "${url_base}/ffmpeg" -o "${BIN_DIR}/ffmpeg-${arch}" && \
     curl -fsSL "${url_base}/ffprobe" -o "${BIN_DIR}/ffprobe-${arch}"; then
    chmod +x "${BIN_DIR}/ffmpeg-${arch}" "${BIN_DIR}/ffprobe-${arch}"
  else
    echo "Warning: Could not download sidecar for ${arch}; skipping sidecar bundling."
    rm -f "${BIN_DIR}/ffmpeg-${arch}" "${BIN_DIR}/ffprobe-${arch}"
  fi
}

# Optional: configure custom mirror URLs via FFMPEG_ARM64_BASE_URL / FFMPEG_X86_64_BASE_URL
if [ -n "${FFMPEG_ARM64_BASE_URL:-}" ]; then
  fetch_pair "aarch64-apple-darwin" "$FFMPEG_ARM64_BASE_URL"
fi
if [ -n "${FFMPEG_X86_64_BASE_URL:-}" ]; then
  fetch_pair "x86_64-apple-darwin" "$FFMPEG_X86_64_BASE_URL"
fi

# Local convenience: if running on macOS with Homebrew ffmpeg for local single-arch release test
if [ "${BUNDLE_LOCAL_FFMPEG:-0}" = "1" ] && command -v ffmpeg >/dev/null 2>&1; then
  HOST_TRIPLE="$(rustc -vV | awk '/host:/ {print $2}')"
  cp "$(command -v ffmpeg)" "${BIN_DIR}/ffmpeg-${HOST_TRIPLE}"
  cp "$(command -v ffprobe)" "${BIN_DIR}/ffprobe-${HOST_TRIPLE}"
  chmod +x "${BIN_DIR}/ffmpeg-${HOST_TRIPLE}" "${BIN_DIR}/ffprobe-${HOST_TRIPLE}"
fi
