#!/usr/bin/env python3
"""
Generates a self-contained local dev photo library inside ./dev-library/ (gitignored)
for offline development and manual testing without NAS access.

Includes:
- Copies of all real Picasa collages (.cxf + .jpg) from ./testdata/
- 20 synthetic photos across multiple folders with varied aspect ratios
- 2 short test videos (.mp4 + legacy .avi) generated via ffmpeg if installed
- Realistic .picasa.ini (German captions with Umlauts, rotate(1..3), [.album:...])
- Realistic PicasaAppData/Picasa2Albums/*.pal XML files (Windows $My Pictures paths & custom order)
- Realistic PicasaAppData/Picasa2/db3/*.pmp binary tables
"""

import os
import shutil
import struct
import subprocess
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTDATA = ROOT / "testdata"
DEV_LIB = ROOT / "dev-library"
PHOTOS = DEV_LIB / "NAS_Photos"
APPDATA = DEV_LIB / "PicasaAppData"


def write_ppm_and_convert_jpg(dest_jpg: Path, w: int, h: int, color_top, color_bot):
    dest_jpg.parent.mkdir(parents=True, exist_ok=True)
    ppm = dest_jpg.with_suffix(".ppm")
    header = f"P6\n{w} {h}\n255\n".encode("ascii")
    rows = bytearray()
    for y in range(h):
        t = y / max(1, h - 1)
        r = int(color_top[0] * (1 - t) + color_bot[0] * t)
        g = int(color_top[1] * (1 - t) + color_bot[1] * t)
        b = int(color_top[2] * (1 - t) + color_bot[2] * t)
        rows.extend(bytes((r, g, b)) * w)
    ppm.write_bytes(header + rows)
    # Convert PPM -> JPEG cleanly via macOS sips (zero extra Python deps)
    subprocess.run(
        ["sips", "-s", "format", "jpeg", "-s", "formatOptions", "85", str(ppm), "--out", str(dest_jpg)],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    ppm.unlink(missing_ok=True)


def build_pmp_strings(values):
    buf = bytearray()
    buf += struct.pack("<IHHIII", 0x3FCCCCCD, 0, 0, 0x1332, 0, len(values))
    for v in values:
        buf += v.encode("utf-8") + b"\x00"
    return bytes(buf)


def build_pmp_f64s(values):
    buf = bytearray()
    buf += struct.pack("<IHHIII", 0x3FCCCCCD, 2, 0, 0x1332, 0, len(values))
    for v in values:
        buf += struct.pack("<d", v)
    return bytes(buf)


def main():
    if DEV_LIB.exists():
        shutil.rmtree(DEV_LIB)

    # 1. Copy real collages from testdata/ into NAS_Photos/Collages/
    collages_dir = PHOTOS / "Collages"
    collages_dir.mkdir(parents=True, exist_ok=True)
    if TESTDATA.exists():
        for f in sorted(TESTDATA.iterdir()):
            if f.suffix.lower() in {".cxf", ".jpg", ".jpeg"}:
                shutil.copy2(f, collages_dir / f.name)

    # 2. Generate synthetic photos matching some filenames referenced in testdata/.cxf
    palettes = [
        ((59, 130, 246), (254, 240, 138)),
        ((16, 185, 129), (209, 250, 229)),
        ((245, 158, 11), (254, 215, 170)),
        ((99, 102, 241), (224, 231, 255)),
        ((239, 68, 68), (254, 202, 202)),
    ]

    iphone_files = [
        ("IMG_4324.JPG", 800, 600),
        ("IMG_4325.JPG", 800, 600),
        ("IMG_4326.JPG", 600, 800),
        ("IMG_4327.JPG", 800, 600),
        ("IMG_2936.JPG", 800, 600),
        ("IMG_2940.JPG", 600, 800),
        ("IMG_2728.JPG", 800, 600),
        ("IMG_3609.JPG", 800, 600),
    ]
    for idx, (fname, w, h) in enumerate(iphone_files):
        c1, c2 = palettes[idx % len(palettes)]
        write_ppm_and_convert_jpg(PHOTOS / "iPhoneLibrary" / fname, w, h, c1, c2)

    wachau_files = [f"Wachau_{i:02d}.jpg" for i in range(1, 9)]
    for idx, fname in enumerate(wachau_files):
        c1, c2 = palettes[(idx + 2) % len(palettes)]
        write_ppm_and_convert_jpg(PHOTOS / "2023_Wachau" / fname, 900, 600, c1, c2)

    # 3. Generate short test videos (MP4 + legacy AVI) if ffmpeg is available
    if shutil.which("ffmpeg"):
        vid_dir = PHOTOS / "Videos"
        vid_dir.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [
                "ffmpeg", "-y", "-f", "lavfi", "-i", "testsrc=duration=3:size=640x360:rate=24",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=3",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
                str(vid_dir / "Bergbahn_Lech.mp4"),
            ],
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            [
                "ffmpeg", "-y", "-f", "lavfi", "-i", "smptebars=duration=2:size=640x480:rate=24",
                "-c:v", "mpeg4", "-q:v", "5",
                str(vid_dir / "Alte_Kamera_2009.avi"),
            ],
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    # 4. Write realistic .picasa.ini files (non-destructive rotations + German captions)
    (PHOTOS / "iPhoneLibrary" / ".picasa.ini").write_text(
        """[.album:dadf9ff21df89101969779dfaa0933dc]
name=Lech 2020
description=Wanderwoche in Lech am Arlberg
date=44075.0

[IMG_4324.JPG]
albums=dadf9ff21df89101969779dfaa0933dc
caption=Ankunft in Lech — traumhafter Sonnenschein!

[IMG_4326.JPG]
albums=dadf9ff21df89101969779dfaa0933dc
rotate=rotate(1)
caption=Blick ins Tal (in Picasa um 90° gedreht)
""",
        encoding="utf-8",
    )

    (PHOTOS / "2023_Wachau" / ".picasa.ini").write_text(
        """[.album:wachau2023uid]
name=Wachau Ausflug 2023
description=Marillenblüte und Donauschifffahrt
date=45030.0

[Wachau_01.jpg]
albums=wachau2023uid
caption=Dürnstein am Morgen

[Wachau_03.jpg]
albums=wachau2023uid
rotate=rotate(3)
caption=Weinberge bei Weißenkirchen
""",
        encoding="utf-8",
    )

    # 5. Write realistic .pal XML album files with Windows paths & custom photo order
    pal_dir = APPDATA / "Picasa2Albums" / "samplehash"
    pal_dir.mkdir(parents=True, exist_ok=True)
    (pal_dir / "dadf9ff21df89101969779dfaa0933dc.pal").write_text(
        """<?xml version="1.0" encoding="utf-8"?>
<picasa2album>
  <property name="uid" type="string" value="dadf9ff21df89101969779dfaa0933dc"/>
  <property name="name" type="string" value="Lech 2020"/>
  <property name="description" type="string" value="Wanderwoche in Lech am Arlberg"/>
  <property name="date" type="real64" value="44075.0"/>
  <files>
    <filename>$My Pictures\\iPhoneLibrary\\IMG_4327.JPG</filename>
    <filename>$My Pictures\\iPhoneLibrary\\IMG_4324.JPG</filename>
    <filename>$My Pictures\\iPhoneLibrary\\IMG_4325.JPG</filename>
    <filename>$My Pictures\\iPhoneLibrary\\IMG_4326.JPG</filename>
    <filename>$My Pictures\\Videos\\Bergbahn_Lech.mp4</filename>
  </files>
</picasa2album>
""",
        encoding="utf-8",
    )

    (pal_dir / "wachau2023uid.pal").write_text(
        """<?xml version="1.0" encoding="utf-8"?>
<picasa2album>
  <property name="uid" type="string" value="wachau2023uid"/>
  <property name="name" type="string" value="Wachau Ausflug 2023"/>
  <property name="description" type="string" value="Marillenblüte und Donauschifffahrt"/>
  <property name="date" type="real64" value="45030.0"/>
  <files>
    <filename>C:\\Users\\Oma\\Pictures\\2023_Wachau\\Wachau_05.jpg</filename>
    <filename>C:\\Users\\Oma\\Pictures\\2023_Wachau\\Wachau_01.jpg</filename>
    <filename>C:\\Users\\Oma\\Pictures\\2023_Wachau\\Wachau_03.jpg</filename>
    <filename>C:\\Users\\Oma\\Pictures\\2023_Wachau\\Wachau_02.jpg</filename>
  </files>
</picasa2album>
""",
        encoding="utf-8",
    )

    # 6. Write realistic db3 .pmp tables
    db3_dir = APPDATA / "Picasa2" / "db3"
    db3_dir.mkdir(parents=True, exist_ok=True)
    (db3_dir / "imagedata_filename.pmp").write_bytes(
        build_pmp_strings(["IMG_4325.JPG", "Wachau_05.jpg"])
    )
    (db3_dir / "imagedata_caption.pmp").write_bytes(
        build_pmp_strings(["Gipfelkreuz am Rüfikopf", "Erster Halt in Spitz an der Donau"])
    )
    (db3_dir / "albumdata_uid.pmp").write_bytes(
        build_pmp_strings(["dadf9ff21df89101969779dfaa0933dc", "wachau2023uid"])
    )
    (db3_dir / "albumdata_name.pmp").write_bytes(
        build_pmp_strings(["Lech 2020", "Wachau Ausflug 2023"])
    )
    (db3_dir / "albumdata_date.pmp").write_bytes(build_pmp_f64s([44075.0, 45030.0]))

    print(f"Created local dev library at: {DEV_LIB}")
    print(f"  Photo root:    {PHOTOS}")
    print(f"  Picasa AppData:{APPDATA}")


if __name__ == "__main__":
    main()
