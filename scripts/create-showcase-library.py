#!/usr/bin/env python3
"""
Generates a self-contained 50-photo European ligne-claire comic showcase library
plus ready-to-restore PhotoHaus SQLite backup bundles (English & German) for
public screenshots and demos.

Strictly separate from any personal photo library; outputs to:
  showcase-library/
    photos/                      (50 full-res comic JPEGs with real EXIF timestamps)
    backup-en/
      photohaus-backup-showcase-en.db
      photohaus-albums-latest.json
    backup-de/
      photohaus-backup-showcase-de.db
      photohaus-albums-latest.json

Usage:
  python3 scripts/create-showcase-library.py
"""

from __future__ import annotations

import base64
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import json
import math
import os
from pathlib import Path
import shutil
import sqlite3
import struct
import subprocess
import sys
import tempfile

ROOT_DIR = Path(__file__).resolve().parent.parent
OUT_ROOT = ROOT_DIR / "showcase-library"
PHOTOS_DIR = OUT_ROOT / "photos"
BACKUP_EN_DIR = OUT_ROOT / "backup-en"
BACKUP_DE_DIR = OUT_ROOT / "backup-de"

RSVG_CONVERT = (
    "/opt/homebrew/bin/rsvg-convert"
    if os.path.exists("/opt/homebrew/bin/rsvg-convert")
    else shutil.which("rsvg-convert")
)
SIPS = "/usr/bin/sips" if os.path.exists("/usr/bin/sips") else shutil.which("sips")

INK = "#1e293b"


# ---------------------------------------------------------------------------
# Pure-Python EXIF APP1 Injector (DateTimeOriginal + DateTime + Orientation=1)
# ---------------------------------------------------------------------------
def inject_exif_datetime(jpeg_path: Path, dt_iso: str) -> None:
    """Inserts a valid EXIF APP1 segment with DateTimeOriginal & Orientation=1."""
    data = jpeg_path.read_bytes()
    if len(data) < 4 or data[:2] != b"\xff\xd8":
        return

    # Convert "YYYY-MM-DDTHH:MM:SS" -> "YYYY:MM:DD HH:MM:SS\0" (20 bytes)
    date_part = dt_iso[:10].replace("-", ":")
    time_part = dt_iso[11:19] if len(dt_iso) >= 19 else "12:00:00"
    dt_bytes = f"{date_part} {time_part}\x00".encode("ascii")

    # Build minimal Big-Endian TIFF:
    # Header (8 bytes)
    # IFD0 at offset 8: 3 entries (Orientation=1, DateTime, ExifIFDPointer) -> 2 + 3*12 + 4 = 42 bytes (ends at 50)
    # DateTime ASCII (20 bytes) at offset 50..70
    # ExifIFD at offset 70: 1 entry (DateTimeOriginal) -> 2 + 1*12 + 4 = 18 bytes (ends at 88)
    # DateTimeOriginal ASCII (20 bytes) at offset 88..108
    tiff = bytearray()
    tiff += b"MM\x00\x2a" + struct.pack(">I", 8)
    # IFD0: 3 entries
    tiff += struct.pack(">H", 3)
    # 0x0112 Orientation (SHORT, count=1, value=1)
    tiff += struct.pack(">HHII", 0x0112, 3, 1, 1 << 16)
    # 0x0132 DateTime (ASCII, count=20, offset=50)
    tiff += struct.pack(">HHII", 0x0132, 2, 20, 50)
    # 0x8769 ExifIFDPointer (LONG, count=1, offset=70)
    tiff += struct.pack(">HHII", 0x8769, 4, 1, 70)
    tiff += struct.pack(">I", 0)  # next IFD = 0
    assert len(tiff) == 50
    tiff += dt_bytes  # 50..70
    assert len(tiff) == 70
    # ExifIFD: 1 entry
    tiff += struct.pack(">H", 1)
    # 0x9003 DateTimeOriginal (ASCII, count=20, offset=88)
    tiff += struct.pack(">HHII", 0x9003, 2, 20, 88)
    tiff += struct.pack(">I", 0)  # next IFD = 0
    assert len(tiff) == 88
    tiff += dt_bytes  # 88..108

    app1_payload = b"Exif\x00\x00" + bytes(tiff)
    app1 = b"\xff\xe1" + struct.pack(">H", len(app1_payload) + 2) + app1_payload

    jpeg_path.write_bytes(data[:2] + app1 + data[2:])


# ---------------------------------------------------------------------------
# Ligne-Claire Comic SVG Primitives
# ---------------------------------------------------------------------------
def svg_doc(w: int, h: int, defs: str, body: str) -> str:
    return f'''<svg width="{w}" height="{h}" viewBox="0 0 {w} {h}" xmlns="http://www.w3.org/2000/svg">
  <defs>
    {defs}
  </defs>
  {body}
</svg>'''


def sky_grad(gid: str, top: str, mid: str, bot: str) -> str:
    return f'''<linearGradient id="{gid}" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="{top}"/>
      <stop offset="55%" stop-color="{mid}"/>
      <stop offset="100%" stop-color="{bot}"/>
    </linearGradient>'''


def cloud(cx: float, cy: float, s: float = 1.0, fill: str = "#ffffff", op: float = 0.94) -> str:
    return (
        f'<g transform="translate({cx},{cy}) scale({s})" opacity="{op}">'
        f'<path d="M-70,18 C-78,-4 -54,-22 -34,-14 C-24,-40 16,-44 30,-18 '
        f'C54,-24 78,-4 70,18 Z" fill="{fill}" stroke="{INK}" stroke-width="3.5" '
        f'stroke-linejoin="round"/></g>'
    )


def pine(x: float, y: float, s: float = 1.0, c1: str = "#1f6f54", c2: str = "#14533e", snow: bool = False) -> str:
    snow_caps = ""
    if snow:
        snow_caps = (
            f'<path d="M0,-125 L-22,-84 Q0,-76 22,-84 Z" fill="#f8fafc" stroke="{INK}" stroke-width="2.5"/>'
            f'<path d="M-32,-64 L-44,-40 Q0,-30 44,-40 L32,-64 Q0,-56 -32,-64 Z" fill="#f8fafc" stroke="{INK}" stroke-width="2.5"/>'
        )
    return (
        f'<g transform="translate({x},{y}) scale({s})">'
        f'<rect x="-9" y="0" width="18" height="36" rx="3" fill="#6b4423" stroke="{INK}" stroke-width="3.5"/>'
        f'<polygon points="0,-58 -56,8 56,8" fill="{c2}" stroke="{INK}" stroke-width="3.8" stroke-linejoin="round"/>'
        f'<polygon points="0,-92 -46,-26 46,-26" fill="{c1}" stroke="{INK}" stroke-width="3.8" stroke-linejoin="round"/>'
        f'<polygon points="0,-125 -34,-62 34,-62" fill="{c1}" stroke="{INK}" stroke-width="3.8" stroke-linejoin="round"/>'
        f'{snow_caps}</g>'
    )


def deciduous_tree(x: float, y: float, s: float = 1.0, leaf: str = "#e07a22", hi: str = "#f59e0b") -> str:
    return (
        f'<g transform="translate({x},{y}) scale({s})">'
        f'<path d="M-11,40 L-7,-30 L7,-30 L11,40 Z" fill="#6b4423" stroke="{INK}" stroke-width="3.8"/>'
        f'<circle cx="-34" cy="-42" r="34" fill="{leaf}" stroke="{INK}" stroke-width="3.8"/>'
        f'<circle cx="34" cy="-40" r="32" fill="{leaf}" stroke="{INK}" stroke-width="3.8"/>'
        f'<circle cx="0" cy="-76" r="42" fill="{hi}" stroke="{INK}" stroke-width="3.8"/>'
        f'<circle cx="-12" cy="-86" r="18" fill="#fef3c7" opacity="0.28"/>'
        f'</g>'
    )


def flower(x: float, y: float, s: float = 1.0, petal: str = "#f43f5e", center: str = "#facc15") -> str:
    petals = "".join(
        f'<ellipse cx="0" cy="-14" rx="7" ry="12" fill="{petal}" stroke="{INK}" stroke-width="2" transform="rotate({a})"/>'
        for a in range(0, 360, 60)
    )
    return (
        f'<g transform="translate({x},{y}) scale({s})">'
        f'<path d="M0,4 Q-4,24 2,42" fill="none" stroke="#15803d" stroke-width="4" stroke-linecap="round"/>'
        f'{petals}<circle cx="0" cy="0" r="7.5" fill="{center}" stroke="{INK}" stroke-width="2.2"/></g>'
    )


def hiker(x: float, y: float, s: float, jacket: str, hat: str, hair: str, flip: bool = False) -> str:
    sx = -s if flip else s
    return (
        f'<g transform="translate({x},{y}) scale({sx},{s})">'
        # Walking stick
        f'<line x1="48" y1="-15" x2="64" y2="115" stroke="#78350f" stroke-width="6" stroke-linecap="round"/>'
        # Backpack
        f'<rect x="-52" y="-36" width="34" height="64" rx="12" fill="#d97706" stroke="{INK}" stroke-width="4"/>'
        f'<rect x="-48" y="-14" width="24" height="22" rx="6" fill="#fbbf24" stroke="{INK}" stroke-width="3"/>'
        # Legs & boots
        f'<path d="M-14,50 L-22,108 L-4,108 L2,50 Z" fill="#334155" stroke="{INK}" stroke-width="4" stroke-linejoin="round"/>'
        f'<path d="M8,50 L18,108 L36,108 L24,50 Z" fill="#475569" stroke="{INK}" stroke-width="4" stroke-linejoin="round"/>'
        f'<ellipse cx="-12" cy="112" rx="16" ry="9" fill="#5c3a21" stroke="{INK}" stroke-width="3.5"/>'
        f'<ellipse cx="28" cy="112" rx="16" ry="9" fill="#5c3a21" stroke="{INK}" stroke-width="3.5"/>'
        # Torso jacket
        f'<path d="M-24,-34 C-24,-46 24,-46 28,-34 L34,54 L-26,54 Z" fill="{jacket}" stroke="{INK}" stroke-width="4" stroke-linejoin="round"/>'
        # Arm holding stick
        f'<path d="M18,-20 L48,14" stroke="{jacket}" stroke-width="18" stroke-linecap="round"/>'
        f'<path d="M18,-20 L48,14" stroke="{INK}" stroke-width="4" stroke-linecap="round" fill="none"/>'
        f'<circle cx="50" cy="16" r="9" fill="#fed7aa" stroke="{INK}" stroke-width="3.5"/>'
        # Head
        f'<circle cx="4" cy="-64" r="24" fill="#fed7aa" stroke="{INK}" stroke-width="4"/>'
        # Hair / glasses / cheerful smile
        f'<path d="M-18,-68 C-20,-86 10,-92 22,-76" fill="{hair}" stroke="{INK}" stroke-width="3"/>'
        f'<circle cx="14" cy="-66" r="3" fill="{INK}"/>'
        f'<path d="M10,-54 Q17,-49 23,-54" fill="none" stroke="{INK}" stroke-width="3" stroke-linecap="round"/>'
        # Sun hat
        f'<ellipse cx="4" cy="-84" rx="34" ry="8" fill="{hat}" stroke="{INK}" stroke-width="3.8"/>'
        f'<path d="M-18,-84 C-16,-106 24,-106 24,-84 Z" fill="{hat}" stroke="{INK}" stroke-width="3.8"/>'
        f'</g>'
    )


def bird_robin(x: float, y: float, s: float = 1.0, flip: bool = False) -> str:
    sx = -s if flip else s
    return (
        f'<g transform="translate({x},{y}) scale({sx},{s})">'
        f'<line x1="-6" y1="28" x2="-10" y2="48" stroke="{INK}" stroke-width="4" stroke-linecap="round"/>'
        f'<line x1="10" y1="28" x2="14" y2="48" stroke="{INK}" stroke-width="4" stroke-linecap="round"/>'
        f'<polygon points="-38,2 -72,-14 -64,8" fill="#64748b" stroke="{INK}" stroke-width="3.5" stroke-linejoin="round"/>'
        f'<ellipse cx="0" cy="4" rx="38" ry="30" fill="#78716c" stroke="{INK}" stroke-width="4"/>'
        f'<path d="M4,-16 C28,-16 38,2 34,20 C18,32 -6,28 -10,12 C-12,-4 -4,-16 4,-16 Z" fill="#ea580c" stroke="{INK}" stroke-width="3"/>'
        f'<ellipse cx="-8" cy="4" rx="22" ry="13" fill="#57534e" stroke="{INK}" stroke-width="3.5" transform="rotate(-12 -8 4)"/>'
        f'<polygon points="34,-8 54,-2 34,4" fill="#f59e0b" stroke="{INK}" stroke-width="3" stroke-linejoin="round"/>'
        f'<circle cx="20" cy="-10" r="4.5" fill="{INK}"/><circle cx="21.5" cy="-11.5" r="1.5" fill="#fff"/>'
        f'</g>'
    )


def sun_disc(cx: float, cy: float, r: float, core: str = "#fde047", halo: str = "#fef08a") -> str:
    return (
        f'<circle cx="{cx}" cy="{cy}" r="{r * 1.55}" fill="{halo}" opacity="0.32"/>'
        f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="{core}" stroke="{INK}" stroke-width="4"/>'
    )


