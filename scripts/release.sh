#!/usr/bin/env bash
set -euo pipefail

# Bumps PhotoHaus version across package.json, src-tauri/Cargo.toml, and src-tauri/tauri.conf.json,
# updates lockfiles, commits, tags vX.Y.Z, and pushes commit + tag to origin to trigger CI release.
#
# Usage:
#   npm run release -- 0.1.2
#   npm run release -- patch   # auto-increments patch (e.g. 0.1.1 -> 0.1.2)
#   npm run release -- minor   # auto-increments minor (e.g. 0.1.1 -> 0.2.0)
#   npm run release -- major   # auto-increments major (e.g. 0.1.1 -> 1.0.0)

if [ "$#" -ne 1 ]; then
  echo "Usage: npm run release -- <version|patch|minor|major>"
  echo "Example: npm run release -- 0.1.2  or  npm run release -- patch"
  exit 1
fi

if [ -n "$(git status --porcelain)" ]; then
  echo "Error: Working tree has uncommitted changes. Commit or stash them first."
  exit 1
fi

RAW_ARG="${1#v}"
CURRENT_VER="$(node -p "require('./package.json').version")"

case "$RAW_ARG" in
  patch|minor|major)
    IFS='.' read -r MAJ MIN PAT <<< "$CURRENT_VER"
    case "$RAW_ARG" in
      patch) NEW_VER="${MAJ}.${MIN}.$((PAT + 1))" ;;
      minor) NEW_VER="${MAJ}.$((MIN + 1)).0" ;;
      major) NEW_VER="$((MAJ + 1)).0.0" ;;
    esac
    ;;
  *)
    if ! [[ "$RAW_ARG" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "Error: Version must be in X.Y.Z format (or patch/minor/major), got: $RAW_ARG"
      exit 1
    fi
    NEW_VER="$RAW_ARG"
    ;;
esac

TAG="v${NEW_VER}"

if git rev-parse "$TAG" >/dev/null 2>&1; then
  echo "Error: Git tag $TAG already exists."
  exit 1
fi

echo "Releasing PhotoHaus: ${CURRENT_VER} -> ${NEW_VER} (tag: ${TAG})"

python3 - "$NEW_VER" <<'PY'
import json, re, sys
from pathlib import Path

new_ver = sys.argv[1]

# 1. package.json
pkg_path = Path("package.json")
pkg = json.loads(pkg_path.read_text(encoding="utf-8"))
pkg["version"] = new_ver
pkg_path.write_text(json.dumps(pkg, indent=2) + "\n", encoding="utf-8")

# 2. package-lock.json (root package version)
lock_path = Path("package-lock.json")
if lock_path.exists():
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    lock["version"] = new_ver
    if "" in lock.get("packages", {}):
        lock["packages"][""]["version"] = new_ver
    lock_path.write_text(json.dumps(lock, indent=2) + "\n", encoding="utf-8")

# 3. src-tauri/tauri.conf.json
tauri_path = Path("src-tauri/tauri.conf.json")
tauri = json.loads(tauri_path.read_text(encoding="utf-8"))
tauri["version"] = new_ver
tauri_path.write_text(json.dumps(tauri, indent=2) + "\n", encoding="utf-8")

# 4. src-tauri/Cargo.toml (only the [package] version line)
cargo_path = Path("src-tauri/Cargo.toml")
cargo_text = cargo_path.read_text(encoding="utf-8")
cargo_new, count = re.subn(
    r'(?m)^version\s*=\s*"[^"]+"',
    f'version = "{new_ver}"',
    cargo_text,
    count=1,
)
assert count == 1, "Could not update version in src-tauri/Cargo.toml"
cargo_path.write_text(cargo_new, encoding="utf-8")

# 5. src-tauri/Cargo.lock (only the photohaus package block)
cargo_lock_path = Path("src-tauri/Cargo.lock")
if cargo_lock_path.exists():
    cl_text = cargo_lock_path.read_text(encoding="utf-8")
    cl_new = re.sub(
        r'(name = "photohaus"\nversion = )"[^"]+"',
        rf'\g<1>"{new_ver}"',
        cl_text,
        count=1,
    )
    cargo_lock_path.write_text(cl_new, encoding="utf-8")
PY

git add package.json package-lock.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock
git commit -m "Release ${TAG}"
git tag -a "$TAG" -m "PhotoHaus ${TAG}"
git push origin HEAD
git push origin "$TAG"

echo "Done! Released ${TAG} and triggered GitHub Actions build."
