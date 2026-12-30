#!/usr/bin/env node
/**
 * Headless screenshot generator for PhotoHaus using local Google Chrome via CDP.
 *
 * Loads the real built production React app (`dist/`) paired with the real
 * SQLite showcase backup (`showcase-library/backup-en` or `backup-de`) and real
 * 50 comic JPEGs, then captures crisp 2x Retina screenshots of every key screen.
 *
 * Usage:
 *   node scripts/capture-screenshots.mjs                # English (default) -> docs/screenshots/
 *   node scripts/capture-screenshots.mjs --lang de      # German -> docs/screenshots/de/
 *   node scripts/capture-screenshots.mjs --theme dark   # Dark Mode
 */

import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, "..");
const DIST_DIR = path.join(ROOT_DIR, "dist");
const SHOWCASE_DIR = path.join(ROOT_DIR, "showcase-library");

const args = process.argv.slice(2);
function getArg(flag, fallback) {
  const idx = args.indexOf(flag);
  return idx >= 0 && args[idx + 1] ? args[idx + 1] : fallback;
}

const LANG = getArg("--lang", "en") === "de" ? "de" : "en";
const THEME = getArg("--theme", "light") === "dark" ? "dark" : "light";
const OUT_DIR = path.resolve(
  ROOT_DIR,
  getArg("--out", LANG === "en" ? "docs/screenshots" : "docs/screenshots/de")
);
const VIEWPORT = { width: 1360, height: 840, scale: 2 };

const CHROME_CANDIDATES = [
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

function findChrome() {
  for (const p of CHROME_CANDIDATES) {
    if (fs.existsSync(p)) return p;
  }
  throw new Error("Could not find Google Chrome/Chromium in /Applications.");
}

function ensureBuildAndShowcase() {
  const dbPath = path.join(
    SHOWCASE_DIR,
    `backup-${LANG}`,
    `photohaus-backup-showcase-${LANG}.db`
  );
  if (!fs.existsSync(dbPath)) {
    console.log("Showcase library missing — generating via create-showcase-library.py...");
    execFileSync("python3", [path.join(ROOT_DIR, "scripts/create-showcase-library.py")], {
      stdio: "inherit",
    });
  }
  if (!fs.existsSync(path.join(DIST_DIR, "index.html"))) {
    console.log("dist/ missing — building frontend...");
    execFileSync("npm", ["run", "build"], { cwd: ROOT_DIR, stdio: "inherit" });
  }
  return dbPath;
}

function loadShowcaseData(dbPath) {
  const db = new DatabaseSync(dbPath, { open: true, readOnly: true });
  try {
    const settings = Object.fromEntries(
      db.prepare("SELECT key, value FROM app_settings").all().map((r) => [r.key, r.value])
    );
    const roots = db
      .prepare("SELECT id, name, path, last_scan_at FROM library_roots ORDER BY id")
      .all();
    const folders = db
      .prepare(`
        SELECT f.id, f.root_id, f.parent_id, f.rel_path, f.name, f.pinned,
               COUNT(m.id) AS direct_count,
               MAX(COALESCE(m.user_taken_at, m.taken_at)) AS newest_taken_at,
               (SELECT m2.id FROM media_items m2 WHERE m2.folder_id = f.id
                ORDER BY COALESCE(m2.user_taken_at, m2.taken_at, '') DESC, m2.id DESC LIMIT 1) AS cover_media_id
        FROM folders f
        LEFT JOIN media_items m ON m.folder_id = f.id
        GROUP BY f.id
        ORDER BY f.root_id ASC, f.rel_path ASC
      `)
      .all();
    const media = db
      .prepare(`
        SELECT m.id, m.root_id, m.folder_id, m.rel_path, m.filename, m.media_type,
               m.file_size, m.width, m.height, m.duration_ms,
               COALESCE(m.user_taken_at, m.taken_at) AS taken_at,
               m.user_taken_at, m.exif_orientation, m.user_rotation, m.caption,
               m.thumb_status, m.missing_on_disk, r.path AS root_path, f.name AS folder_name,
               m.picasa_text_json
        FROM media_items m
        JOIN library_roots r ON r.id = m.root_id
        JOIN folders f ON f.id = m.folder_id
        ORDER BY m.id ASC
      `)
      .all();
    const albums = db
      .prepare(`
        SELECT a.id, a.name, a.description, a.album_date, a.album_date_display,
               COALESCE(a.cover_media_id, (SELECT ai.media_id FROM album_items ai WHERE ai.album_id = a.id ORDER BY ai.position ASC LIMIT 1)) AS cover_media_id,
               (SELECT COUNT(*) FROM album_items ai WHERE ai.album_id = a.id) AS item_count,
               a.picasa_uid, a.created_at, a.updated_at, a.last_used_at
        FROM albums a
        ORDER BY COALESCE(a.album_date, '0000-00-00') DESC, LOWER(a.name) ASC
      `)
      .all();
    const albumItems = db
      .prepare("SELECT album_id, media_id, position FROM album_items ORDER BY album_id, position")
      .all();
    return { settings, roots, folders, media, albums, albumItems };
  } finally {
    db.close();
  }
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".json": "application/json",
};

function startLocalServer(data) {
  const mediaById = new Map(data.media.map((m) => [m.id, m]));
  const server = http.createServer((req, res) => {
    const url = new URL(req.url || "/", "http://127.0.0.1");
    if (url.pathname.startsWith("/__media__/")) {
      const parts = url.pathname.split("/").filter(Boolean); // ["__media__", kind, id]
      const id = Number(parts[2]);
      const item = mediaById.get(id);
      if (!item) {
        res.writeHead(404);
        res.end("not found");
        return;
      }
      const abs = path.join(item.root_path, item.rel_path);
      if (!fs.existsSync(abs)) {
        res.writeHead(404);
        res.end("missing");
        return;
      }
      res.writeHead(200, { "Content-Type": "image/jpeg", "Cache-Control": "public, max-age=3600" });
      fs.createReadStream(abs).pipe(res);
      return;
    }

    const rel = url.pathname === "/" ? "/index.html" : url.pathname;
    const target = path.join(DIST_DIR, rel);
    if (!target.startsWith(DIST_DIR) || !fs.existsSync(target) || fs.statSync(target).isDirectory()) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    const ext = path.extname(target).toLowerCase();
    res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
    fs.createReadStream(target).pipe(res);
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({ server, baseUrl: `http://127.0.0.1:${port}` });
    });
  });
}