# ---------------------------------------------------------------------------
# 48 Distinct Handcrafted Comic Scene Renderers + 2 Collages = 50 Photos
# ---------------------------------------------------------------------------
def render_scene(scene_id: str, w: int, h: int) -> str:
    # Helper coords scaled to w, h
    cx, cy = w / 2, h / 2

    # ===================== ALPINE HIKE (10 SCENES) =====================
    if scene_id == "alps_01_meadow_couple":
        defs = sky_grad("sk", "#2563eb", "#60a5fa", "#dbeafe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.82, h * 0.17, 56)
            + cloud(w * 0.22, h * 0.18, 1.35) + cloud(w * 0.56, h * 0.13, 1.1)
            # Distant alpine peaks
            + f'<path d="M0,{h*0.64} L{w*0.18},{h*0.30} L{w*0.34},{h*0.50} L{w*0.55},{h*0.22} L{w*0.76},{h*0.48} L{w*0.92},{h*0.28} L{w},{h*0.42} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="5" stroke-linejoin="round"/>'
            # Snow caps
            + f'<path d="M{w*0.18},{h*0.30} L{w*0.12},{h*0.41} L{w*0.17},{h*0.39} L{w*0.22},{h*0.43} L{w*0.25},{h*0.39} Z" fill="#f8fafc" stroke="{INK}" stroke-width="3.5"/>'
            + f'<path d="M{w*0.55},{h*0.22} L{w*0.47},{h*0.36} L{w*0.53},{h*0.33} L{w*0.59},{h*0.37} L{w*0.64},{h*0.34} Z" fill="#f8fafc" stroke="{INK}" stroke-width="3.5"/>'
            + f'<path d="M{w*0.92},{h*0.28} L{w*0.86},{h*0.38} L{w*0.92},{h*0.36} L{w*0.97},{h*0.39} Z" fill="#f8fafc" stroke="{INK}" stroke-width="3.5"/>'
            # Rolling green hills
            + f'<path d="M0,{h*0.64} Q{w*0.35},{h*0.52} {w*0.72},{h*0.64} T{w},{h*0.58} L{w},{h} L0,{h} Z" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
            # Distant cozy wooden mountain hut
            + f'<g transform="translate({w*0.73},{h*0.58}) scale(0.9)">'
            + f'<rect x="-56" y="-42" width="112" height="58" fill="#a16207" stroke="{INK}" stroke-width="4"/>'
            + f'<polygon points="-72,-40 0,-88 72,-40" fill="#dc2626" stroke="{INK}" stroke-width="4.5" stroke-linejoin="round"/>'
            + f'<rect x="-32" y="-26" width="20" height="20" fill="#fef08a" stroke="{INK}" stroke-width="3"/>'
            + f'<rect x="12" y="-26" width="20" height="20" fill="#fef08a" stroke="{INK}" stroke-width="3"/>'
            + f'</g>'
            + pine(w * 0.86, h * 0.62, 1.0) + pine(w * 0.93, h * 0.66, 1.15)
            # Foreground meadow & winding trail
            + f'<path d="M0,{h*0.73} Q{w*0.48},{h*0.66} {w},{h*0.77} L{w},{h} L0,{h} Z" fill="#4ade80" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.18},{h} Q{w*0.34},{h*0.82} {w*0.52},{h*0.71} Q{w*0.56},{h*0.71} {w*0.44},{h*0.84} Q{w*0.36},{h*0.92} {w*0.35},{h} Z" fill="#e7d3b0" stroke="{INK}" stroke-width="4"/>'
            # Cheerful couple hikers
            + hiker(w * 0.34, h * 0.72, 1.75, "#2563eb", "#f59e0b", "#cbd5e1", flip=False)
            + hiker(w * 0.48, h * 0.74, 1.62, "#e11d48", "#fde68a", "#e2e8f0", flip=True)
            # Foreground wildflowers
            + flower(w * 0.10, h * 0.87, 1.35, "#f43f5e", "#fde047")
            + flower(w * 0.16, h * 0.91, 1.15, "#facc15", "#ea580c")
            + flower(w * 0.78, h * 0.88, 1.3, "#3b82f6", "#fde047")
            + flower(w * 0.86, h * 0.92, 1.15, "#ffffff", "#f59e0b")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_02_mountain_hut":
        defs = sky_grad("sk", "#0284c7", "#7dd3fc", "#e0f2fe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.2, h * 0.16, 1.3) + cloud(w * 0.8, h * 0.2, 1.2)
            + f'<path d="M0,{h*0.58} L{w*0.24},{h*0.24} L{w*0.5},{h*0.46} L{w*0.78},{h*0.20} L{w},{h*0.48} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M0,{h*0.66} Q{w*0.5},{h*0.58} {w},{h*0.68} L{w},{h} L0,{h} Z" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.14, h * 0.67, 1.5) + pine(w * 0.86, h * 0.69, 1.65)
            # Big detailed wooden alpine chalet
            + f'<g transform="translate({cx},{h*0.66})">'
            + f'<rect x="135" y="-275" width="44" height="90" fill="#9ca3af" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="158" cy="-305" r="24" fill="#fff" opacity="0.8" stroke="{INK}" stroke-width="3"/>'
            + f'<circle cx="182" cy="-342" r="30" fill="#fff" opacity="0.65" stroke="{INK}" stroke-width="3"/>'
            + f'<rect x="-250" y="-155" width="500" height="235" rx="6" fill="#b45309" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="-250" y="10" width="500" height="70" fill="#e5e7eb" stroke="{INK}" stroke-width="6"/>'
            + f'<polygon points="-310,-145 0,-315 310,-145" fill="#991b1b" stroke="{INK}" stroke-width="7" stroke-linejoin="round"/>'
            # Balcony & red geranium flower boxes
            + f'<rect x="-195" y="-42" width="390" height="24" fill="#78350f" stroke="{INK}" stroke-width="4.5"/>'
            + "".join(
                f'<rect x="{bx}" y="-128" width="66" height="66" fill="#fef08a" stroke="{INK}" stroke-width="4.5"/>'
                f'<rect x="{bx-22}" y="-128" width="22" height="66" fill="#dc2626" stroke="{INK}" stroke-width="4"/>'
                f'<rect x="{bx+66}" y="-128" width="22" height="66" fill="#dc2626" stroke="{INK}" stroke-width="4"/>'
                f'<rect x="{bx-8}" y="-62" width="82" height="20" rx="4" fill="#15803d" stroke="{INK}" stroke-width="3.5"/>'
                f'<circle cx="{bx+10}" cy="-64" r="10" fill="#ef4444"/><circle cx="{bx+34}" cy="-68" r="11" fill="#f43f5e"/><circle cx="{bx+56}" cy="-63" r="10" fill="#ef4444"/>'
                for bx in (-155, 88)
            )
            + f'<rect x="-42" y="-16" width="84" height="96" rx="8" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="24" cy="34" r="6" fill="#fbbf24" stroke="{INK}" stroke-width="2.5"/>'
            + f'</g>'
            # Wooden picnic table in foreground
            + f'<rect x="{w*0.18}" y="{h*0.84}" width="210" height="22" rx="5" fill="#b45309" stroke="{INK}" stroke-width="4.5"/>'
            + f'<line x1="{w*0.21}" y1="{h*0.86}" x2="{w*0.19}" y2="{h*0.95}" stroke="#78350f" stroke-width="12"/>'
            + f'<line x1="{w*0.30}" y1="{h*0.86}" x2="{w*0.32}" y2="{h*0.95}" stroke="#78350f" stroke-width="12"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_03_cable_car":
        defs = sky_grad("sk", "#1d4ed8", "#38bdf8", "#e0f2fe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.16, h * 0.18, 52)
            + cloud(w * 0.35, h * 0.72, 2.2, "#ffffff", 0.9)
            + cloud(w * 0.74, h * 0.78, 2.5, "#f1f5f9", 0.92)
            + f'<path d="M0,{h*0.72} L{w*0.28},{h*0.42} L{w*0.58},{h*0.64} L{w*0.84},{h*0.34} L{w},{h*0.52} L{w},{h} L0,{h} Z" fill="#475569" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.84},{h*0.34} L{w*0.76},{h*0.45} L{w*0.85},{h*0.43} L{w*0.92},{h*0.46} Z" fill="#ffffff" stroke="{INK}" stroke-width="3.5"/>'
            # Diagonal steel cable lines
            + f'<line x1="0" y1="{h*0.48}" x2="{w}" y2="{h*0.14}" stroke="{INK}" stroke-width="7"/>'
            + f'<line x1="0" y1="{h*0.51}" x2="{w}" y2="{h*0.17}" stroke="{INK}" stroke-width="4"/>'
            # Red alpine gondola cabin
            + f'<g transform="translate({cx},{h*0.48})">'
            + f'<line x1="0" y1="-165" x2="0" y2="-68" stroke="{INK}" stroke-width="10"/>'
            + f'<rect x="-46" y="-182" width="92" height="26" rx="10" fill="#475569" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="-150" y="-70" width="300" height="205" rx="34" fill="#dc2626" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="-132" y="-44" width="264" height="92" rx="16" fill="#bae6fd" stroke="{INK}" stroke-width="5"/>'
            + f'<line x1="-44" y1="-44" x2="-44" y2="48" stroke="{INK}" stroke-width="5"/>'
            + f'<line x1="44" y1="-44" x2="44" y2="48" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="-150" y="64" width="300" height="24" fill="#f8fafc" stroke="{INK}" stroke-width="4"/>'
            # Little passenger silhouettes smiling inside
            + f'<circle cx="-86" cy="8" r="22" fill="#fed7aa" stroke="{INK}" stroke-width="3.5"/>'
            + f'<circle cx="0" cy="6" r="22" fill="#fed7aa" stroke="{INK}" stroke-width="3.5"/>'
            + f'<circle cx="86" cy="10" r="22" fill="#fed7aa" stroke="{INK}" stroke-width="3.5"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_04_summit_cross":
        defs = sky_grad("sk", "#1e40af", "#60a5fa", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.78, h * 0.22, 60)
            + cloud(w * 0.25, h * 0.24, 1.5) + cloud(w * 0.62, h * 0.30, 1.3)
            # Sweeping far mountain range
            + f'<path d="M0,{h*0.76} L{w*0.18},{h*0.56} L{w*0.36},{h*0.66} L{w*0.62},{h*0.48} L{w*0.86},{h*0.62} L{w},{h*0.52} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="4.5"/>'
            # Foreground rocky summit peak
            + f'<path d="M{w*0.05},{h} L{w*0.36},{h*0.62} L{w*0.52},{h*0.58} L{w*0.72},{h*0.66} L{w*0.95},{h} Z" fill="#94a3b8" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            + f'<path d="M{w*0.36},{h*0.62} L{w*0.52},{h*0.58} L{w*0.48},{h*0.78} L{w*0.26},{h*0.84} Z" fill="#cbd5e1" opacity="0.5"/>'
            # Iconic wooden alpine summit cross
            + f'<rect x="{cx-16}" y="{h*0.18}" width="32" height="{h*0.44}" rx="4" fill="#78350f" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="{cx-135}" y="{h*0.29}" width="270" height="30" rx="4" fill="#92400e" stroke="{INK}" stroke-width="6"/>'
            + f'<circle cx="{cx}" cy="{h*0.305}" r="22" fill="#fbbf24" stroke="{INK}" stroke-width="4.5"/>'
            # Stone cairn at base
            + f'<ellipse cx="{cx-48}" cy="{h*0.64}" rx="28" ry="16" fill="#64748b" stroke="{INK}" stroke-width="4"/>'
            + f'<ellipse cx="{cx+46}" cy="{h*0.65}" rx="32" ry="18" fill="#475569" stroke="{INK}" stroke-width="4"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_05_alpine_cow":
        defs = sky_grad("sk", "#38bdf8", "#93c5fd", "#e0f2fe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.22, h * 0.16, 1.3) + cloud(w * 0.78, h * 0.18, 1.2)
            + f'<path d="M0,{h*0.52} L{w*0.32},{h*0.24} L{w*0.66},{h*0.48} L{w*0.90},{h*0.26} L{w},{h*0.42} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.56}" width="{w}" height="{h*0.44}" fill="#4ade80" stroke="{INK}" stroke-width="5"/>'
            # Wooden pasture fence
            + f'<line x1="0" y1="{h*0.64}" x2="{w}" y2="{h*0.64}" stroke="#92400e" stroke-width="14"/>'
            + f'<line x1="0" y1="{h*0.72}" x2="{w}" y2="{h*0.72}" stroke="#92400e" stroke-width="14"/>'
            + "".join(f'<rect x="{fx}" y="{h*0.58}" width="22" height="190" fill="#78350f" stroke="{INK}" stroke-width="4"/>' for fx in range(80, w, 280))
            # Charming comic alpine cow in foreground
            + f'<g transform="translate({cx},{h*0.72}) scale(1.25)">'
            # Legs
            + f'<rect x="-125" y="45" width="32" height="115" rx="8" fill="#f8fafc" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="-65" y="45" width="32" height="115" rx="8" fill="#e2e8f0" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="65" y="45" width="32" height="115" rx="8" fill="#f8fafc" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="115" y="45" width="32" height="115" rx="8" fill="#e2e8f0" stroke="{INK}" stroke-width="5"/>'
            # Body + brown patches
            + f'<rect x="-165" y="-85" width="330" height="165" rx="68" fill="#ffffff" stroke="{INK}" stroke-width="6"/>'
            + f'<ellipse cx="-45" cy="-28" rx="62" ry="44" fill="#92400e"/>'
            + f'<ellipse cx="92" cy="14" rx="48" ry="38" fill="#78350f"/>'
            # Golden brass cowbell on red strap
            + f'<rect x="-175" y="-58" width="26" height="92" rx="8" fill="#dc2626" stroke="{INK}" stroke-width="4"/>'
            + f'<path d="M-182,34 L-144,34 L-134,82 L-192,82 Z" fill="#facc15" stroke="{INK}" stroke-width="4.5" stroke-linejoin="round"/>'
            # Head & friendly face
            + f'<g transform="translate(-210,-52)">'
            + f'<ellipse cx="-32" cy="-58" rx="22" ry="12" fill="#f5deb3" stroke="{INK}" stroke-width="4" transform="rotate(-35 -32 -58)"/>'
            + f'<ellipse cx="32" cy="-58" rx="22" ry="12" fill="#f5deb3" stroke="{INK}" stroke-width="4" transform="rotate(35 32 -58)"/>'
            + f'<rect x="-66" y="-54" width="132" height="118" rx="46" fill="#92400e" stroke="{INK}" stroke-width="6"/>'
            + f'<ellipse cx="0" cy="36" rx="56" ry="36" fill="#fecdd3" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="-22" cy="-8" r="8" fill="{INK}"/><circle cx="22" cy="-8" r="8" fill="{INK}"/>'
            + f'<circle cx="-18" cy="32" r="6" fill="#9f1239"/><circle cx="18" cy="32" r="6" fill="#9f1239"/>'
            + f'<path d="M-16,52 Q0,64 16,52" fill="none" stroke="{INK}" stroke-width="4" stroke-linecap="round"/>'
            + f'</g></g>'
            + flower(w * 0.14, h * 0.90, 1.3, "#facc15", "#ea580c")
            + flower(w * 0.84, h * 0.88, 1.4, "#ffffff", "#facc15")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_06_mountain_stream":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#f0f9ff")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<path d="M0,{h*0.48} L{w*0.3},{h*0.20} L{w*0.64},{h*0.44} L{w},{h*0.22} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.50}" width="{w}" height="{h*0.50}" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.12, h * 0.54, 1.55) + pine(w * 0.24, h * 0.50, 1.3)
            + pine(w * 0.78, h * 0.52, 1.4) + pine(w * 0.90, h * 0.56, 1.65)
            # Sparkling turquoise stream winding toward foreground
            + f'<path d="M{w*0.46},{h*0.50} Q{w*0.54},{h*0.65} {w*0.40},{h*0.80} Q{w*0.28},{h*0.92} {w*0.22},{h} L{w*0.76},{h} Q{w*0.68},{h*0.86} {w*0.60},{h*0.72} Q{w*0.56},{h*0.60} {w*0.54},{h*0.50} Z" fill="#06b6d4" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.48},{h*0.66} Q{w*0.52},{h*0.72} {w*0.46},{h*0.80}" fill="none" stroke="#e0f2fe" stroke-width="7" stroke-linecap="round"/>'
            + f'<path d="M{w*0.56},{h*0.78} Q{w*0.62},{h*0.86} {w*0.54},{h*0.94}" fill="none" stroke="#e0f2fe" stroke-width="7" stroke-linecap="round"/>'
            # Arched wooden footbridge
            + f'<path d="M{w*0.22},{h*0.72} Q{cx},{h*0.56} {w*0.78},{h*0.72} L{w*0.78},{h*0.77} Q{cx},{h*0.61} {w*0.22},{h*0.77} Z" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.24},{h*0.64} Q{cx},{h*0.48} {w*0.76},{h*0.64}" fill="none" stroke="#78350f" stroke-width="11" stroke-linecap="round"/>'
            # Smooth mossy boulders
            + f'<ellipse cx="{w*0.28}" cy="{h*0.86}" rx="68" ry="38" fill="#94a3b8" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="{w*0.74}" cy="{h*0.88}" rx="82" ry="44" fill="#64748b" stroke="{INK}" stroke-width="5"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_07_edelweiss":
        defs = sky_grad("sk", "#1e3a8a", "#3b82f6", "#93c5fd")
        def edel(x: float, y: float, sc: float) -> str:
            petals = "".join(
                f'<ellipse cx="0" cy="-42" rx="14" ry="36" fill="#f8fafc" stroke="{INK}" stroke-width="3.5" transform="rotate({a})"/>'
                for a in range(0, 360, 40)
            )
            return (
                f'<g transform="translate({x},{y}) scale({sc})">'
                f'<path d="M0,10 Q-12,95 6,170" fill="none" stroke="#166534" stroke-width="10" stroke-linecap="round"/>'
                f'{petals}<circle cx="0" cy="0" r="18" fill="#facc15" stroke="{INK}" stroke-width="3.5"/>'
                f'<circle cx="-6" cy="-5" r="5" fill="#eab308"/><circle cx="7" cy="4" r="5" fill="#eab308"/></g>'
            )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<ellipse cx="{cx}" cy="{h*0.92}" rx="{w*0.65}" ry="{h*0.36}" fill="#475569" stroke="{INK}" stroke-width="6"/>'
            + f'<ellipse cx="{cx}" cy="{h*0.95}" rx="{w*0.58}" ry="{h*0.26}" fill="#15803d" stroke="{INK}" stroke-width="5"/>'
            + edel(w * 0.34, h * 0.48, 1.55)
            + edel(w * 0.62, h * 0.42, 1.8)
            + edel(w * 0.48, h * 0.64, 1.35)
            + flower(w * 0.20, h * 0.74, 2.1, "#1d4ed8", "#fef08a")
            + flower(w * 0.80, h * 0.72, 2.0, "#2563eb", "#fef08a")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_08_trail_signpost":
        defs = sky_grad("sk", "#0ea5e9", "#7dd3fc", "#fef9c3")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.82, h * 0.16, 48)
            + f'<path d="M0,{h*0.60} Q{w*0.4},{h*0.46} {w},{h*0.58} L{w},{h} L0,{h} Z" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.14, h * 0.60, 1.6) + pine(w * 0.28, h * 0.56, 1.3) + pine(w * 0.86, h * 0.58, 1.55)
            # Forking gravel path
            + f'<path d="M{w*0.36},{h} Q{w*0.46},{h*0.80} {w*0.50},{h*0.72} L{w*0.12},{h*0.64} L{w*0.04},{h*0.68} L{w*0.42},{h*0.78} L{w*0.58},{h} Z" fill="#e7d3b0" stroke="{INK}" stroke-width="4.5"/>'
            # Classic yellow Austrian hiking signpost
            + f'<rect x="{cx-16}" y="{h*0.20}" width="32" height="{h*0.62}" rx="6" fill="#78350f" stroke="{INK}" stroke-width="5.5"/>'
            + f'<polygon points="{cx-10},{h*0.26} {cx+250},{h*0.26} {cx+295},{h*0.31} {cx+250},{h*0.36} {cx-10},{h*0.36}" fill="#facc15" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
            + f'<polygon points="{cx+10},{h*0.40} {cx-240},{h*0.40} {cx-285},{h*0.45} {cx-240},{h*0.50} {cx+10},{h*0.50}" fill="#fde047" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
            + f'<rect x="{cx+205}" y="{h*0.28}" width="36" height="22" fill="#dc2626"/>'
            + f'<rect x="{cx+205}" y="{h*0.295}" width="36" height="8" fill="#ffffff"/>'
            + f'<line x1="{cx+24}" y1="{h*0.31}" x2="{cx+176}" y2="{h*0.31}" stroke="{INK}" stroke-width="8" stroke-linecap="round"/>'
            + f'<line x1="{cx-210}" y1="{h*0.45}" x2="{cx-30}" y2="{h*0.45}" stroke="{INK}" stroke-width="8" stroke-linecap="round"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_09_alpenglow_sunset":
        defs = sky_grad("sk", "#312e81", "#db2777", "#fb923c")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(cx, h * 0.44, 96, "#fef08a", "#fdba74")
            + cloud(w * 0.22, h * 0.22, 1.4, "#fbcfe8", 0.78)
            + cloud(w * 0.78, h * 0.26, 1.3, "#fed7aa", 0.75)
            # Glowing pink/coral alpine ridge
            + f'<path d="M0,{h*0.64} L{w*0.20},{h*0.34} L{w*0.40},{h*0.54} L{w*0.62},{h*0.28} L{w*0.84},{h*0.50} L{w},{h*0.36} L{w},{h} L0,{h} Z" fill="#9d174d" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.20},{h*0.34} L{w*0.28},{h*0.46} L{w*0.18},{h*0.46} Z" fill="#fda4af" opacity="0.7"/>'
            + f'<path d="M{w*0.62},{h*0.28} L{w*0.72},{h*0.44} L{w*0.60},{h*0.42} Z" fill="#fdba74" opacity="0.75"/>'
            # Dark foreground silhouette ridge & pines
            + f'<path d="M0,{h*0.76} Q{cx},{h*0.68} {w},{h*0.78} L{w},{h} L0,{h} Z" fill="#1e1b4b" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.12, h * 0.78, 1.5, "#0f172a", "#0f172a")
            + pine(w * 0.24, h * 0.80, 1.2, "#0f172a", "#0f172a")
            + pine(w * 0.82, h * 0.79, 1.6, "#0f172a", "#0f172a")
            + pine(w * 0.92, h * 0.82, 1.3, "#0f172a", "#0f172a")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "alps_10_chalet_porch_tea":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<path d="M0,{h*0.58} L{w*0.25},{h*0.28} L{w*0.56},{h*0.50} L{w*0.84},{h*0.24} L{w},{h*0.46} L{w},{h} L0,{h} Z" fill="#64748b" stroke="{INK}" stroke-width="5"/>'
            # Wooden balcony railing & warm tabletop
            + f'<rect x="0" y="{h*0.58}" width="{w}" height="32" fill="#92400e" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.68}" width="{w}" height="{h*0.32}" fill="#b45309" stroke="{INK}" stroke-width="6"/>'
            + "".join(f'<line x1="0" y1="{int(h*0.76 + i*75)}" x2="{w}" y2="{int(h*0.76 + i*75)}" stroke="#78350f" stroke-width="4"/>' for i in range(4))
            # Enamel steaming alpine tea mug
            + f'<g transform="translate({w*0.34},{h*0.72})">'
            + f'<path d="M62,-42 C108,-42 108,34 62,34" fill="none" stroke="#dc2626" stroke-width="18"/>'
            + f'<path d="M62,-42 C108,-42 108,34 62,34" fill="none" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="-70" y="-76" width="140" height="148" rx="18" fill="#dc2626" stroke="{INK}" stroke-width="6"/>'
            + f'<ellipse cx="0" cy="-76" rx="70" ry="18" fill="#fef3c7" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="0" cy="-76" rx="56" ry="12" fill="#d97706"/>'
            + f'<path d="M-24,-115 Q-40,-155 -16,-195" fill="none" stroke="#fff" stroke-width="8" stroke-linecap="round" opacity="0.85"/>'
            + f'<path d="M18,-120 Q4,-165 28,-205" fill="none" stroke="#fff" stroke-width="8" stroke-linecap="round" opacity="0.85"/>'
            + f'</g>'
            # Cozy pair of leather hiking boots on right
            + f'<g transform="translate({w*0.68},{h*0.76})">'
            + f'<path d="M-110,-90 L-26,-90 L-10,12 L68,28 C82,32 82,66 60,68 L-115,68 Z" fill="#78350f" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            + f'<rect x="-118" y="54" width="194" height="22" rx="6" fill="#1e293b"/>'
            + f'<line x1="-22" y1="-58" x2="10" y2="-46" stroke="#facc15" stroke-width="6" stroke-linecap="round"/>'
            + f'<line x1="-18" y1="-34" x2="16" y2="-22" stroke="#facc15" stroke-width="6" stroke-linecap="round"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    # ===================== SPRING IN THE GARDEN / 2026_iPhone (10 SCENES) =====================
    if scene_id == "garden_01_patio_coffee":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef9c3")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.85, h * 0.16, 54)
            + f'<rect x="0" y="{h*0.46}" width="{w}" height="{h*0.54}" fill="#86efac" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.36}" width="{w}" height="{h*0.16}" fill="#d6d3d1" stroke="{INK}" stroke-width="5"/>'
            + deciduous_tree(w * 0.16, h * 0.36, 1.5, "#16a34a", "#4ade80")
            + deciduous_tree(w * 0.86, h * 0.38, 1.4, "#ec4899", "#f9a8d4")
            # Round garden table with warm gingham tablecloth
            + f'<ellipse cx="{cx}" cy="{h*0.76}" rx="{w*0.34}" ry="{h*0.18}" fill="#fffbeb" stroke="{INK}" stroke-width="6"/>'
            + f'<path d="M{cx-w*0.34},{h*0.76} L{cx-w*0.32},{h} L{cx+w*0.32},{h} L{cx+w*0.34},{h*0.76} Q{cx},{h*0.94} {cx-w*0.34},{h*0.76} Z" fill="#fca5a5" stroke="{INK}" stroke-width="6"/>'
            # Coffee pot & two steaming cups + berry tart
            + f'<ellipse cx="{cx}" cy="{h*0.74}" rx="108" ry="44" fill="#fef3c7" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="{cx}" cy="{h*0.72}" rx="86" ry="34" fill="#d97706" stroke="{INK}" stroke-width="4.5"/>'
            + "".join(f'<circle cx="{cx + ox}" cy="{h*0.71 + oy}" r="11" fill="#e11d48" stroke="{INK}" stroke-width="2.5"/>' for ox, oy in [(-42,-4),(-12,-12),(22,-8),(46,2),(6,8),(-28,10)])
            + f'<rect x="{cx-240}" y="{h*0.64}" width="84" height="68" rx="16" fill="#ffffff" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="{cx+158}" y="{h*0.64}" width="84" height="68" rx="16" fill="#ffffff" stroke="{INK}" stroke-width="5"/>'
            + flower(w * 0.12, h * 0.78, 1.6, "#f43f5e", "#fde047")
            + flower(w * 0.88, h * 0.80, 1.6, "#a855f7", "#fde047")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_02_ginger_cat":
        defs = sky_grad("sk", "#fef08a", "#fde68a", "#fed7aa")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            # Sunbeam diagonal across wooden porch
            + f'<polygon points="{w*0.2},0 {w*0.85},0 {w},{h} {w*0.05},{h}" fill="#ffffff" opacity="0.28"/>'
            # Woven garden chair cushion
            + f'<rect x="{w*0.14}" y="{h*0.22}" width="{w*0.72}" height="{h*0.64}" rx="72" fill="#38bdf8" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="{w*0.18}" y="{h*0.26}" width="{w*0.64}" height="{h*0.56}" rx="56" fill="#7dd3fc" stroke="{INK}" stroke-width="4" stroke-dasharray="16,12"/>'
            # Curled-up fluffy ginger tabby cat sleeping peacefully
            + f'<g transform="translate({cx},{cy+40}) scale(1.45)">'
            + f'<ellipse cx="10" cy="24" rx="185" ry="118" fill="#f97316" stroke="{INK}" stroke-width="6"/>'
            # Tabby stripes
            + f'<path d="M-40,-86 Q-20,-34 -35,-12" fill="none" stroke="#c2410c" stroke-width="14" stroke-linecap="round"/>'
            + f'<path d="M16,-92 Q32,-38 18,-10" fill="none" stroke="#c2410c" stroke-width="14" stroke-linecap="round"/>'
            + f'<path d="M72,-82 Q82,-34 68,-12" fill="none" stroke="#c2410c" stroke-width="14" stroke-linecap="round"/>'
            # Curled tail
            + f'<path d="M168,36 C215,98 92,145 -22,126" fill="none" stroke="#ea580c" stroke-width="42" stroke-linecap="round"/>'
            + f'<path d="M168,36 C215,98 92,145 -22,126" fill="none" stroke="{INK}" stroke-width="6" stroke-linecap="round"/>'
            # Head & happy closed eyes
            + f'<g transform="translate(-112,8)">'
            + f'<polygon points="-64,-34 -80,-96 -20,-64" fill="#f97316" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
            + f'<polygon points="64,-34 80,-96 20,-64" fill="#f97316" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
            + f'<circle cx="0" cy="0" r="76" fill="#fb923c" stroke="{INK}" stroke-width="6"/>'
            + f'<path d="M-42,-4 Q-26,12 -10,-4" fill="none" stroke="{INK}" stroke-width="5.5" stroke-linecap="round"/>'
            + f'<path d="M10,-4 Q26,12 42,-4" fill="none" stroke="{INK}" stroke-width="5.5" stroke-linecap="round"/>'
            + f'<polygon points="-10,16 10,16 0,28" fill="#fb7185" stroke="{INK}" stroke-width="3.5"/>'
            + f'<path d="M-20,36 Q0,48 20,36" fill="none" stroke="{INK}" stroke-width="4" stroke-linecap="round"/>'
            + f'</g></g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_03_cherry_blossoms":
        defs = sky_grad("sk", "#0284c7", "#38bdf8", "#e0f2fe")
        blossoms = "".join(
            flower(bx, by, bs, "#fbcfe8" if i % 2 == 0 else "#f9a8d4", "#facc15")
            for i, (bx, by, bs) in enumerate([
                (w*0.24, h*0.36, 1.8), (w*0.36, h*0.28, 1.5), (w*0.48, h*0.42, 2.0),
                (w*0.60, h*0.32, 1.7), (w*0.72, h*0.44, 1.9), (w*0.82, h*0.30, 1.4),
                (w*0.38, h*0.56, 1.6), (w*0.66, h*0.56, 1.5),
            ])
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.16, h * 0.18, 56)
            + cloud(w * 0.72, h * 0.18, 1.4)
            # Sweeping dark brown cherry tree branch
            + f'<path d="M0,{h*0.66} Q{w*0.36},{h*0.44} {w*0.92},{h*0.28}" fill="none" stroke="#5c3a21" stroke-width="34" stroke-linecap="round"/>'
            + f'<path d="M{w*0.32},{h*0.52} Q{w*0.50},{h*0.58} {w*0.74},{h*0.54}" fill="none" stroke="#5c3a21" stroke-width="20" stroke-linecap="round"/>'
            + blossoms
            # Drifting petals
            + "".join(f'<ellipse cx="{w*px}" cy="{h*py}" rx="14" ry="8" fill="#fbcfe8" stroke="{INK}" stroke-width="2" transform="rotate({rot} {w*px} {h*py})"/>' for px, py, rot in [(0.22,0.72,25),(0.52,0.78,-18),(0.78,0.74,40),(0.88,0.64,-30)])
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_04_robin_fence":
        defs = sky_grad("sk", "#60a5fa", "#bae6fd", "#dcfce7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.28, h * 0.18, 1.3) + cloud(w * 0.76, h * 0.22, 1.2)
            + f'<rect x="0" y="{h*0.62}" width="{w}" height="{h*0.38}" fill="#4ade80" stroke="{INK}" stroke-width="5"/>'
            # Rustic garden picket fence
            + "".join(
                f'<path d="M{fx},{h} L{fx},{h*0.54} L{fx+62},{h*0.46} L{fx+124},{h*0.54} L{fx+124},{h} Z" fill="#fef3c7" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
                for fx in range(40, w, 165)
            )
            + bird_robin(cx, h * 0.36, 3.0, flip=False)
            + flower(w * 0.18, h * 0.86, 1.7, "#fb7185", "#fde047")
            + flower(w * 0.82, h * 0.84, 1.8, "#facc15", "#ea580c")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_05_vintage_bicycle":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef9c3")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.58}" width="{w}" height="{h*0.42}" fill="#86efac" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.78}" width="{w}" height="{h*0.22}" fill="#e7e5e4" stroke="{INK}" stroke-width="5"/>'
            + deciduous_tree(w * 0.18, h * 0.44, 1.7, "#22c55e", "#4ade80")
            # Mint-green vintage Dutch bicycle with flower basket
            + f'<g transform="translate({cx},{h*0.74}) scale(1.25)">'
            + f'<circle cx="-180" cy="36" r="108" fill="none" stroke="{INK}" stroke-width="14"/>'
            + f'<circle cx="-180" cy="36" r="96" fill="none" stroke="#e2e8f0" stroke-width="6"/>'
            + f'<circle cx="180" cy="36" r="108" fill="none" stroke="{INK}" stroke-width="14"/>'
            + f'<circle cx="180" cy="36" r="96" fill="none" stroke="#e2e8f0" stroke-width="6"/>'
            + f'<path d="M-180,36 L-28,36 L-82,-112 L134,-112 L180,36 M-28,36 L134,-112" fill="none" stroke="#10b981" stroke-width="18" stroke-linecap="round" stroke-linejoin="round"/>'
            + f'<path d="M-180,36 L-28,36 L-82,-112 L134,-112 L180,36" fill="none" stroke="{INK}" stroke-width="4" stroke-linecap="round"/>'
            + f'<ellipse cx="-88" cy="-124" rx="46" ry="15" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            # Wicker basket full of blossoms
            + f'<path d="M148,-146 L236,-146 L222,-74 L158,-74 Z" fill="#d97706" stroke="{INK}" stroke-width="5" stroke-linejoin="round"/>'
            + flower(172, -162, 1.0, "#f43f5e", "#fde047")
            + flower(202, -170, 1.1, "#facc15", "#ea580c")
            + flower(224, -158, 0.95, "#a855f7", "#fde047")
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_06_tulips_watering_can":
        defs = sky_grad("sk", "#60a5fa", "#bfdbfe", "#dcfce7")
        tulips = "".join(
            f'<g transform="translate({tx},{h*0.74})">'
            f'<line x1="0" y1="0" x2="0" y2="170" stroke="#15803d" stroke-width="10" stroke-linecap="round"/>'
            f'<path d="M-32,-48 C-32,12 32,12 32,-48 L18,-26 L0,-56 L-18,-26 Z" fill="{col}" stroke="{INK}" stroke-width="4.5" stroke-linejoin="round"/>'
            f'</g>'
            for tx, col in [(w*0.14,"#ef4444"),(w*0.24,"#facc15"),(w*0.34,"#f97316"),(w*0.44,"#ec4899"),(w*0.82,"#ef4444"),(w*0.90,"#facc15")]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.64}" width="{w}" height="{h*0.36}" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
            + tulips
            # Classic green watering can pouring sparkling drops
            + f'<g transform="translate({w*0.63},{h*0.56}) rotate(-18)">'
            + f'<path d="M66,-68 C155,-76 155,68 66,68" fill="none" stroke="#16a34a" stroke-width="24"/>'
            + f'<rect x="-95" y="-82" width="175" height="175" rx="22" fill="#16a34a" stroke="{INK}" stroke-width="6"/>'
            + f'<polygon points="-95,12 -245,-74 -230,-102 -95,-36" fill="#15803d" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            + f'<ellipse cx="-244" cy="-90" rx="18" ry="36" fill="#facc15" stroke="{INK}" stroke-width="5" transform="rotate(-24 -244 -90)"/>'
            + f'</g>'
            + "".join(f'<ellipse cx="{w*dx}" cy="{h*dy}" rx="6" ry="13" fill="#38bdf8" stroke="{INK}" stroke-width="2"/>' for dx, dy in [(0.42,0.58),(0.38,0.64),(0.45,0.66),(0.40,0.72)])
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_07_tomato_patch":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.62}" width="{w}" height="{h*0.38}" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            # Wooden garden bed planks
            + f'<rect x="{w*0.08}" y="{h*0.68}" width="{w*0.84}" height="{h*0.24}" rx="12" fill="#b45309" stroke="{INK}" stroke-width="6"/>'
            # Lush tomato bushes + bright red glossy tomatoes
            + "".join(
                f'<g transform="translate({px},{h*0.52})">'
                f'<rect x="-8" y="-210" width="16" height="390" fill="#a16207" stroke="{INK}" stroke-width="4"/>'
                f'<circle cx="0" cy="-110" r="95" fill="#16a34a" stroke="{INK}" stroke-width="5"/>'
                f'<circle cx="-58" cy="-24" r="76" fill="#22c55e" stroke="{INK}" stroke-width="5"/>'
                f'<circle cx="58" cy="-12" r="78" fill="#15803d" stroke="{INK}" stroke-width="5"/>'
                f'<circle cx="-38" cy="-116" r="28" fill="#ef4444" stroke="{INK}" stroke-width="4.5"/>'
                f'<circle cx="36" cy="-76" r="30" fill="#dc2626" stroke="{INK}" stroke-width="4.5"/>'
                f'<circle cx="-12" cy="8" r="26" fill="#ef4444" stroke="{INK}" stroke-width="4.5"/>'
                f'<circle cx="52" cy="18" r="24" fill="#f97316" stroke="{INK}" stroke-width="4.5"/>'
                f'</g>'
                for px in (w*0.26, w*0.50, w*0.74)
            )
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_08_apple_strudel":
        defs = sky_grad("sk", "#fef3c7", "#fde68a", "#fcd34d")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            # Rustic café wooden table
            + "".join(f'<line x1="0" y1="{y}" x2="{w}" y2="{y}" stroke="#d97706" stroke-width="4" opacity="0.4"/>' for y in range(120, h, 140))
            # Porcelain plate
            + f'<ellipse cx="{cx}" cy="{cy+45}" rx="390" ry="225" fill="#ffffff" stroke="{INK}" stroke-width="7"/>'
            + f'<ellipse cx="{cx}" cy="{cy+45}" rx="320" ry="175" fill="#f8fafc" stroke="#cbd5e1" stroke-width="4"/>'
            # Warm golden apple strudel slice + vanilla sauce pool
            + f'<ellipse cx="{cx+30}" cy="{cy+105}" rx="235" ry="74" fill="#fef08a" stroke="#eab308" stroke-width="4"/>'
            + f'<path d="M{cx-215},{cy+55} L{cx+145},{cy+55} L{cx+195},{cy-62} L{cx-165},{cy-62} Z" fill="#d97706" stroke="{INK}" stroke-width="6.5" stroke-linejoin="round"/>'
            + f'<path d="M{cx-215},{cy+55} L{cx-165},{cy-62} L{cx-165},{cy+88} Z" fill="#92400e" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            # Powdered sugar dust & apple chunks
            + "".join(f'<circle cx="{cx+ox}" cy="{cy+oy}" r="7" fill="#ffffff" opacity="0.88"/>' for ox, oy in [(-90,-22),(-40,-35),(18,-18),(74,-32),(115,-12),(-15,8),(52,14)])
            # Scoop of vanilla ice cream & mint leaf
            + f'<circle cx="{cx+170}" cy="{cy+48}" r="58" fill="#fffbeb" stroke="{INK}" stroke-width="5.5"/>'
            + f'<ellipse cx="{cx+196}" cy="{cy-6}" rx="26" ry="14" fill="#16a34a" stroke="{INK}" stroke-width="4" transform="rotate(-25 {cx+196} {cy-6})"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_09_sunflower_bee":
        defs = sky_grad("sk", "#0ea5e9", "#7dd3fc", "#fef9c3")
        petals = "".join(
            f'<ellipse cx="0" cy="-195" rx="34" ry="88" fill="{"#facc15" if i%2==0 else "#fbbf24"}" stroke="{INK}" stroke-width="4.5" transform="rotate({i*22.5})"/>'
            for i in range(16)
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.2, h * 0.2, 1.3)
            + f'<g transform="translate({w*0.44},{cy+40})">'
            + f'<path d="M0,120 Q-20,300 10,500" fill="none" stroke="#15803d" stroke-width="26" stroke-linecap="round"/>'
            + petals
            + f'<circle cx="0" cy="0" r="132" fill="#78350f" stroke="{INK}" stroke-width="6"/>'
            + f'<circle cx="0" cy="0" r="102" fill="#92400e"/>'
            + f'</g>'
            # Plump cheerful comic bumblebee hovering on right
            + f'<g transform="translate({w*0.76},{h*0.36}) scale(1.25)">'
            + f'<ellipse cx="-14" cy="-56" rx="44" ry="26" fill="#e0f2fe" stroke="{INK}" stroke-width="4" opacity="0.88" transform="rotate(-20 -14 -56)"/>'
            + f'<ellipse cx="22" cy="-54" rx="40" ry="22" fill="#e0f2fe" stroke="{INK}" stroke-width="4" opacity="0.88" transform="rotate(18 22 -54)"/>'
            + f'<ellipse cx="0" cy="0" rx="74" ry="52" fill="#facc15" stroke="{INK}" stroke-width="5.5"/>'
            + f'<rect x="-26" y="-49" width="22" height="98" fill="{INK}"/><rect x="14" y="-48" width="22" height="96" fill="{INK}"/>'
            + f'<circle cx="-46" cy="-8" r="7" fill="{INK}"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "garden_10_balcony_twilight":
        defs = sky_grad("sk", "#1e1b4b", "#7c3aed", "#fb923c")
        bulbs = "".join(
            f'<circle cx="{bx}" cy="{by}" r="28" fill="#fef08a" opacity="0.35"/>'
            f'<circle cx="{bx}" cy="{by}" r="13" fill="#fef9c3" stroke="{INK}" stroke-width="3"/>'
            for bx, by in [(w*0.14,h*0.24),(w*0.28,h*0.31),(w*0.42,h*0.35),(w*0.56,h*0.35),(w*0.70,h*0.31),(w*0.84,h*0.24)]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<path d="M0,{h*0.18} Q{cx},{h*0.46} {w},{h*0.18}" fill="none" stroke="{INK}" stroke-width="5"/>'
            + bulbs
            + f'<path d="M0,{h*0.66} Q{w*0.3},{h*0.56} {w*0.68},{h*0.64} T{w},{h*0.60} L{w},{h} L0,{h} Z" fill="#312e81" stroke="{INK}" stroke-width="5"/>'
            # Balcony railing & terracotta herb pots
            + f'<rect x="0" y="{h*0.72}" width="{w}" height="24" fill="#1e293b"/>'
            + "".join(
                f'<polygon points="{px-46},{h*0.72} {px+46},{h*0.72} {px+34},{h*0.86} {px-34},{h*0.86}" fill="#c2410c" stroke="{INK}" stroke-width="5"/>'
                f'<circle cx="{px}" cy="{h*0.69}" r="42" fill="#16a34a" stroke="{INK}" stroke-width="4.5"/>'
                for px in (w*0.22, w*0.50, w*0.78)
            )
        )
        return svg_doc(w, h, defs, body)

    # ===================== AUTUMN IN THE VALLEY / WACHAU (9 SCENES) =====================
    if scene_id == "autumn_01_vineyards_river":
        defs = sky_grad("sk", "#2563eb", "#93c5fd", "#fde68a")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.78, h * 0.18, 56)
            + cloud(w * 0.24, h * 0.18, 1.3)
            # Far golden hills
            + f'<path d="M0,{h*0.52} Q{w*0.3},{h*0.36} {w*0.65},{h*0.48} T{w},{h*0.40} L{w},{h} L0,{h} Z" fill="#d97706" stroke="{INK}" stroke-width="5"/>'
            # Winding blue river (Danube / Wachau)
            + f'<path d="M0,{h*0.66} Q{w*0.35},{h*0.54} {w*0.68},{h*0.62} T{w},{h*0.52} L{w},{h*0.74} Q{w*0.65},{h*0.80} {w*0.35},{h*0.72} T0,{h*0.82} Z" fill="#2563eb" stroke="{INK}" stroke-width="5"/>'
            # Historic riverside village + white baroque church spire
            + f'<g transform="translate({w*0.68},{h*0.56})">'
            + f'<rect x="-78" y="-36" width="156" height="44" fill="#fef3c7" stroke="{INK}" stroke-width="4"/>'
            + f'<polygon points="-86,-36 0,-64 86,-36" fill="#b91c1c" stroke="{INK}" stroke-width="4"/>'
            + f'<rect x="-18" y="-128" width="36" height="92" fill="#f8fafc" stroke="{INK}" stroke-width="4"/>'
            + f'<polygon points="-24,-128 0,-182 24,-128" fill="#0ea5e9" stroke="{INK}" stroke-width="4"/>'
            + f'</g>'
            # Foreground terraced golden vineyard slopes
            + f'<path d="M0,{h*0.70} Q{w*0.42},{h*0.66} {w},{h*0.82} L{w},{h} L0,{h} Z" fill="#ea580c" stroke="{INK}" stroke-width="5"/>'
            + "".join(f'<path d="M0,{int(h*0.76+i*56)} Q{w*0.42},{int(h*0.72+i*56)} {w},{int(h*0.88+i*56)}" fill="none" stroke="#facc15" stroke-width="14" stroke-dasharray="28,16"/>' for i in range(4))
            + deciduous_tree(w * 0.14, h * 0.72, 1.4, "#b91c1c", "#f97316")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_02_grape_baskets":
        defs = sky_grad("sk", "#f59e0b", "#fcd34d", "#fef3c7")
        grapes = "".join(
            f'<circle cx="{gx}" cy="{gy}" r="24" fill="{col}" stroke="{INK}" stroke-width="3.5"/>'
            for gx, gy, col in [
                (cx-120,cy+10,"#6d28d9"),(cx-82,cy-10,"#7c3aed"),(cx-42,cy+12,"#5b21b6"),
                (cx-100,cy+44,"#7c3aed"),(cx-60,cy+48,"#6d28d9"),(cx-80,cy+80,"#5b21b6"),
                (cx+62,cy+16,"#84cc16"),(cx+104,cy+2,"#a3e635"),(cx+144,cy+18,"#65a30d"),
                (cx+84,cy+50,"#a3e635"),(cx+126,cy+52,"#84cc16"),
            ]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.66}" width="{w}" height="{h*0.34}" fill="#92400e" stroke="{INK}" stroke-width="6"/>'
            # Wicker harvest basket
            + f'<path d="M{cx-260},{cy+40} L{cx+260},{cy+40} L{cx+210},{h*0.84} L{cx-210},{h*0.84} Z" fill="#d97706" stroke="{INK}" stroke-width="7" stroke-linejoin="round"/>'
            + "".join(f'<line x1="{cx-235}" y1="{int(cy+95+i*56)}" x2="{cx+235}" y2="{int(cy+95+i*56)}" stroke="#92400e" stroke-width="6"/>' for i in range(4))
            + grapes
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_03_wine_lane":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            # Warm sunlit European stone houses lining cobblestone alley
            + f'<polygon points="0,0 {w*0.36},{h*0.18} {w*0.36},{h*0.84} 0,{h}" fill="#fde68a" stroke="{INK}" stroke-width="6"/>'
            + f'<polygon points="{w},0 {w*0.64},{h*0.18} {w*0.64},{h*0.84} {w},{h}" fill="#fdba74" stroke="{INK}" stroke-width="6"/>'
            + f'<polygon points="0,{h} {w*0.36},{h*0.80} {w*0.64},{h*0.80} {w},{h}" fill="#a8a29e" stroke="{INK}" stroke-width="6"/>'
            # Hanging green pine Heuriger tavern wreath & iron bracket
            + f'<line x1="{w*0.36}" y1="{h*0.36}" x2="{w*0.48}" y2="{h*0.36}" stroke="{INK}" stroke-width="9"/>'
            + f'<circle cx="{w*0.46}" cy="{h*0.42}" r="42" fill="#15803d" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="{w*0.46}" cy="{h*0.42}" r="18" fill="#bae6fd" stroke="{INK}" stroke-width="4"/>'
            # Distant warm archway
            + f'<rect x="{w*0.36}" y="{h*0.46}" width="{w*0.28}" height="{h*0.34}" fill="#fed7aa" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.44},{h*0.80} L{w*0.44},{h*0.60} A{w*0.06},{w*0.06} 0 0 1 {w*0.56},{h*0.60} L{w*0.56},{h*0.80} Z" fill="#475569" stroke="{INK}" stroke-width="5"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_04_misty_river":
        defs = sky_grad("sk", "#94a3b8", "#e2e8f0", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(cx, h * 0.32, 68, "#fef9c3", "#ffffff")
            + f'<path d="M0,{h*0.56} Q{w*0.28},{h*0.38} {w*0.58},{h*0.52} T{w},{h*0.44} L{w},{h} L0,{h} Z" fill="#64748b" opacity="0.65"/>'
            + f'<rect x="0" y="{h*0.60}" width="{w}" height="{h*0.40}" fill="#93c5fd" stroke="{INK}" stroke-width="4"/>'
            # Soft layered morning mist ribbons
            + f'<ellipse cx="{w*0.32}" cy="{h*0.58}" rx="420" ry="42" fill="#ffffff" opacity="0.72"/>'
            + f'<ellipse cx="{w*0.72}" cy="{h*0.64}" rx="460" ry="46" fill="#ffffff" opacity="0.68"/>'
            + deciduous_tree(w * 0.14, h * 0.72, 1.5, "#d97706", "#f59e0b")
            + deciduous_tree(w * 0.88, h * 0.74, 1.6, "#b45309", "#ea580c")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_05_pumpkin_market":
        defs = sky_grad("sk", "#60a5fa", "#bfdbfe", "#fef3c7")
        stripes = "".join(
            f'<rect x="{w*0.12 + i*(w*0.76/8)}" y="{h*0.16}" width="{w*0.76/8}" height="120" fill="{"#dc2626" if i%2==0 else "#ffffff"}" stroke="{INK}" stroke-width="4"/>'
            for i in range(8)
        )
        pumpkins = "".join(
            f'<g transform="translate({px},{py})">'
            f'<ellipse cx="0" cy="0" rx="58" ry="46" fill="#f97316" stroke="{INK}" stroke-width="5"/>'
            f'<ellipse cx="0" cy="0" rx="30" ry="46" fill="#ea580c" stroke="{INK}" stroke-width="4"/>'
            f'<rect x="-8" y="-62" width="16" height="22" rx="4" fill="#15803d" stroke="{INK}" stroke-width="3.5"/>'
            f'</g>'
            for px, py in [(w*0.26,h*0.68),(w*0.40,h*0.66),(w*0.54,h*0.69),(w*0.68,h*0.67),(w*0.33,h*0.80),(w*0.61,h*0.81)]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="{w*0.14}" y="{h*0.26}" width="24" height="{h*0.66}" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="{w*0.84}" y="{h*0.26}" width="24" height="{h*0.66}" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            + stripes
            + f'<rect x="{w*0.14}" y="{h*0.68}" width="{w*0.72}" height="{h*0.24}" rx="12" fill="#b45309" stroke="{INK}" stroke-width="6"/>'
            + pumpkins
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_06_forest_leaves":
        defs = sky_grad("sk", "#f59e0b", "#fde68a", "#fed7aa")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.56}" width="{w}" height="{h*0.44}" fill="#ea580c" stroke="{INK}" stroke-width="5"/>'
            + f'<polygon points="{w*0.18},{h} {w*0.44},{h*0.56} {w*0.56},{h*0.56} {w*0.82},{h}" fill="#f59e0b" stroke="{INK}" stroke-width="5"/>'
            + "".join(
                deciduous_tree(tx, h * ty, ts, c1, c2)
                for tx, ty, ts, c1, c2 in [
                    (w*0.12,0.58,2.1,"#b91c1c","#ea580c"), (w*0.28,0.52,1.6,"#d97706","#facc15"),
                    (w*0.72,0.52,1.6,"#c2410c","#f59e0b"), (w*0.88,0.58,2.1,"#991b1b","#f97316"),
                ]
            )
            + "".join(f'<ellipse cx="{w*lx}" cy="{h*ly}" rx="16" ry="9" fill="#facc15" stroke="{INK}" stroke-width="2.5" transform="rotate({rot} {w*lx} {h*ly})"/>' for lx, ly, rot in [(0.34,0.72,22),(0.52,0.78,-35),(0.64,0.84,18),(0.44,0.88,-12)])
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_07_castle_ruin":
        defs = sky_grad("sk", "#0284c7", "#7dd3fc", "#fde68a")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.22, h * 0.18, 1.35) + cloud(w * 0.80, h * 0.22, 1.2)
            # Rocky hilltop cliff
            + f'<path d="M0,{h} L{w*0.22},{h*0.54} L{w*0.78},{h*0.54} L{w},{h} Z" fill="#64748b" stroke="{INK}" stroke-width="6"/>'
            # Medieval stone castle ruin with crenellations
            + f'<g transform="translate({cx},{h*0.54})">'
            + f'<rect x="-210" y="-170" width="120" height="170" fill="#cbd5e1" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="-90" y="-120" width="190" height="120" fill="#94a3b8" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="90" y="-235" width="118" height="235" fill="#e2e8f0" stroke="{INK}" stroke-width="6"/>'
            + f'<path d="M-210,-170 L-210,-196 L-184,-196 L-184,-170 L-156,-170 L-156,-196 L-128,-196 L-128,-170" fill="#cbd5e1" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M90,-235 L90,-264 L118,-264 L118,-235 L146,-235 L146,-264 L176,-264 L176,-235" fill="#e2e8f0" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M-22,0 L-22,-58 A28,28 0 0 1 34,-58 L34,0 Z" fill="#1e293b"/>'
            + f'</g>'
            + deciduous_tree(w * 0.16, h * 0.78, 1.8, "#dc2626", "#f97316")
            + deciduous_tree(w * 0.84, h * 0.78, 1.8, "#d97706", "#facc15")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_08_river_ferry":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef3c7")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<path d="M0,{h*0.44} Q{w*0.4},{h*0.32} {w},{h*0.44} L{w},{h} L0,{h} Z" fill="#d97706" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.50}" width="{w}" height="{h*0.50}" fill="#2563eb" stroke="{INK}" stroke-width="5"/>'
            # Charming wooden river ferry
            + f'<g transform="translate({cx},{h*0.66})">'
            + f'<polygon points="-240,0 240,0 190,72 -190,72" fill="#f8fafc" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            + f'<rect x="-150" y="-78" width="210" height="78" rx="10" fill="#dc2626" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="-125" y="-56" width="70" height="40" rx="6" fill="#bae6fd" stroke="{INK}" stroke-width="4"/>'
            + f'<rect x="-35" y="-56" width="70" height="40" rx="6" fill="#bae6fd" stroke="{INK}" stroke-width="4"/>'
            + f'<rect x="12" y="-120" width="24" height="42" fill="#facc15" stroke="{INK}" stroke-width="4"/>'
            + f'</g>'
            + f'<path d="M{w*0.18},{h*0.76} Q{cx},{h*0.79} {w*0.82},{h*0.76}" fill="none" stroke="#bfdbfe" stroke-width="8" stroke-linecap="round"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "autumn_09_abbey_sunset":
        defs = sky_grad("sk", "#4c1d95", "#e11d48", "#fbbf24")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.28, h * 0.36, 78, "#fef08a", "#fdba74")
            + f'<path d="M0,{h*0.60} Q{w*0.45},{h*0.44} {w},{h*0.58} L{w},{h} L0,{h} Z" fill="#451a03" stroke="{INK}" stroke-width="5"/>'
            # Golden baroque abbey silhouette on hill
            + f'<g transform="translate({w*0.62},{h*0.48})">'
            + f'<rect x="-165" y="-65" width="330" height="82" fill="#f59e0b" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="0" cy="-98" rx="48" ry="42" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="-92" y="-142" width="30" height="78" fill="#fbbf24" stroke="{INK}" stroke-width="4.5"/>'
            + f'<rect x="62" y="-142" width="30" height="78" fill="#fbbf24" stroke="{INK}" stroke-width="4.5"/>'
            + f'</g>'
            + f'<rect x="0" y="{h*0.68}" width="{w}" height="{h*0.32}" fill="#1e3a8a" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="{w*0.28}" cy="{h*0.78}" rx="120" ry="18" fill="#fbbf24" opacity="0.72"/>'
        )
        return svg_doc(w, h, defs, body)

    # ===================== CHRISTMAS AT HOME (8 SCENES) =====================
    if scene_id == "xmas_01_living_room_tree":
        defs = sky_grad("sk", "#451a03", "#78350f", "#92400e")
        ornaments = "".join(
            f'<circle cx="{w*0.32+ox}" cy="{h*0.52+oy}" r="14" fill="{col}" stroke="{INK}" stroke-width="3"/>'
            for ox, oy, col in [(-35,-120,"#ef4444"),(28,-95,"#facc15"),(-62,-32,"#facc15"),(46,-18,"#ef4444"),(-82,62,"#ef4444"),(12,56,"#38bdf8"),(86,74,"#facc15")]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.76}" width="{w}" height="{h*0.24}" fill="#5c3a21" stroke="{INK}" stroke-width="6"/>'
            # Snowy night window in center-right with falling snowflakes
            + f'<rect x="{w*0.58}" y="{h*0.14}" width="260" height="250" rx="10" fill="#1e3a8a" stroke="#fef3c7" stroke-width="14"/>'
            + "".join(f'<circle cx="{w*0.58+sx}" cy="{h*0.14+sy}" r="5" fill="#ffffff" opacity="0.88"/>' for sx, sy in [(42,46),(95,88),(178,52),(220,96),(60,175),(195,186),(155,215),(86,210)])
            + f'<line x1="{w*0.58+130}" y1="{h*0.14}" x2="{w*0.58+130}" y2="{h*0.14+250}" stroke="#fef3c7" stroke-width="10"/>'
            + f'<line x1="{w*0.58}" y1="{h*0.14+125}" x2="{w*0.58+260}" y2="{h*0.14+125}" stroke="#fef3c7" stroke-width="10"/>'
            # Glowing brick fireplace with mantlepiece
            + f'<rect x="{w*0.60}" y="{h*0.50}" width="280" height="{h*0.28}" fill="#991b1b" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="{w*0.585}" y="{h*0.485}" width="310" height="24" rx="6" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{w*0.64},{h*0.78} L{w*0.64},{h*0.60} A70,70 0 0 1 {w*0.64+140},{h*0.60} L{w*0.64+140},{h*0.78} Z" fill="#1e293b"/>'
            + f'<path d="M{w*0.64+35},{h*0.78} Q{w*0.64+70},{h*0.58} {w*0.64+105},{h*0.78} Z" fill="#f97316"/>'
            + f'<path d="M{w*0.64+50},{h*0.78} Q{w*0.64+70},{h*0.65} {w*0.64+90},{h*0.78} Z" fill="#fef08a"/>'
            # Tall decorated Christmas tree on left (pine top at y = h*0.74 - 125*3.6 = h*0.365)
            + pine(w * 0.32, h * 0.74, 3.6, "#15803d", "#166534")
            + f'<polygon points="{w*0.32},{h*0.31} {w*0.32+14},{h*0.35} {w*0.32+46},{h*0.35} {w*0.32+20},{h*0.375} {w*0.32+30},{h*0.415} {w*0.32},{h*0.39} {w*0.32-30},{h*0.415} {w*0.32-20},{h*0.375} {w*0.32-46},{h*0.35} {w*0.32-14},{h*0.35}" fill="#fde047" stroke="{INK}" stroke-width="3.5"/>'
            + ornaments
            # Wrapped presents with ribbons underneath
            + f'<rect x="{w*0.18}" y="{h*0.74}" width="88" height="74" rx="6" fill="#dc2626" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="{w*0.18+36}" y="{h*0.74}" width="16" height="74" fill="#fde047"/>'
            + f'<rect x="{w*0.38}" y="{h*0.76}" width="96" height="64" rx="6" fill="#2563eb" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="{w*0.38+40}" y="{h*0.76}" width="16" height="64" fill="#f8fafc"/>'
            + f'<rect x="{w*0.28}" y="{h*0.79}" width="84" height="58" rx="6" fill="#facc15" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="{w*0.28+34}" y="{h*0.79}" width="16" height="58" fill="#dc2626"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_02_advent_wreath":
        defs = sky_grad("sk", "#78350f", "#92400e", "#451a03")
        candles = "".join(
            f'<g transform="translate({cx+ox},{cy+oy})">'
            f'<circle cx="0" cy="-148" r="46" fill="#fef08a" opacity="0.35"/>'
            f'<rect x="-24" y="-120" width="48" height="125" rx="8" fill="#dc2626" stroke="{INK}" stroke-width="5"/>'
            f'<path d="M0,-172 Q18,-140 0,-124 Q-18,-140 0,-172 Z" fill="#fde047" stroke="#f97316" stroke-width="3"/>'
            f'</g>'
            for ox, oy in [(-185,-30),(-62,-72),(62,-72),(185,-30)]
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<ellipse cx="{cx}" cy="{cy+95}" rx="340" ry="155" fill="none" stroke="#166534" stroke-width="96"/>'
            + f'<ellipse cx="{cx}" cy="{cy+95}" rx="340" ry="155" fill="none" stroke="#15803d" stroke-width="64" stroke-dasharray="36,18"/>'
            + f'<ellipse cx="{cx}" cy="{cy+95}" rx="388" ry="202" fill="none" stroke="{INK}" stroke-width="6"/>'
            + candles
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_03_gingerbread":
        defs = sky_grad("sk", "#d97706", "#b45309", "#92400e")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            # Dark baking tray
            + f'<rect x="{w*0.12}" y="{h*0.16}" width="{w*0.76}" height="{h*0.68}" rx="28" fill="#334155" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="{w*0.16}" y="{h*0.21}" width="{w*0.68}" height="{h*0.58}" rx="12" fill="#fef3c7" stroke="{INK}" stroke-width="4"/>'
            # Smiling iced gingerbread men + star cookies
            + "".join(
                f'<g transform="translate({gx},{gy})">'
                f'<circle cx="0" cy="-62" r="36" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
                f'<rect x="-76" y="-26" width="152" height="32" rx="16" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
                f'<rect x="-36" y="-26" width="72" height="84" rx="14" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
                f'<rect x="-36" y="42" width="30" height="58" rx="14" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
                f'<rect x="6" y="42" width="30" height="58" rx="14" fill="#b45309" stroke="{INK}" stroke-width="5"/>'
                f'<circle cx="-12" cy="-68" r="5" fill="#fff"/><circle cx="12" cy="-68" r="5" fill="#fff"/>'
                f'<circle cx="0" cy="4" r="7" fill="#ef4444"/><circle cx="0" cy="28" r="7" fill="#22c55e"/>'
                f'</g>'
                for gx, gy in [(w*0.32,cy),(w*0.52,cy+15),(w*0.70,cy-10)]
            )
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_04_snowman":
        defs = sky_grad("sk", "#1d4ed8", "#60a5fa", "#dbeafe")
        flakes = "".join(f'<circle cx="{(i*173)%w}" cy="{(i*119)%int(h*0.75)}" r="{4+(i%5)}" fill="#ffffff" opacity="0.88"/>' for i in range(42))
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + flakes
            + f'<path d="M0,{h*0.70} Q{cx},{h*0.64} {w},{h*0.72} L{w},{h} L0,{h} Z" fill="#f8fafc" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.16, h * 0.68, 1.5, snow=True) + pine(w * 0.85, h * 0.70, 1.65, snow=True)
            # Jolly comic snowman with red scarf & knit beanie
            + f'<g transform="translate({cx},{h*0.74})">'
            + f'<circle cx="0" cy="30" r="118" fill="#ffffff" stroke="{INK}" stroke-width="6"/>'
            + f'<circle cx="0" cy="-102" r="84" fill="#ffffff" stroke="{INK}" stroke-width="6"/>'
            + f'<circle cx="0" cy="-214" r="58" fill="#ffffff" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="-66" y="-170" width="132" height="28" rx="12" fill="#dc2626" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="24" y="-154" width="32" height="92" rx="10" fill="#dc2626" stroke="{INK}" stroke-width="5"/>'
            + f'<polygon points="0,-212 68,-200 0,-192" fill="#f97316" stroke="{INK}" stroke-width="4" stroke-linejoin="round"/>'
            + f'<circle cx="-18" cy="-226" r="7" fill="{INK}"/><circle cx="18" cy="-226" r="7" fill="{INK}"/>'
            + f'<path d="M-54,-256 C-46,-304 46,-304 54,-256 Z" fill="#1d4ed8" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="0" cy="-306" r="16" fill="#f8fafc" stroke="{INK}" stroke-width="4"/>'
            + f'<circle cx="0" cy="-118" r="8" fill="{INK}"/><circle cx="0" cy="-84" r="8" fill="{INK}"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_05_snowy_forest":
        defs = sky_grad("sk", "#334155", "#94a3b8", "#e2e8f0")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.5, h * 0.24, 62, "#fef9c3", "#ffffff")
            + f'<rect x="0" y="{h*0.64}" width="{w}" height="{h*0.36}" fill="#f8fafc" stroke="{INK}" stroke-width="5"/>'
            + pine(w * 0.12, h * 0.72, 2.2, snow=True)
            + pine(w * 0.30, h * 0.66, 1.75, snow=True)
            + pine(w * 0.70, h * 0.66, 1.75, snow=True)
            + pine(w * 0.88, h * 0.72, 2.2, snow=True)
            + pine(w * 0.50, h * 0.62, 1.35, snow=True)
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_06_wooden_sled":
        defs = sky_grad("sk", "#0284c7", "#7dd3fc", "#f0f9ff")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.84, h * 0.18, 52)
            + f'<path d="M0,{h*0.52} Q{w*0.42},{h*0.46} {w},{h*0.72} L{w},{h} L0,{h} Z" fill="#f8fafc" stroke="{INK}" stroke-width="6"/>'
            + pine(w * 0.14, h * 0.50, 1.3, snow=True) + pine(w * 0.86, h * 0.64, 1.4, snow=True)
            # Vintage curved-runner wooden toboggan
            + f'<g transform="translate({cx},{h*0.68}) rotate(12) scale(1.35)">'
            + f'<path d="M-190,62 L175,62 C215,62 225,18 195,8" fill="none" stroke="#92400e" stroke-width="18" stroke-linecap="round"/>'
            + f'<line x1="-130" y1="60" x2="-130" y2="-4" stroke="#78350f" stroke-width="16"/>'
            + f'<line x1="110" y1="60" x2="110" y2="-4" stroke="#78350f" stroke-width="16"/>'
            + f'<rect x="-175" y="-26" width="335" height="28" rx="8" fill="#d97706" stroke="{INK}" stroke-width="5.5"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_07_cocoa_window":
        defs = sky_grad("sk", "#0f172a", "#1e3a8a", "#3b82f6")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + "".join(f'<circle cx="{(i*197)%w}" cy="{(i*131)%int(h*0.72)}" r="{4+(i%4)}" fill="#ffffff" opacity="0.85"/>' for i in range(36))
            + pine(w * 0.22, h * 0.64, 1.5, snow=True) + pine(w * 0.78, h * 0.66, 1.6, snow=True)
            # Warm timber windowsill & frame
            + f'<rect x="0" y="{h*0.68}" width="{w}" height="{h*0.32}" fill="#78350f" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="0" y="0" width="60" height="{h}" fill="#fef3c7" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="{w-60}" y="0" width="60" height="{h}" fill="#fef3c7" stroke="{INK}" stroke-width="6"/>'
            # Steaming hot chocolate mug
            + f'<g transform="translate({cx},{h*0.66}) scale(1.25)">'
            + f'<path d="M84,-45 C140,-45 140,42 84,42" fill="none" stroke="#1d4ed8" stroke-width="20"/>'
            + f'<rect x="-86" y="-84" width="172" height="172" rx="22" fill="#1d4ed8" stroke="{INK}" stroke-width="6"/>'
            + f'<ellipse cx="0" cy="-84" rx="86" ry="22" fill="#78350f" stroke="{INK}" stroke-width="5"/>'
            + f'<circle cx="-20" cy="-86" r="14" fill="#fff"/><circle cx="18" cy="-80" r="13" fill="#fff"/>'
            + f'<path d="M-24,-128 Q-44,-176 -16,-220" fill="none" stroke="#ffffff" stroke-width="9" stroke-linecap="round" opacity="0.8"/>'
            + f'<path d="M26,-132 Q8,-182 36,-228" fill="none" stroke="#ffffff" stroke-width="9" stroke-linecap="round" opacity="0.8"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "xmas_08_winter_robin":
        defs = sky_grad("sk", "#334155", "#64748b", "#cbd5e1")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + "".join(f'<circle cx="{(i*151)%w}" cy="{(i*97)%h}" r="{4+(i%5)}" fill="#ffffff" opacity="0.85"/>' for i in range(44))
            + f'<path d="M0,{h*0.68} Q{cx},{h*0.56} {w},{h*0.62}" fill="none" stroke="#5c3a21" stroke-width="32" stroke-linecap="round"/>'
            + f'<path d="M0,{h*0.66} Q{cx},{h*0.54} {w},{h*0.60}" fill="none" stroke="#f8fafc" stroke-width="14" stroke-linecap="round"/>'
            # Bright red holly berries
            + "".join(f'<circle cx="{w*bx}" cy="{h*by}" r="18" fill="#dc2626" stroke="{INK}" stroke-width="4"/>' for bx, by in [(0.24,0.62),(0.27,0.65),(0.76,0.58),(0.79,0.61)])
            + bird_robin(cx, h * 0.44, 3.2, flip=True)
        )
        return svg_doc(w, h, defs, body)

    # ===================== VIENNA CITY TRIP (6 SCENES) =====================
    if scene_id == "vienna_01_red_tram":
        defs = sky_grad("sk", "#2563eb", "#60a5fa", "#dbeafe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.22, h * 0.16, 1.3) + cloud(w * 0.78, h * 0.14, 1.2)
            # Pastel baroque facades
            + f'<rect x="0" y="{h*0.18}" width="{w*0.36}" height="{h*0.56}" fill="#fef08a" stroke="{INK}" stroke-width="5.5"/>'
            + f'<rect x="{w*0.36}" y="{h*0.14}" width="{w*0.32}" height="{h*0.60}" fill="#fbcfe8" stroke="{INK}" stroke-width="5.5"/>'
            + f'<rect x="{w*0.68}" y="{h*0.20}" width="{w*0.32}" height="{h*0.54}" fill="#bae6fd" stroke="{INK}" stroke-width="5.5"/>'
            + "".join(
                f'<rect x="{wx}" y="{wy}" width="54" height="82" rx="6" fill="#334155" stroke="{INK}" stroke-width="4"/>'
                for wx in range(60, w - 60, 145) for wy in (int(h*0.26), int(h*0.44))
            )
            # Cobblestone street & rails
            + f'<rect x="0" y="{h*0.72}" width="{w}" height="{h*0.28}" fill="#94a3b8" stroke="{INK}" stroke-width="5"/>'
            + f'<line x1="0" y1="{h*0.86}" x2="{w}" y2="{h*0.86}" stroke="#475569" stroke-width="7"/>'
            # Iconic vintage red-and-white Vienna tram
            + f'<g transform="translate({cx},{h*0.72})">'
            + f'<path d="M-40,-210 L0,-275 L40,-210" fill="none" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="-340" y="-210" width="680" height="235" rx="34" fill="#dc2626" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="-340" y="-128" width="680" height="96" fill="#ffffff" stroke="{INK}" stroke-width="5"/>'
            + "".join(f'<rect x="{tx}" y="-114" width="108" height="68" rx="10" fill="#bae6fd" stroke="{INK}" stroke-width="4.5"/>' for tx in (-290,-150,-10,130))
            + f'<circle cx="-290" cy="-8" r="18" fill="#fef08a" stroke="{INK}" stroke-width="4"/>'
            + f'<circle cx="290" cy="-8" r="18" fill="#fef08a" stroke="{INK}" stroke-width="4"/>'
            + f'</g>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "vienna_02_cafe_terrace":
        defs = sky_grad("sk", "#38bdf8", "#93c5fd", "#fef9c3")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.10}" width="{w}" height="{h*0.64}" fill="#fef3c7" stroke="{INK}" stroke-width="6"/>'
            + f'<rect x="0" y="{h*0.70}" width="{w}" height="{h*0.30}" fill="#d6d3d1" stroke="{INK}" stroke-width="5"/>'
            # Burgundy café awning
            + f'<polygon points="{w*0.08},{h*0.26} {w*0.92},{h*0.26} {w*0.96},{h*0.44} {w*0.04},{h*0.44}" fill="#9f1239" stroke="{INK}" stroke-width="6"/>'
            # Bistro marble tables & coffee cups
            + "".join(
                f'<g transform="translate({tx},{h*0.78})">'
                f'<line x1="0" y1="0" x2="0" y2="110" stroke="{INK}" stroke-width="14"/>'
                f'<ellipse cx="0" cy="0" rx="124" ry="34" fill="#ffffff" stroke="{INK}" stroke-width="5.5"/>'
                f'<rect x="-46" y="-44" width="38" height="36" rx="8" fill="#f8fafc" stroke="{INK}" stroke-width="4"/>'
                f'<rect x="14" y="-44" width="38" height="36" rx="8" fill="#f8fafc" stroke="{INK}" stroke-width="4"/>'
                f'</g>'
                for tx in (w*0.28, w*0.72)
            )
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "vienna_03_opera_dusk":
        defs = sky_grad("sk", "#0f172a", "#1e3a8a", "#c084fc")
        arches = "".join(
            f'<path d="M{ax},{h*0.78} L{ax},{h*0.56} A44,44 0 0 1 {ax+88},{h*0.56} L{ax+88},{h*0.78} Z" fill="#fef08a" stroke="{INK}" stroke-width="5"/>'
            for ax in range(int(w*0.16), int(w*0.80), 130)
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="{w*0.08}" y="{h*0.30}" width="{w*0.84}" height="{h*0.48}" fill="#e7e5e4" stroke="{INK}" stroke-width="6"/>'
            + f'<polygon points="{w*0.12},{h*0.30} {cx},{h*0.16} {w*0.88},{h*0.30}" fill="#0f766e" stroke="{INK}" stroke-width="6"/>'
            + arches
            + f'<rect x="0" y="{h*0.78}" width="{w}" height="{h*0.22}" fill="#334155" stroke="{INK}" stroke-width="5"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "vienna_04_sachertorte":
        defs = sky_grad("sk", "#fef3c7", "#fde68a", "#fed7aa")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            # Silver Viennese coffeehouse tray
            + f'<ellipse cx="{cx}" cy="{cy+40}" rx="460" ry="255" fill="#e2e8f0" stroke="{INK}" stroke-width="7"/>'
            # Glazed chocolate cake wedge on white plate
            + f'<ellipse cx="{cx-120}" cy="{cy+70}" rx="205" ry="118" fill="#ffffff" stroke="{INK}" stroke-width="5.5"/>'
            + f'<polygon points="{cx-250},{cy+82} {cx-20},{cy+82} {cx-60},{cy-52} {cx-220},{cy-52}" fill="#451a03" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
            + f'<line x1="{cx-240}" y1="{cy+20}" x2="{cx-36}" y2="{cy+20}" stroke="#f97316" stroke-width="10"/>'
            + f'<circle cx="{cx+12}" cy="{cy+52}" r="42" fill="#fffbeb" stroke="{INK}" stroke-width="4.5"/>'
            # Steaming Melange coffee cup on right
            + f'<ellipse cx="{cx+205}" cy="{cy+36}" rx="122" ry="74" fill="#ffffff" stroke="{INK}" stroke-width="5.5"/>'
            + f'<ellipse cx="{cx+205}" cy="{cy+16}" rx="84" ry="52" fill="#d97706" stroke="{INK}" stroke-width="5"/>'
            + f'<ellipse cx="{cx+205}" cy="{cy+12}" rx="68" ry="38" fill="#fef3c7"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "vienna_05_ferris_wheel":
        defs = sky_grad("sk", "#312e81", "#f43f5e", "#fde047")
        r = min(w, h) * 0.34
        spokes = "".join(
            f'<line x1="{cx}" y1="{cy-20}" x2="{cx+r*math.cos(math.radians(a))}" y2="{cy-20+r*math.sin(math.radians(a))}" stroke="{INK}" stroke-width="5"/>'
            f'<rect x="{cx+r*math.cos(math.radians(a))-24}" y="{cy-20+r*math.sin(math.radians(a))-12}" width="48" height="34" rx="8" fill="#dc2626" stroke="{INK}" stroke-width="4"/>'
            for a in range(0, 360, 24)
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.22, h * 0.34, 68, "#fef08a", "#fdba74")
            + f'<line x1="{cx}" y1="{cy-20}" x2="{cx-160}" y2="{h}" stroke="{INK}" stroke-width="18"/>'
            + f'<line x1="{cx}" y1="{cy-20}" x2="{cx+160}" y2="{h}" stroke="{INK}" stroke-width="18"/>'
            + f'<circle cx="{cx}" cy="{cy-20}" r="{r}" fill="none" stroke="{INK}" stroke-width="12"/>'
            + spokes
            + f'<circle cx="{cx}" cy="{cy-20}" r="28" fill="#facc15" stroke="{INK}" stroke-width="5"/>'
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "vienna_06_park_fountain":
        defs = sky_grad("sk", "#0ea5e9", "#7dd3fc", "#e0f2fe")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.24, h * 0.16, 1.3) + cloud(w * 0.78, h * 0.20, 1.2)
            + f'<rect x="0" y="{h*0.58}" width="{w}" height="{h*0.42}" fill="#4ade80" stroke="{INK}" stroke-width="5"/>'
            + deciduous_tree(w * 0.14, h * 0.56, 1.6, "#16a34a", "#4ade80")
            + deciduous_tree(w * 0.86, h * 0.56, 1.6, "#16a34a", "#4ade80")
            # Tiered stone fountain + sparkling water arcs
            + f'<ellipse cx="{cx}" cy="{h*0.80}" rx="310" ry="96" fill="#38bdf8" stroke="{INK}" stroke-width="7"/>'
            + f'<rect x="{cx-36}" y="{h*0.42}" width="72" height="{h*0.36}" fill="#e2e8f0" stroke="{INK}" stroke-width="5.5"/>'
            + f'<ellipse cx="{cx}" cy="{h*0.52}" rx="145" ry="38" fill="#cbd5e1" stroke="{INK}" stroke-width="5.5"/>'
            + f'<path d="M{cx},{h*0.42} Q{cx-115},{h*0.20} {cx-185},{h*0.76}" fill="none" stroke="#bae6fd" stroke-width="10" stroke-linecap="round"/>'
            + f'<path d="M{cx},{h*0.42} Q{cx+115},{h*0.20} {cx+185},{h*0.76}" fill="none" stroke="#bae6fd" stroke-width="10" stroke-linecap="round"/>'
        )
        return svg_doc(w, h, defs, body)

    # ===================== SUMMER BY THE LAKE (5 SCENES) =====================
    if scene_id == "lake_01_pier_turquoise":
        defs = sky_grad("sk", "#0284c7", "#38bdf8", "#fef9c3")
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.76, h * 0.18, 56)
            + cloud(w * 0.26, h * 0.16, 1.35)
            + f'<path d="M0,{h*0.50} Q{w*0.28},{h*0.32} {w*0.58},{h*0.46} T{w},{h*0.38} L{w},{h} L0,{h} Z" fill="#15803d" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.50}" width="{w}" height="{h*0.50}" fill="#06b6d4" stroke="{INK}" stroke-width="5"/>'
            + "".join(f'<line x1="{w*rx}" y1="{h*ry}" x2="{w*(rx+0.12)}" y2="{h*ry}" stroke="#cffafe" stroke-width="6" stroke-linecap="round"/>' for rx, ry in [(0.12,0.60),(0.72,0.64),(0.16,0.78),(0.76,0.82)])
            # Perspective wooden pier stretching out into turquoise lake
            + f'<polygon points="{w*0.22},{h} {w*0.42},{h*0.56} {w*0.58},{h*0.56} {w*0.78},{h}" fill="#b45309" stroke="{INK}" stroke-width="6"/>'
            + "".join(f'<line x1="{w*(0.42-i*0.036)}" y1="{h*(0.56+i*0.08)}" x2="{w*(0.58+i*0.036)}" y2="{h*(0.56+i*0.08)}" stroke="{INK}" stroke-width="4.5"/>' for i in range(1, 6))
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "lake_02_sailboats":
        defs = sky_grad("sk", "#0ea5e9", "#7dd3fc", "#e0f2fe")
        def sailboat(bx: float, by: float, sc: float, sail1: str, sail2: str) -> str:
            return (
                f'<g transform="translate({bx},{by}) scale({sc})">'
                f'<polygon points="-10,-195 -10,-10 108,-10" fill="{sail1}" stroke="{INK}" stroke-width="5" stroke-linejoin="round"/>'
                f'<polygon points="-24,-160 -24,-10 -104,-10" fill="{sail2}" stroke="{INK}" stroke-width="5" stroke-linejoin="round"/>'
                f'<polygon points="-122,4 128,4 94,46 -94,46" fill="#ffffff" stroke="{INK}" stroke-width="5.5" stroke-linejoin="round"/>'
                f'</g>'
            )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + cloud(w * 0.22, h * 0.16, 1.3) + cloud(w * 0.76, h * 0.14, 1.2)
            + f'<path d="M0,{h*0.52} Q{w*0.4},{h*0.40} {w},{h*0.50} L{w},{h} L0,{h} Z" fill="#16a34a" stroke="{INK}" stroke-width="5"/>'
            + f'<rect x="0" y="{h*0.52}" width="{w}" height="{h*0.48}" fill="#0284c7" stroke="{INK}" stroke-width="5"/>'
            + sailboat(w * 0.30, h * 0.70, 1.35, "#ffffff", "#ef4444")
            + sailboat(w * 0.66, h * 0.64, 1.05, "#fef08a", "#2563eb")
            + sailboat(w * 0.80, h * 0.78, 0.82, "#ffffff", "#f97316")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "lake_03_rowboat_reeds":
        defs = sky_grad("sk", "#38bdf8", "#bae6fd", "#fef9c3")
        reeds = "".join(
            f'<line x1="{rx}" y1="{h}" x2="{rx+18}" y2="{h*0.52}" stroke="#15803d" stroke-width="8" stroke-linecap="round"/>'
            f'<ellipse cx="{rx+14}" cy="{h*0.60}" rx="10" ry="26" fill="#78350f" stroke="{INK}" stroke-width="3"/>'
            for rx in (w*0.08, w*0.13, w*0.18, w*0.84, w*0.89, w*0.93)
        )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + f'<rect x="0" y="{h*0.46}" width="{w}" height="{h*0.54}" fill="#0ea5e9" stroke="{INK}" stroke-width="5"/>'
            # Moored blue-and-white wooden rowboat
            + f'<g transform="translate({cx},{h*0.72})">'
            + f'<path d="M-240,-10 Q0,110 240,-10 L200,-42 Q0,18 -200,-42 Z" fill="#ffffff" stroke="{INK}" stroke-width="6.5" stroke-linejoin="round"/>'
            + f'<path d="M-210,-12 Q0,66 210,-12" fill="none" stroke="#1d4ed8" stroke-width="18"/>'
            + f'<line x1="-110" y1="-26" x2="140" y2="-66" stroke="#b45309" stroke-width="12" stroke-linecap="round"/>'
            + f'</g>'
            + reeds
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "lake_04_ice_cream":
        defs = sky_grad("sk", "#0ea5e9", "#7dd3fc", "#fef08a")
        def cone(ix: float, iy: float, rot: float, s1: str, s2: str) -> str:
            return (
                f'<g transform="translate({ix},{iy}) rotate({rot})">'
                f'<polygon points="-76,0 76,0 0,245" fill="#d97706" stroke="{INK}" stroke-width="6" stroke-linejoin="round"/>'
                f'<circle cx="0" cy="-22" r="76" fill="{s1}" stroke="{INK}" stroke-width="6"/>'
                f'<circle cx="0" cy="-108" r="64" fill="{s2}" stroke="{INK}" stroke-width="6"/>'
                f'</g>'
            )
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + sun_disc(w * 0.82, h * 0.16, 56)
            + f'<rect x="0" y="{h*0.64}" width="{w}" height="{h*0.36}" fill="#06b6d4" stroke="{INK}" stroke-width="5"/>'
            + cone(w * 0.36, h * 0.56, -10, "#86efac", "#fb7185")
            + cone(w * 0.64, h * 0.58, 12, "#fef3c7", "#a855f7")
        )
        return svg_doc(w, h, defs, body)

    if scene_id == "lake_05_campfire_twilight":
        defs = sky_grad("sk", "#0f172a", "#1e1b4b", "#312e81")
        stars = "".join(f'<circle cx="{(i*181)%w}" cy="{(i*73)%int(h*0.44)}" r="{3+(i%3)}" fill="#fef9c3"/>' for i in range(36))
        body = (
            f'<rect width="{w}" height="{h}" fill="url(#sk)"/>'
            + stars
            + f'<circle cx="{w*0.80}" cy="{h*0.18}" r="42" fill="#fef08a"/>'
            + f'<rect x="0" y="{h*0.50}" width="{w}" height="{h*0.24}" fill="#1e3a8a" stroke="{INK}" stroke-width="4"/>'
            + f'<rect x="0" y="{h*0.72}" width="{w}" height="{h*0.28}" fill="#1e293b" stroke="{INK}" stroke-width="5"/>'
            # Glowing campfire
            + f'<circle cx="{cx}" cy="{h*0.74}" r="220" fill="#f97316" opacity="0.22"/>'
            + f'<path d="M{cx-82},{h*0.84} Q{cx},{h*0.46} {cx+82},{h*0.84} Z" fill="#f97316" stroke="{INK}" stroke-width="5"/>'
            + f'<path d="M{cx-46},{h*0.84} Q{cx},{h*0.58} {cx+46},{h*0.84} Z" fill="#fde047"/>'
            + "".join(f'<ellipse cx="{cx+ox}" cy="{h*0.86}" rx="34" ry="20" fill="#64748b" stroke="{INK}" stroke-width="4.5"/>' for ox in (-110,-54,0,54,110))
        )
        return svg_doc(w, h, defs, body)

    raise ValueError(f"Unknown scene: {scene_id}")


