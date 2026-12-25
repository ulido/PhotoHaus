#!/usr/bin/env bash
set -euo pipefail

# Atomically deploys a built PhotoHaus release to the NAS _PhotoHaus_Updates folder
# so the target Mac picks it up safely (archive + .sig copied BEFORE latest.json!).
#
# Usage:
#   ./scripts/deploy-update-to-nas.sh ./release-artifacts /Volumes/Photos/_PhotoHaus_Updates

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 <release-artifacts-dir> <nas-updates-dir>"
  exit 1
fi

SRC_DIR="$1"
NAS_DIR="$2"

if [ ! -f "${SRC_DIR}/latest.json" ]; then
  echo "Error: ${SRC_DIR}/latest.json not found."
  exit 1
fi

mkdir -p "$NAS_DIR"

# 1. Copy archives and signatures first (using temp files + atomic mv)
for file in "${SRC_DIR}"/*.app.tar.gz "${SRC_DIR}"/*.app.tar.gz.sig; do
  [ -e "$file" ] || continue
  base="$(basename "$file")"
  cp "$file" "${NAS_DIR}/.${base}.tmp"
  mv -f "${NAS_DIR}/.${base}.tmp" "${NAS_DIR}/${base}"
done

# 2. Publish latest.json LAST so PhotoHaus never sees a half-copied archive
cp "${SRC_DIR}/latest.json" "${NAS_DIR}/.latest.json.tmp"
mv -f "${NAS_DIR}/.latest.json.tmp" "${NAS_DIR}/latest.json"

echo "Update successfully deployed to ${NAS_DIR}"