function buildTauriShimScript(data, baseUrl) {
  const payload = JSON.stringify({ data, baseUrl, lang: LANG, theme: THEME });
  return `(() => {
    const { data, baseUrl, lang, theme } = ${payload};

    // Rewrite photohaus://localhost/(thumb|full)/<id> -> local HTTP server
    function rewriteUrl(u) {
      if (typeof u === "string" && u.startsWith("photohaus://localhost/")) {
        const rest = u.slice("photohaus://localhost/".length);
        return baseUrl + "/__media__/" + rest;
      }
      return u;
    }
    const imgSrcDesc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
    if (imgSrcDesc && imgSrcDesc.set) {
      Object.defineProperty(HTMLImageElement.prototype, "src", {
        get() { return imgSrcDesc.get.call(this); },
        set(v) { imgSrcDesc.set.call(this, rewriteUrl(v)); },
        configurable: true,
      });
    }
    const origSetAttr = Element.prototype.setAttribute;
    Element.prototype.setAttribute = function(name, value) {
      if (name === "src" && typeof value === "string") {
        return origSetAttr.call(this, name, rewriteUrl(value));
      }
      return origSetAttr.call(this, name, value);
    };

    // Map snake_case SQLite rows -> camelCase PhotoHaus DTOs
    const mediaItems = data.media.map((m) => ({
      id: m.id,
      rootId: m.root_id,
      folderId: m.folder_id,
      relPath: m.rel_path,
      filename: m.filename,
      mediaType: m.media_type,
      fileSize: m.file_size,
      width: m.width,
      height: m.height,
      durationMs: m.duration_ms,
      takenAt: m.taken_at,
      userTakenAt: m.user_taken_at,
      exifOrientation: m.exif_orientation,
      userRotation: m.user_rotation,
      caption: m.caption || "",
      thumbStatus: "ready",
      missingOnDisk: Boolean(m.missing_on_disk),
      rootPath: m.root_path,
      folderName: m.folder_name,
      picasaTextOverlays: m.picasa_text_json ? JSON.parse(m.picasa_text_json) : [],
      position: null,
    }));
    const mediaById = new Map(mediaItems.map((m) => [m.id, m]));

    const folders = data.folders.map((f) => ({
      id: f.id,
      rootId: f.root_id,
      parentId: f.parent_id,
      relPath: f.rel_path,
      name: f.name,
      directCount: f.direct_count,
      pinned: Boolean(f.pinned),
      newestTakenAt: f.newest_taken_at,
      coverMediaId: f.cover_media_id,
      coverRotation: 0,
    }));

    const albums = data.albums.map((a) => ({
      id: a.id,
      name: a.name,
      description: a.description || "",
      albumDate: a.album_date,
      albumDateDisplay: a.album_date_display,
      coverMediaId: a.cover_media_id,
      coverRotation: 0,
      itemCount: a.item_count,
      picasaUid: a.picasa_uid,
      createdAt: a.created_at,
      updatedAt: a.updated_at,
      lastUsedAt: a.last_used_at,
    }));

    let currentSettings = {
      language: lang,
      theme,
      thumbSize: 210,
      albumSort: data.settings.album_sort || "date_desc",
      sidebarTab: data.settings.sidebar_tab || "albums",
      folderViewMode: data.settings.folder_view_mode || "flat_date",
      folderPhotoSort: data.settings.folder_photo_sort || "newest",
      lastView: data.settings.last_view || (albums[0] ? "album:" + albums[0].id : null),
      backupEnabled: true,
      backupDir: data.settings.backup_dir || null,
      updateDir: null,
      lastBackupAt: new Date().toISOString(),
      slideshowIntervalSec: 4,
    };

    const albumItemMap = new Map();
    for (const row of data.albumItems) {
      if (!albumItemMap.has(row.album_id)) albumItemMap.set(row.album_id, []);
      albumItemMap.get(row.album_id).push(row);
    }

    let cbSeq = 1;
    const callbacks = new Map();

    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener() {},
    };

    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
      transformCallback(cb, once) {
        const id = cbSeq++;
        callbacks.set(id, { cb, once });
        return id;
      },
      async invoke(cmd, args = {}) {
        if (cmd.startsWith("plugin:event|")) return 1;
        switch (cmd) {
          case "get_settings":
            return { ...currentSettings };
          case "save_settings":
            currentSettings = { ...currentSettings, ...(args.settings || {}) };
            return { ...currentSettings };
          case "get_library_status":
            return {
              roots: data.roots.map((r) => ({
                id: r.id,
                name: r.name,
                path: r.path,
                lastScanAt: r.last_scan_at,
                online: true,
              })),
              stats: {
                totalItems: mediaItems.length,
                photoCount: mediaItems.filter((m) => m.mediaType === "photo").length,
                videoCount: mediaItems.filter((m) => m.mediaType === "video").length,
                collageCount: mediaItems.filter((m) => m.mediaType === "collage").length,
                albumCount: albums.length,
                pendingThumbs: 0,
              },
              anyOffline: false,
              appVersion: "0.5.0",
            };
          case "list_albums": {
            const list = [...albums];
            if (args.sort === "name_asc") {
              list.sort((a, b) => a.name.localeCompare(b.name));
            }
            return list;
          }
          case "get_album_items": {
            const rows = albumItemMap.get(args.albumId) || [];
            return rows
              .map((r) => {
                const it = mediaById.get(r.media_id);
                return it ? { ...it, position: r.position } : null;
              })
              .filter(Boolean);
          }
          case "get_folder_tree":
            return folders;
          case "get_folder_items": {
            let list = mediaItems.filter((m) => m.folderId === args.folderId);
            if (args.mediaFilter) list = list.filter((m) => m.mediaType === args.mediaFilter);
            list.sort((a, b) =>
              args.sort === "oldest"
                ? (a.takenAt || "").localeCompare(b.takenAt || "")
                : (b.takenAt || "").localeCompare(a.takenAt || "")
            );
            return list;
          }
          case "get_timeline_buckets": {
            const map = new Map();
            for (const m of mediaItems) {
              if (args.mediaFilter && m.mediaType !== args.mediaFilter) continue;
              if (!m.takenAt || m.takenAt.length < 7) continue;
              const k = m.takenAt.slice(0, 7);
              map.set(k, (map.get(k) || 0) + 1);
            }
            return Array.from(map.entries())
              .sort((a, b) => b[0].localeCompare(a[0]))
              .map(([k, count]) => ({ year: k.slice(0, 4), month: k.slice(5, 7), count }));
          }
          case "list_media_by_date_range": {
            let list = [...mediaItems];
            if (args.mediaFilter) list = list.filter((m) => m.mediaType === args.mediaFilter);
            if (args.dateFrom) list = list.filter((m) => (m.takenAt || "") >= args.dateFrom);
            if (args.dateTo) {
              const bound = args.dateTo.length === 10 ? args.dateTo + "T23:59:59" : args.dateTo;
              list = list.filter((m) => (m.takenAt || "") <= bound);
            }
            list.sort((a, b) =>
              args.sort === "oldest"
                ? (a.takenAt || "").localeCompare(b.takenAt || "")
                : (b.takenAt || "").localeCompare(a.takenAt || "")
            );
            return { items: list, totalCount: list.length, truncated: false };
          }
          case "search_all": {
            const q = (args.query || "").trim().toLowerCase();
            const matchedAlbums = albums.filter(
              (a) =>
                a.name.toLowerCase().includes(q) ||
                a.description.toLowerCase().includes(q) ||
                (a.albumDateDisplay || "").toLowerCase().includes(q)
            );
            const matchedFolders = folders.filter(
              (f) => f.directCount > 0 && (f.name.toLowerCase().includes(q) || f.relPath.toLowerCase().includes(q))
            );
            let matchedMedia = mediaItems.filter(
              (m) =>
                m.filename.toLowerCase().includes(q) ||
                m.caption.toLowerCase().includes(q) ||
                (m.takenAt || "").toLowerCase().includes(q) ||
                JSON.stringify(m.picasaTextOverlays).toLowerCase().includes(q)
            );
            if (args.mediaFilter) matchedMedia = matchedMedia.filter((m) => m.mediaType === args.mediaFilter);
            return { albums: matchedAlbums, folders: matchedFolders, media: matchedMedia };
          }
          case "get_undo_state":
            return { canUndo: false, labelDe: null, labelEn: null, count: 0 };
          case "check_for_update":
            return { updateAvailable: false, currentVersion: "0.5.0" };
          case "get_removable_drives":
            return [
              {
                name: "FAMILY_USB",
                path: "/Volumes/FAMILY_USB",
                availableBytes: 28_400_000_000,
                totalBytes: 32_000_000_000,
              },
            ];
          case "estimate_export": {
            const alb = albums.find((a) => a.id === args.albumId) || albums[0];
            const rows = albumItemMap.get(alb.id) || [];
            const estBytes = args.quality === "full_hd" ? rows.length * 420_000 : rows.length * 1_850_000;
            return {
              albumName: alb.name,
              photoCount: rows.length,
              videoCount: 0,
              estimatedBytes: estBytes,
              availableBytes: 28_400_000_000,
              hasEnoughSpace: true,
              missingFiles: 0,
            };
          }
          case "prioritize_thumbnails":
          case "set_presentation_mode":
            return null;
          default:
            return null;
        }
      },
    };
  })();`;
}