def render_collage_svg(img_a: Path, img_b: Path, layout: str) -> str:
    """Renders a clean Picasa-style white 4:3 comic collage with intentional space for Picasa text overlays."""
    w, h = 1600, 1200
    b64_a = base64.b64encode(img_a.read_bytes()).decode("ascii")
    b64_b = base64.b64encode(img_b.read_bytes()).decode("ascii")
    defs = '''<filter id="drop" x="-10%" y="-10%" width="125%" height="125%">
      <feDropShadow dx="0" dy="10" stdDeviation="12" flood-color="#0f172a" flood-opacity="0.26"/>
    </filter>'''
    if layout == "top_right_text":
        # Left tall photo + lower-right photo, leaving crisp open white space in top-right (just like Lech 2020.jpg!)
        body = (
            f'<rect width="{w}" height="{h}" fill="#ffffff"/>'
            f'<g filter="url(#drop)"><image href="data:image/jpeg;base64,{b64_a}" x="52" y="54" width="760" height="1090" preserveAspectRatio="xMidYMid slice"/></g>'
            f'<g filter="url(#drop)"><image href="data:image/jpeg;base64,{b64_b}" x="856" y="454" width="692" height="690" preserveAspectRatio="xMidYMid slice"/></g>'
        )
    else:
        # Top side-by-side photos leaving crisp white caption band along bottom!
        body = (
            f'<rect width="{w}" height="{h}" fill="#ffffff"/>'
            f'<g filter="url(#drop)"><image href="data:image/jpeg;base64,{b64_a}" x="56" y="56" width="724" height="820" preserveAspectRatio="xMidYMid slice"/></g>'
            f'<g filter="url(#drop)"><image href="data:image/jpeg;base64,{b64_b}" x="820" y="56" width="724" height="820" preserveAspectRatio="xMidYMid slice"/></g>'
        )
    return svg_doc(w, h, defs, body)


def render_svg_to_jpeg(svg_text: str, out_jpg: Path, w: int, h: int, dt_iso: str) -> None:
    out_jpg.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        svg_p = Path(td) / "scene.svg"
        png_p = Path(td) / "scene.png"
        svg_p.write_text(svg_text, encoding="utf-8")
        subprocess.run(
            [RSVG_CONVERT, "-w", str(w), "-h", str(h), str(svg_p), "-o", str(png_p)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            [SIPS, "-s", "format", "jpeg", "-s", "formatOptions", "88", str(png_p), "--out", str(out_jpg)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    inject_exif_datetime(out_jpg, dt_iso)


# ---------------------------------------------------------------------------
# Catalog Definition (50 Distinct Comic Photos across 7 Folders & 6 Albums)
# ---------------------------------------------------------------------------
CATALOG = [
    # Folder: 2026_Alpine_Hike (10 photos)
    ("alps_01_meadow_couple",   "2026_Alpine_Hike",  "IMG_5101.jpg", 1600, 1200, "2026-07-18T09:42:15", "Sunny morning on the alpine meadow",          "Sonniger Morgen auf der Alm"),
    ("alps_02_mountain_hut",    "2026_Alpine_Hike",  "IMG_5102.jpg", 1600, 1200, "2026-07-18T11:15:30", "Coffee stop at the mountain hut",             "Kaffeepause bei der Berghütte"),
    ("alps_03_cable_car",       "2026_Alpine_Hike",  "IMG_5103.jpg", 1600, 1200, "2026-07-18T12:08:10", "Up above the clouds in the red cable car",    "Mit der roten Gondel über den Wolken"),
    ("alps_04_summit_cross",    "2026_Alpine_Hike",  "IMG_5104.jpg", 1200, 1600, "2026-07-18T13:25:44", "Made it to the summit cross!",                "Geschafft — oben am Gipfelkreuz!"),
    ("alps_05_alpine_cow",      "2026_Alpine_Hike",  "IMG_5105.jpg", 1600, 1200, "2026-07-18T14:12:05", "Friendly neighbor on the pasture",            "Freundliche Nachbarin auf der Weide"),
    ("alps_06_mountain_stream", "2026_Alpine_Hike",  "IMG_5106.jpg", 1600, 1200, "2026-07-18T15:04:19", "Ice-cold mountain stream",                    "Glasklarer Gebirgsbach"),
    ("alps_07_edelweiss",       "2026_Alpine_Hike",  "IMG_5107.jpg", 1200, 1600, "2026-07-18T15:48:52", "Wild edelweiss along the trail",              "Edelweiß und Enzian am Wegesrand"),
    ("alps_08_trail_signpost",  "2026_Alpine_Hike",  "IMG_5108.jpg", 1600, 1200, "2026-07-18T16:30:11", "Which trail back to the valley?",             "Welcher Weg führt zurück ins Tal?"),
    ("alps_09_alpenglow_sunset","2026_Alpine_Hike",  "IMG_5109.jpg", 1600, 1200, "2026-07-18T20:14:08", "Evening alpenglow over the peaks",            "Abendrot über den Gipfeln"),
    ("alps_10_chalet_porch_tea","2026_Alpine_Hike",  "IMG_5110.jpg", 1600, 1200, "2026-07-19T08:22:40", "Hot tea on the chalet porch",                 "Heißer Tee auf der Hüttenterrasse"),

    # Folder: 2026_iPhone (PINNED! 10 spring & everyday photos)
    ("garden_01_patio_coffee",  "2026_iPhone",       "IMG_4801.jpg", 1600, 1200, "2026-05-10T15:18:22", "Sunday coffee and berry cake on the patio",   "Sonntagskaffee und Kuchen im Garten"),
    ("garden_02_ginger_cat",    "2026_iPhone",       "IMG_4802.jpg", 1600, 1200, "2026-05-11T13:45:10", "Leo napping in his favorite sunbeam",         "Leo schläft in der Mittagssonne"),
    ("garden_03_cherry_blossoms","2026_iPhone",      "IMG_4803.jpg", 1600, 1200, "2026-05-12T09:10:05", "Cherry trees in full bloom",                  "Kirschblüte im vollen Glanz"),
    ("garden_04_robin_fence",   "2026_iPhone",       "IMG_4804.jpg", 1200, 1600, "2026-05-14T08:05:33", "Morning visitor on the garden fence",         "Rotkehlchen am Gartenzaun"),
    ("garden_05_vintage_bicycle","2026_iPhone",      "IMG_4805.jpg", 1600, 1200, "2026-05-16T11:30:48", "Ready for a spring bike ride",                "Bereit für die Frühlingsradtour"),
    ("garden_06_tulips_watering_can","2026_iPhone",  "IMG_4806.jpg", 1600, 1200, "2026-05-17T17:12:00", "Watering the tulips after a sunny day",       "Tulpen gießen am Abend"),
    ("garden_07_tomato_patch",  "2026_iPhone",       "IMG_4807.jpg", 1600, 1200, "2026-05-21T16:40:15", "First ripe tomatoes in the raised bed",       "Die ersten reifen Tomaten im Hochbeet"),
    ("garden_08_apple_strudel", "2026_iPhone",       "IMG_4808.jpg", 1600, 1200, "2026-05-24T15:02:19", "Freshly baked apple strudel",                 "Frisch gebackener Apfelstrudel"),
    ("garden_09_sunflower_bee", "2026_iPhone",       "IMG_4809.jpg", 1200, 1600, "2026-05-28T10:55:04", "Busy bumblebee on the sunflower",             "Fleißige Hummel auf der Sonnenblume"),
    ("garden_10_balcony_twilight","2026_iPhone",     "IMG_4810.jpg", 1600, 1200, "2026-05-30T21:05:40", "Warm summer evening on the balcony",          "Lauer Abend am Balkon"),

    # Folder: 2025_Christmas (8 winter & Christmas photos)
    ("xmas_01_living_room_tree","2025_Christmas",    "IMG_3901.jpg", 1600, 1200, "2025-12-24T18:30:00", "Christmas Eve by the glowing tree",           "Heiligabend beim leuchtenden Christbaum"),
    ("xmas_02_advent_wreath",   "2025_Christmas",    "IMG_3902.jpg", 1600, 1200, "2025-12-21T17:15:20", "All four candles lit on the Advent wreath",   "Alle vier Kerzen am Adventkranz"),
    ("xmas_03_gingerbread",     "2025_Christmas",    "IMG_3903.jpg", 1600, 1200, "2025-12-22T14:40:12", "Fresh gingerbread cookies from the oven",     "Frische Lebkuchen aus dem Ofen"),
    ("xmas_04_snowman",         "2025_Christmas",    "IMG_3904.jpg", 1200, 1600, "2025-12-25T11:20:35", "New friend in the front yard",                "Schneemann im Vorgarten"),
    ("xmas_05_snowy_forest",    "2025_Christmas",    "IMG_3905.jpg", 1600, 1200, "2025-12-26T10:05:50", "Quiet winter walk through snowy pines",       "Stiller Winterspaziergang im verschneiten Wald"),
    ("xmas_06_wooden_sled",     "2025_Christmas",    "IMG_3906.jpg", 1600, 1200, "2025-12-26T13:50:18", "Classic wooden sled on the hill",             "Holzrodel auf dem verschneiten Hügel"),
    ("xmas_07_cocoa_window",    "2025_Christmas",    "IMG_3907.jpg", 1600, 1200, "2025-12-27T16:45:00", "Hot cocoa while it snows outside",            "Heiße Schokolade am verschneiten Fenster"),
    ("xmas_08_winter_robin",    "2025_Christmas",    "IMG_3908.jpg", 1200, 1600, "2025-12-28T09:12:44", "Winter robin perched among holly berries",    "Rotkehlchen im Winterschnee"),

    # Folder: 2025_Autumn_Valley (9 autumn valley & vineyard photos)
    ("autumn_01_vineyards_river","2025_Autumn_Valley","IMG_3401.jpg",1600, 1200, "2025-10-11T10:15:00", "Golden vineyards overlooking the river",      "Goldene Weinberge über der Donau"),
    ("autumn_02_grape_baskets", "2025_Autumn_Valley","IMG_3402.jpg", 1600, 1200, "2025-10-11T11:42:30", "Grape harvest baskets in the sun",            "Weinlese im goldenen Oktober"),
    ("autumn_03_wine_lane",     "2025_Autumn_Valley","IMG_3403.jpg", 1200, 1600, "2025-10-11T13:20:15", "Cozy wine tavern alley in the old town",      "Gemütliche Kellergasse beim Heurigen"),
    ("autumn_04_misty_river",   "2025_Autumn_Valley","IMG_3404.jpg", 1600, 1200, "2025-10-12T07:38:10", "Morning mist drifting above the water",       "Morgennebel über dem Fluss"),
    ("autumn_05_pumpkin_market","2025_Autumn_Valley","IMG_3405.jpg", 1600, 1200, "2025-10-12T10:25:40", "Pumpkins and cider at the autumn market",     "Kürbisse am Bauernmarkt"),
    ("autumn_06_forest_leaves", "2025_Autumn_Valley","IMG_3406.jpg", 1600, 1200, "2025-10-12T14:18:05", "Walk through golden autumn leaves",           "Spaziergang durch goldenes Herbstlaub"),
    ("autumn_07_castle_ruin",   "2025_Autumn_Valley","IMG_3407.jpg", 1600, 1200, "2025-10-12T15:55:22", "Old castle ruin above the valley",            "Alte Burgruine hoch über dem Tal"),
    ("autumn_08_river_ferry",   "2025_Autumn_Valley","IMG_3408.jpg", 1600, 1200, "2025-10-12T16:40:00", "Crossing the river on the wooden ferry",      "Überfahrt mit der Rollfähre"),
    ("autumn_09_abbey_sunset",  "2025_Autumn_Valley","IMG_3409.jpg", 1600, 1200, "2025-10-12T18:12:50", "Sunset behind the hilltop abbey",             "Sonnenuntergang hinter dem Stift"),

    # Folder: 2024_Vienna_Trip (6 city scenes)
    ("vienna_01_red_tram",      "2024_Vienna_Trip",  "IMG_2201.jpg", 1600, 1200, "2024-06-14T10:08:12", "Vintage red tram on the Ringstrasse",         "Rote Straßenbahn am Ring"),
    ("vienna_02_cafe_terrace",  "2024_Vienna_Trip",  "IMG_2202.jpg", 1600, 1200, "2024-06-14T12:35:00", "Afternoon break at a classic coffeehouse",    "Pause im Wiener Kaffeehaus"),
    ("vienna_03_opera_dusk",    "2024_Vienna_Trip",  "IMG_2203.jpg", 1600, 1200, "2024-06-14T20:45:30", "Opera house glowing at twilight",             "Staatsoper in der Abenddämmerung"),
    ("vienna_04_sachertorte",   "2024_Vienna_Trip",  "IMG_2204.jpg", 1600, 1200, "2024-06-15T15:10:25", "Melange and a slice of chocolate cake",       "Melange und ein Stück Sachertorte"),
    ("vienna_05_ferris_wheel",  "2024_Vienna_Trip",  "IMG_2205.jpg", 1200, 1600, "2024-06-15T19:52:14", "Giant Ferris wheel at golden sunset",         "Riesenrad bei Sonnenuntergang"),
    ("vienna_06_park_fountain", "2024_Vienna_Trip",  "IMG_2206.jpg", 1600, 1200, "2024-06-16T11:20:00", "Quiet morning in the city park",              "Ruhiger Vormittag im Stadtpark"),

    # Folder: 2023_Summer_Lake (5 lakeside scenes)
    ("lake_01_pier_turquoise",  "2023_Summer_Lake",  "IMG_1101.jpg", 1600, 1200, "2023-08-05T10:30:00", "Wooden pier on the turquoise lake",           "Holzsteg am türkisblauen See"),
    ("lake_02_sailboats",       "2023_Summer_Lake",  "IMG_1102.jpg", 1600, 1200, "2023-08-05T14:15:40", "Colorful sailboats catching the breeze",      "Bunte Segelboote im Sommerwind"),
    ("lake_03_rowboat_reeds",   "2023_Summer_Lake",  "IMG_1103.jpg", 1600, 1200, "2023-08-06T09:05:18", "Quiet rowboat moored by the reeds",           "Ruderboot im Schilf"),
    ("lake_04_ice_cream",       "2023_Summer_Lake",  "IMG_1104.jpg", 1200, 1600, "2023-08-06T15:42:00", "Summer ice cream by the boardwalk",           "Sommer-Eis an der Seepromenade"),
    ("lake_05_campfire_twilight","2023_Summer_Lake", "IMG_1105.jpg", 1600, 1200, "2023-08-06T21:18:33", "Warm campfire under the stars",               "Lagerfeuer unter dem Sternenhimmel"),
]

COLLAGES = [
    (
        "Collages",
        "Alpine_Hike_Collage.jpg",
        "2026_Alpine_Hike/IMG_5101.jpg",
        "2026_Alpine_Hike/IMG_5102.jpg",
        "top_right_text",
        "2026-07-19T10:00:00",
        "Alpine Hike 2026 — Best Moments",
        "Alpenwanderung 2026 — Schönste Momente",
        # Picasa-style non-destructive text overlay (EN / DE)
        {
            "text": "Alpine Hike\nJuly 2026",
            "fontFamily": "Georgia",
            "x": 0.74,
            "y": 0.20,
            "size": 0.055,
            "angleRad": 0.0,
            "fillColor": "rgba(30, 58, 138, 1.000)",
            "outlineColor": None,
            "bold": True,
            "italic": False,
        },
        {
            "text": "Alpenwanderung\nJuli 2026",
            "fontFamily": "Georgia",
            "x": 0.74,
            "y": 0.20,
            "size": 0.055,
            "angleRad": 0.0,
            "fillColor": "rgba(30, 58, 138, 1.000)",
            "outlineColor": None,
            "bold": True,
            "italic": False,
        },
    ),
    (
        "Collages",
        "Autumn_Valley_Collage.jpg",
        "2025_Autumn_Valley/IMG_3401.jpg",
        "2025_Autumn_Valley/IMG_3402.jpg",
        "bottom_text",
        "2025-10-12T19:00:00",
        "Autumn in the Valley — Collage",
        "Herbst in der Wachau — Collage",
        {
            "text": "Golden Autumn in the Valley • October 2025",
            "fontFamily": "Georgia",
            "x": 0.50,
            "y": 0.87,
            "size": 0.044,
            "angleRad": 0.0,
            "fillColor": "rgba(154, 52, 18, 1.000)",
            "outlineColor": None,
            "bold": True,
            "italic": False,
        },
        {
            "text": "Goldener Herbst in der Wachau • Oktober 2025",
            "fontFamily": "Georgia",
            "x": 0.50,
            "y": 0.87,
            "size": 0.044,
            "angleRad": 0.0,
            "fillColor": "rgba(154, 52, 18, 1.000)",
            "outlineColor": None,
            "bold": True,
            "italic": False,
        },
    ),
]


SCHEMA_SQL = """
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS library_roots (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    last_scan_at TEXT
);

CREATE TABLE IF NOT EXISTS folders (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES library_roots(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    parent_id INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    dir_mtime INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    UNIQUE(root_id, rel_path)
);

CREATE TABLE IF NOT EXISTS media_items (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES library_roots(id) ON DELETE CASCADE,
    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    filename TEXT NOT NULL,
    media_type TEXT NOT NULL CHECK(media_type IN ('photo', 'video', 'collage')),
    file_size INTEGER NOT NULL,
    file_mtime INTEGER NOT NULL,
    width INTEGER,
    height INTEGER,
    duration_ms INTEGER,
    taken_at TEXT,
    user_taken_at TEXT,
    date_source TEXT NOT NULL DEFAULT 'mtime',
    exif_orientation INTEGER NOT NULL DEFAULT 1,
    user_rotation INTEGER NOT NULL DEFAULT 0 CHECK(user_rotation IN (0, 90, 180, 270)),
    caption TEXT NOT NULL DEFAULT '',
    picasa_uid TEXT,
    collage_source_json TEXT,
    picasa_text_json TEXT,
    thumb_status TEXT NOT NULL DEFAULT 'pending' CHECK(thumb_status IN ('pending', 'ready', 'failed')),
    missing_on_disk INTEGER NOT NULL DEFAULT 0,
    UNIQUE(root_id, rel_path)
);

CREATE TABLE IF NOT EXISTS albums (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    album_date TEXT,
    album_date_display TEXT,
    cover_media_id INTEGER REFERENCES media_items(id) ON DELETE SET NULL,
    picasa_uid TEXT UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_used_at TEXT
);

CREATE TABLE IF NOT EXISTS album_items (
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    media_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at TEXT NOT NULL,
    PRIMARY KEY (album_id, media_id)
);

CREATE INDEX IF NOT EXISTS idx_album_items_order ON album_items(album_id, position);
CREATE INDEX IF NOT EXISTS idx_media_folder ON media_items(folder_id);
CREATE INDEX IF NOT EXISTS idx_media_folder_taken ON media_items(folder_id, taken_at DESC);
CREATE INDEX IF NOT EXISTS idx_media_type ON media_items(media_type);
CREATE INDEX IF NOT EXISTS idx_media_taken ON media_items(taken_at);
CREATE INDEX IF NOT EXISTS idx_media_picasa_uid ON media_items(picasa_uid);

CREATE TABLE IF NOT EXISTS undo_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action_type TEXT NOT NULL,
    label_de TEXT NOT NULL,
    label_en TEXT NOT NULL,
    before_json TEXT NOT NULL,
    after_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"""


def build_backup_db(lang: str, out_dir: Path) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    db_path = out_dir / f"photohaus-backup-showcase-{lang}.db"
    if db_path.exists():
        db_path.unlink()
    for suf in ("-wal", "-shm"):
        p = Path(f"{db_path}{suf}")
        if p.exists():
            p.unlink()

    conn = sqlite3.connect(str(db_path))
    conn.executescript(SCHEMA_SQL)
    now_iso = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    # 1. Insert root pointing to showcase-library/photos
    root_name = "Showcase Photos" if lang == "en" else "Demo-Fotos"
    cur = conn.execute(
        "INSERT INTO library_roots (name, path, last_scan_at) VALUES (?, ?, ?)",
        (root_name, str(PHOTOS_DIR.resolve()), now_iso),
    )
    root_id = cur.lastrowid

    # 2. Insert folders (root + 7 subfolders; 2026_iPhone pinned to top!)
    root_mtime = int(PHOTOS_DIR.stat().st_mtime)
    cur = conn.execute(
        "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime, pinned) VALUES (?, '', NULL, ?, ?, 0)",
        (root_id, root_name, root_mtime),
    )
    root_folder_id = cur.lastrowid

    folder_names = [
        ("2026_iPhone", 1),
        ("2026_Alpine_Hike", 0),
        ("2025_Christmas", 0),
        ("2025_Autumn_Valley", 0),
        ("2024_Vienna_Trip", 0),
        ("2023_Summer_Lake", 0),
        ("Collages", 0),
    ]
    folder_ids: dict[str, int] = {}
    for rel, pinned in folder_names:
        fdir = PHOTOS_DIR / rel
        dm = int(fdir.stat().st_mtime) if fdir.exists() else root_mtime
        cur = conn.execute(
            "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime, pinned) VALUES (?, ?, ?, ?, ?, ?)",
            (root_id, rel, root_folder_id, rel, dm, pinned),
        )
        folder_ids[rel] = cur.lastrowid

    # 3. Insert 48 photos + 2 collages = 50 media items
    media_id_by_rel: dict[str, int] = {}
    for _, folder, fname, w, h, dt_iso, cap_en, cap_de in CATALOG:
        rel = f"{folder}/{fname}"
        fpath = PHOTOS_DIR / rel
        st = fpath.stat()
        cap = cap_en if lang == "en" else cap_de
        cur = conn.execute(
            """INSERT INTO media_items (
                root_id, folder_id, rel_path, filename, media_type,
                file_size, file_mtime, width, height, taken_at,
                date_source, exif_orientation, user_rotation, caption,
                thumb_status, missing_on_disk
            ) VALUES (?, ?, ?, ?, 'photo', ?, ?, ?, ?, ?, 'exif', 1, 0, ?, 'pending', 0)""",
            (root_id, folder_ids[folder], rel, fname, st.st_size, int(st.st_mtime), w, h, dt_iso, cap),
        )
        media_id_by_rel[rel] = cur.lastrowid

    for folder, fname, _, _, _, dt_iso, cap_en, cap_de, ov_en, ov_de in COLLAGES:
        rel = f"{folder}/{fname}"
        fpath = PHOTOS_DIR / rel
        st = fpath.stat()
        cap = cap_en if lang == "en" else cap_de
        ov_json = json.dumps([ov_en if lang == "en" else ov_de], ensure_ascii=False)
        # Demonstrate a non-destructive DB date override on the Autumn collage
        user_dt = "2025-10-12T19:30:00" if fname == "Autumn_Valley_Collage.jpg" else None
        cur = conn.execute(
            """INSERT INTO media_items (
                root_id, folder_id, rel_path, filename, media_type,
                file_size, file_mtime, width, height, taken_at, user_taken_at,
                date_source, exif_orientation, user_rotation, caption, picasa_text_json,
                thumb_status, missing_on_disk
            ) VALUES (?, ?, ?, ?, 'collage', ?, ?, 1600, 1200, ?, ?, 'exif', 1, 0, ?, ?, 'pending', 0)""",
            (root_id, folder_ids[folder], rel, fname, st.st_size, int(st.st_mtime), dt_iso, user_dt, cap, ov_json),
        )
        media_id_by_rel[rel] = cur.lastrowid

    # 4. Create 6 rich, curated albums with custom ordering & cover photos
    albums_spec = [
        (
            "Alpine Hike 2026" if lang == "en" else "Alpenwanderung 2026",
            "Two sunny days hiking across green meadows, huts, and high peaks."
            if lang == "en"
            else "Zwei sonnige Wandertage über grüne Almen, Hütten und hohe Gipfel.",
            "2026-07-18",
            "July 2026" if lang == "en" else "Juli 2026",
            "2026-07-20T18:00:00Z",
            ["Collages/Alpine_Hike_Collage.jpg"] + [f"2026_Alpine_Hike/IMG_51{i:02d}.jpg" for i in range(1, 11)],
            "2026_Alpine_Hike/IMG_5101.jpg",
        ),
        (
            "Spring in the Garden" if lang == "en" else "Frühling im Garten",
            "Tulips, cherry blossoms, coffee on the patio, and Leo the cat."
            if lang == "en"
            else "Tulpen, Kirschblüte, Kaffee auf der Terrasse und Kater Leo.",
            "2026-05-10",
            "May 2026" if lang == "en" else "Mai 2026",
            "2026-06-02T14:00:00Z",
            [f"2026_iPhone/IMG_48{i:02d}.jpg" for i in range(1, 11)],
            "2026_iPhone/IMG_4801.jpg",
        ),
        (
            "Christmas at Home" if lang == "en" else "Weihnachten daheim",
            "Warm lights, freshly baked cookies, and a snowy holiday week."
            if lang == "en"
            else "Warme Lichter, frische Kekse und eine verschneite Weihnachtswoche.",
            "2025-12-24",
            "December 2025" if lang == "en" else "Dezember 2025",
            "2025-12-29T19:30:00Z",
            [f"2025_Christmas/IMG_39{i:02d}.jpg" for i in range(1, 9)],
            "2025_Christmas/IMG_3901.jpg",
        ),
        (
            "Autumn in the Valley" if lang == "en" else "Herbst in der Wachau",
            "Golden vineyards, river mist, old castles, and grape harvest."
            if lang == "en"
            else "Goldene Weinberge, Morgennebel über der Donau und Weinlese.",
            "2025-10-11",
            "October 2025" if lang == "en" else "Oktober 2025",
            "2025-10-14T11:00:00Z",
            ["Collages/Autumn_Valley_Collage.jpg"] + [f"2025_Autumn_Valley/IMG_34{i:02d}.jpg" for i in range(1, 10)],
            "2025_Autumn_Valley/IMG_3401.jpg",
        ),
        (
            "Vienna City Trip" if lang == "en" else "Städtetrip nach Wien",
            "Red trams, classic coffeehouses, cake, and sunset at the Ferris wheel."
            if lang == "en"
            else "Rote Straßenbahnen, Kaffeehäuser, Sachertorte und das Riesenrad.",
            "2024-06-14",
            "June 2024" if lang == "en" else "Juni 2024",
            "2024-06-18T09:00:00Z",
            [f"2024_Vienna_Trip/IMG_22{i:02d}.jpg" for i in range(1, 7)],
            "2024_Vienna_Trip/IMG_2201.jpg",
        ),
        (
            "Summer by the Lake" if lang == "en" else "Sommer am See",
            "Turquoise water, sailboats, ice cream, and evenings by the campfire."
            if lang == "en"
            else "Türkises Wasser, Segelboote, Eis und Abende am Lagerfeuer.",
            "2023-08-05",
            "August 2023",
            "2023-08-10T16:00:00Z",
            [f"2023_Summer_Lake/IMG_11{i:02d}.jpg" for i in range(1, 6)],
            "2023_Summer_Lake/IMG_1101.jpg",
        ),
    ]

    portable_albums = []
    first_album_id = None
    for name, desc, adate, adisp, last_used, rel_list, cover_rel in albums_spec:
        cur = conn.execute(
            """INSERT INTO albums (name, description, album_date, album_date_display, cover_media_id, created_at, updated_at, last_used_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)""",
            (name, desc, adate, adisp, media_id_by_rel[cover_rel], now_iso, now_iso, last_used),
        )
        aid = cur.lastrowid
        if first_album_id is None:
            first_album_id = aid
        ordered_items = []
        for pos, rel in enumerate(rel_list):
            conn.execute(
                "INSERT INTO album_items (album_id, media_id, position, added_at) VALUES (?, ?, ?, ?)",
                (aid, media_id_by_rel[rel], pos, now_iso),
            )
            ordered_items.append({"position": pos, "root_name": root_name, "rel_path": rel})
        portable_albums.append({
            "name": name,
            "description": desc,
            "album_date": adate,
            "album_date_display": adisp,
            "picasa_uid": None,
            "ordered_items": ordered_items,
        })

    # 5. Populate AppSettings & migration flags so PhotoHaus opens straight into Album #1 cleanly
    settings_rows = [
        ("language", lang),
        ("theme", "light"),
        ("thumb_size", "200"),
        ("album_sort", "date_desc"),
        ("sidebar_tab", "albums"),
        ("folder_view_mode", "flat_date"),
        ("folder_photo_sort", "newest"),
        ("last_view", f"album:{first_album_id}"),
        ("backup_enabled", "true"),
        ("backup_dir", str(out_dir.resolve())),
        ("slideshow_interval_sec", "4"),
        ("migration_clean_ghost_picasa_albums_v1", "1"),
        ("migration_rebuild_heic_thumbs_v1", "1"),
        ("migration_backfill_picasa_text_v1", "1"),
    ]
    conn.executemany("INSERT INTO app_settings (key, value) VALUES (?, ?)", settings_rows)
    conn.commit()
    # Fold WAL cleanly into single standalone .db file (matching VACUUM INTO backup format!)
    conn.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    conn.execute("PRAGMA journal_mode = DELETE")
    conn.close()

    # Write matching portable JSON snapshot
    snapshot = {
        "exported_at": now_iso,
        "app_version": "0.5.0",
        "roots": [{"name": root_name, "path": str(PHOTOS_DIR.resolve())}],
        "albums": portable_albums,
        "media_annotations": [],
    }
    (out_dir / "photohaus-albums-latest.json").write_text(
        json.dumps(snapshot, indent=2, ensure_ascii=False), encoding="utf-8"
    )
    return db_path


def main() -> None:
    if not RSVG_CONVERT or not SIPS:
        sys.exit("Error: requires rsvg-convert and macOS sips.")

    if PHOTOS_DIR.exists():
        shutil.rmtree(PHOTOS_DIR)
    PHOTOS_DIR.mkdir(parents=True, exist_ok=True)

    print(f"Rendering {len(CATALOG)} ligne-claire comic illustrations...")

    def _job(entry):
        scene_id, folder, fname, w, h, dt_iso, _, _ = entry
        svg_text = render_scene(scene_id, w, h)
        render_svg_to_jpeg(svg_text, PHOTOS_DIR / folder / fname, w, h, dt_iso)

    with ThreadPoolExecutor(max_workers=6) as pool:
        list(pool.map(_job, CATALOG))

    print(f"Rendering {len(COLLAGES)} multi-photo comic collages...")
    for folder, fname, rel_a, rel_b, layout, dt_iso, *_ in COLLAGES:
        svg_text = render_collage_svg(PHOTOS_DIR / rel_a, PHOTOS_DIR / rel_b, layout)
        render_svg_to_jpeg(svg_text, PHOTOS_DIR / folder / fname, 1600, 1200, dt_iso)

    en_db = build_backup_db("en", BACKUP_EN_DIR)
    de_db = build_backup_db("de", BACKUP_DE_DIR)
    print(f"Done! Created 50 comic JPEGs in {PHOTOS_DIR}")
    print(f"  English backup: {en_db}")
    print(f"  German  backup: {de_db}")


if __name__ == "__main__":
    main()