class CDPClient {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", () => resolve());
      this.ws.addEventListener("error", (err) => reject(err));
    });
    this.ws.addEventListener("message", (evt) => {
      const msg = JSON.parse(evt.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      }
    });
  }

  async send(method, params = {}) {
    await this.ready;
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  close() {
    this.ws.close();
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForImages(cdp) {
  await cdp.send("Runtime.evaluate", {
    awaitPromise: true,
    expression: `new Promise((resolve) => {
      const check = () => {
        const imgs = Array.from(document.querySelectorAll('img'));
        const pending = imgs.filter((i) => !i.complete || i.naturalWidth === 0);
        if (pending.length === 0) return resolve(imgs.length);
        setTimeout(check, 80);
      };
      setTimeout(check, 150);
    })`,
  });
  await sleep(250);
}

async function evalJs(cdp, expr) {
  const res = await cdp.send("Runtime.evaluate", {
    expression: expr,
    returnByValue: true,
    awaitPromise: true,
  });
  if (res.exceptionDetails) {
    throw new Error(`JS error: ${res.exceptionDetails.text}`);
  }
  return res.result?.value;
}

async function snap(cdp, filename) {
  await waitForImages(cdp);
  const { data } = await cdp.send("Page.captureScreenshot", {
    format: "png",
    fromSurface: true,
  });
  const outPath = path.join(OUT_DIR, filename);
  fs.writeFileSync(outPath, Buffer.from(data, "base64"));
  const kb = Math.round(fs.statSync(outPath).size / 1024);
  console.log(`  Captured ${path.relative(ROOT_DIR, outPath)} (${kb} KB)`);
}

async function main() {
  const chromePath = findChrome();
  const dbPath = ensureBuildAndShowcase();
  const data = loadShowcaseData(dbPath);
  fs.mkdirSync(OUT_DIR, { recursive: true });

  const { server, baseUrl } = await startLocalServer(data);
  const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "photohaus-chrome-"));

  // Spawn Headless Chrome with remote debugging on an ephemeral port
  const debugPort = 9333 + Math.floor(Math.random() * 400);
  const chrome = spawn(
    chromePath,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--no-default-browser-check",
      `--user-data-dir=${userDataDir}`,
      `--remote-debugging-port=${debugPort}`,
      `--window-size=${VIEWPORT.width},${VIEWPORT.height}`,
      "about:blank",
    ],
    { stdio: "ignore" }
  );

  let cdp;
  try {
    // Wait for CDP endpoint
    let targetWs = null;
    for (let i = 0; i < 40; i++) {
      try {
        const resp = await fetch(`http://127.0.0.1:${debugPort}/json/list`);
        const pages = await resp.json();
        const page = pages.find((p) => p.type === "page" && p.webSocketDebuggerUrl);
        if (page) {
          targetWs = page.webSocketDebuggerUrl;
          break;
        }
      } catch {}
      await sleep(150);
    }
    if (!targetWs) throw new Error("Timed out waiting for Headless Chrome CDP.");

    cdp = new CDPClient(targetWs);
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: VIEWPORT.width,
      height: VIEWPORT.height,
      deviceScaleFactor: VIEWPORT.scale,
      mobile: false,
    });
    await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: buildTauriShimScript(data, baseUrl),
    });

    console.log(`Capturing ${LANG.toUpperCase()} (${THEME}) screenshots into ${path.relative(ROOT_DIR, OUT_DIR)}/...`);
    await cdp.send("Page.navigate", { url: baseUrl });
    await sleep(900);

    // 1. Main Album View (Alpine Hike 2026 / Alpenwanderung 2026 + pinned 2026_iPhone folder + Collage text overlay)
    await snap(cdp, "01-album-view.png");

    // 2. Single-Photo Lightbox (click the 2nd card = hiking couple hero photo!)
    await evalJs(
      cdp,
      `(() => {
        const cards = document.querySelectorAll('main [role="button"]');
        if (cards[1]) cards[1].click();
      })()`
    );
    await sleep(450);
    await snap(cdp, "02-lightbox.png");

    // Close Lightbox via its Close button
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.querySelector('dialog.lightbox-dialog[open]');
        if (dlg) dlg.close();
      })()`
    );
    await sleep(250);

    // 3. Fullscreen TV Presentation Mode — Album Title Card
    const presBtnLabel = LANG === "de" ? "Präsentation" : "Presentation";
    await evalJs(
      cdp,
      `(() => {
        const btn = Array.from(document.querySelectorAll('main button')).find((b) => b.textContent?.trim() === ${JSON.stringify(presBtnLabel)});
        if (btn) btn.click();
      })()`
    );
    await sleep(550);
    await snap(cdp, "03-presentation-title.png");

    // 4. Fullscreen TV Presentation Mode — Photo Slide with TV Caption Subtitle (advance twice: Title -> Collage -> Hiking Couple)
    await evalJs(
      cdp,
      `(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
      })()`
    );
    await sleep(300);
    await evalJs(
      cdp,
      `(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
      })()`
    );
    await sleep(450);
    await snap(cdp, "04-presentation-slide.png");

    // Exit Presentation Mode
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.querySelector('dialog.presentation-dialog[open]');
        if (dlg) dlg.close();
      })()`
    );
    await sleep(250);

    // 5. All-Photos Date Range / Zeitraum View (click Date Range button + select year 2026 so Month chips show!)
    const timelineLabel = LANG === "de" ? "Zeitraum" : "Date Range";
    await evalJs(
      cdp,
      `(() => {
        const btn = Array.from(document.querySelectorAll('header button')).find((b) => b.textContent?.trim() === ${JSON.stringify(timelineLabel)});
        if (btn) btn.click();
      })()`
    );
    await sleep(450);
    await evalJs(
      cdp,
      `(() => {
        const yr = Array.from(document.querySelectorAll('main button')).find((b) => b.textContent?.trim().startsWith('2026'));
        if (yr) yr.click();
      })()`
    );
    await sleep(450);
    await snap(cdp, "05-timeline-date-range.png");

    // 6. Categorized Search Results ("Alpine" / "Alpen" matching Album + Folder + Photos & Collage!)
    const query = LANG === "de" ? "Alpen" : "Alpine";
    await evalJs(
      cdp,
      `(() => {
        const input = document.getElementById('global-search');
        if (!input) return;
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        setter.call(input, ${JSON.stringify(query)});
        input.dispatchEvent(new Event('input', { bubbles: true }));
        input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      })()`
    );
    await sleep(600);
    await snap(cdp, "06-search-categorized.png");

    // Clear search -> back to Album 1 -> open Export Album modal with detected USB drive
    await evalJs(
      cdp,
      `(() => {
        const input = document.getElementById('global-search');
        if (input) {
          const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
          setter.call(input, '');
          input.dispatchEvent(new Event('input', { bubbles: true }));
        }
      })()`
    );
    await sleep(300);
    await evalJs(
      cdp,
      `(() => {
        const albBtn = document.querySelector('aside nav ul button');
        if (albBtn) albBtn.click();
      })()`
    );
    await sleep(400);
    const exportLabel = LANG === "de" ? "Album exportieren" : "Export Album";
    await evalJs(
      cdp,
      `(() => {
        const btn = Array.from(document.querySelectorAll('main button')).find((b) => b.textContent?.trim() === ${JSON.stringify(exportLabel)});
        if (btn) btn.click();
      })()`
    );
    await sleep(450);
    // Select the detected FAMILY_USB drive so it's highlighted and Start Export is active
    await evalJs(
      cdp,
      `(() => {
        const usb = Array.from(document.querySelectorAll('dialog[open] button')).find((b) => b.textContent?.includes('FAMILY_USB'));
        if (usb) usb.click();
      })()`
    );
    await sleep(250);
    await snap(cdp, "07-export-usb.png");

    console.log("All 7 screenshots captured successfully!");
  } finally {
    if (cdp) cdp.close();
    chrome.kill("SIGTERM");
    server.close();
    await sleep(250);
    try {
      fs.rmSync(userDataDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 120 });
    } catch {}
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
