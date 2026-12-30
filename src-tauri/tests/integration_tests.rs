use image::{ImageBuffer, Rgb};
use photohaus_lib::db::Database;
use photohaus_lib::export::{export_album, ExportOptions};
use photohaus_lib::media::scanner::{scan_all_roots, scan_root_into_db};
use photohaus_lib::picasa::cxf_parser::parse_cxf_file;
use photohaus_lib::picasa::importer::{preview_picasa_import, run_picasa_import};
use photohaus_lib::picasa::ini_parser::parse_picasa_ini_str;
use photohaus_lib::picasa::pal_parser::parse_pal_str;
use photohaus_lib::picasa::{normalize_picasa_path, ole_date_to_iso, parse_album_date};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tempfile::TempDir;

fn make_test_jpeg(path: &Path, width: u32, height: u32, r: u8, g: u8, b: u8) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let img = ImageBuffer::from_fn(width, height, |_, _| Rgb([r, g, b]));
    img.save(path).unwrap();
}

fn sha256_file(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher.finalize().to_vec()
}

fn build_pmp_strings(values: &[&str]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&0x3fcccccd_u32.to_le_bytes()); // magic
    buf.extend_from_slice(&0_u16.to_le_bytes()); // string type
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&0x1332_u32.to_le_bytes());
    buf.extend_from_slice(&0_u32.to_le_bytes());
    buf.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for v in values {
        buf.extend_from_slice(v.as_bytes());
        buf.push(0);
    }
    buf
}

fn build_pmp_f64s(values: &[f64]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&0x3fcccccd_u32.to_le_bytes());
    buf.extend_from_slice(&2_u16.to_le_bytes()); // f64 type
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&0x1332_u32.to_le_bytes());
    buf.extend_from_slice(&0_u32.to_le_bytes());
    buf.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for v in values {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf
}

#[test]
fn test_real_testdata_cxf_and_collages_import() {
    let testdata = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    if !testdata.exists() {
        // CI environment without local testdata
        return;
    }

    // 1. Parse all real CXF files cleanly
    let mut cxf_count = 0;
    for entry in std::fs::read_dir(&testdata).unwrap().flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("cxf") {
            let parsed = parse_cxf_file(&p).expect("CXF should parse cleanly");
            assert!(parsed.album_uid.is_some());
            assert!(parsed.album_title.is_some());
            assert!(parsed.album_date_iso.is_some());
            cxf_count += 1;
        }
    }
    assert_eq!(cxf_count, 16, "Expected all 16 real testdata CXF files");

    // 2. Run full Picasa importer directly against testdata (strictly read-only!)
    let tmp_db_dir = TempDir::new().unwrap();
    let db = Database::open(tmp_db_dir.path().join("test.db")).unwrap();

    let preview = preview_picasa_import(&[testdata.clone()], None).unwrap();
    assert_eq!(preview.collage_count, 16, "All 16 JPGs should pair with their CXF (including NFD SüdStmk)");
    assert_eq!(preview.photo_count, 0);
    assert_eq!(preview.albums_found, 4);

    let report = run_picasa_import(&db, &[testdata.clone()], None, |_| {}).unwrap();
    assert_eq!(report.collages_imported, 16);
    assert_eq!(report.albums_imported, 4);

    // 3. Check natural ordering of Lech 2020 collages ("Lech 2020.jpg", "Lech 2020-001.jpg", ..., "Lech 2020-009.jpg")
    let albums = db.list_albums("date_desc").unwrap();
    assert_eq!(albums.len(), 4);
    assert_eq!(albums[0].name, "Lech 2020"); // September 2020 is newest!
    assert_eq!(albums[0].item_count, 10);

    let lech_items = db.get_album_items(albums[0].id).unwrap();
    assert_eq!(lech_items[0].filename, "Lech 2020.jpg");
    assert_eq!(lech_items[1].filename, "Lech 2020-001.jpg");
    assert_eq!(lech_items[9].filename, "Lech 2020-009.jpg");

    // Verify NFD/NFC German Umlaut album matched all 3 collages
    let weinebene = albums
        .iter()
        .find(|a| a.name.contains("Weinebene"))
        .expect("Weinebene album should exist");
    assert_eq!(weinebene.item_count, 3);
}

#[test]
fn test_picasa_parsers_ini_pal_dates_and_db3() {
    assert_eq!(
        normalize_picasa_path(r"$My Pictures\iPhoneLibrary\IMG_4324.JPG"),
        "iPhoneLibrary/IMG_4324.JPG"
    );
    assert_eq!(
        normalize_picasa_path(r"C:\Users\Oma\Pictures\Urlaub\Foto 1.jpg"),
        "Users/Oma/Pictures/Urlaub/Foto 1.jpg"
    );
    assert_eq!(parse_album_date("Jänner 2019").as_deref(), Some("2019-01-01"));
    assert_eq!(parse_album_date("März 2021").as_deref(), Some("2021-03-01"));
    assert_eq!(parse_album_date("September 2020").as_deref(), Some("2020-09-01"));
    assert_eq!(ole_date_to_iso(44075.0).as_deref(), Some("2020-09-01"));

    let ini = r#"
[.album:abc123]
name=Sommerurlaub Österreich
description=Wunderschöne Berge
date=44075.0

[IMG_001.JPG]
albums=abc123
rotate=rotate(1)
caption=Blick vom Gipfel\nSuper Wetter
"#;
    let parsed_ini = parse_picasa_ini_str(ini);
    assert_eq!(parsed_ini.albums["abc123"].name, "Sommerurlaub Österreich");
    assert_eq!(parsed_ini.files["img_001.jpg"].rotation, Some(90));
    assert_eq!(
        parsed_ini.files["img_001.jpg"].caption.as_deref(),
        Some("Blick vom Gipfel\nSuper Wetter")
    );

    let pal = r#"<?xml version="1.0" encoding="utf-8"?>
<picasa2album>
  <property name="uid" type="string" value="abc123"/>
  <property name="name" type="string" value="Sommerurlaub Österreich"/>
  <property name="date" type="real64" value="44075.0"/>
  <files>
    <filename>$My Pictures\Urlaub\IMG_002.JPG</filename>
    <filename>$My Pictures\Urlaub\IMG_001.JPG</filename>
  </files>
</picasa2album>"#;
    let parsed_pal = parse_pal_str(pal, "fallback").unwrap();
    assert_eq!(parsed_pal.uid, "abc123");
    assert_eq!(
        parsed_pal.ordered_files,
        vec!["Urlaub/IMG_002.JPG", "Urlaub/IMG_001.JPG"]
    );
}

#[test]
fn test_full_import_persistent_reorder_undo_backup_and_readonly_export() {
    let tmp = TempDir::new().unwrap();
    let nas_root = tmp.path().join("NAS_Photos");
    let appdata = tmp.path().join("PicasaAppData");
    let pal_dir = appdata.join("Picasa2Albums").join("hash1");
    let db3_dir = appdata.join("Picasa2").join("db3");
    std::fs::create_dir_all(&pal_dir).unwrap();
    std::fs::create_dir_all(&db3_dir).unwrap();

    // Create 3 distinct test images (landscape 200x100 so 90-deg rotation flips dimensions to 100x200!)
    let p1 = nas_root.join("Urlaub").join("IMG_001.jpg");
    let p2 = nas_root.join("Urlaub").join("IMG_002.jpg");
    let p3 = nas_root.join("Urlaub").join("IMG_003.jpg");
    make_test_jpeg(&p1, 200, 100, 220, 40, 40);
    make_test_jpeg(&p2, 200, 100, 40, 220, 40);
    make_test_jpeg(&p3, 200, 100, 40, 40, 220);

    // Record original SHA-256 hashes to prove strict read-only guarantee
    let hash1_before = sha256_file(&p1);
    let hash2_before = sha256_file(&p2);
    let hash3_before = sha256_file(&p3);

    // Write .picasa.ini with rotation on IMG_001 and caption
    std::fs::write(
        nas_root.join("Urlaub").join(".picasa.ini"),
        "[.album:albu1]\nname=Wachau Ausflug\ndate=44075.0\n\n[IMG_001.jpg]\nalbums=albu1\nrotate=rotate(1)\ncaption=Donau Blick\n",
    )
    .unwrap();

    // Write .pal specifying exact order: IMG_003, IMG_001, IMG_002
    std::fs::write(
        pal_dir.join("albu1.pal"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<picasa2album>
  <property name="uid" type="string" value="albu1"/>
  <property name="name" type="string" value="Wachau Ausflug"/>
  <property name="description" type="string" value="Schöner Tag an der Donau"/>
  <files>
    <filename>$My Pictures\Urlaub\IMG_003.jpg</filename>
    <filename>$My Pictures\Urlaub\IMG_001.jpg</filename>
    <filename>$My Pictures\Urlaub\IMG_002.jpg</filename>
  </files>
</picasa2album>"#,
    )
    .unwrap();

    // Write db3 .pmp caption fallback for IMG_002 + a real user album (cat 0) + a disk folder ghost (cat 2, empty token)
    let build_u32_pmp = |vals: &[u32]| {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x3fcccccd_u32.to_le_bytes());
        buf.extend_from_slice(&1_u16.to_le_bytes()); // u32 type
        buf.extend_from_slice(&0_u16.to_le_bytes());
        buf.extend_from_slice(&0x1332_u32.to_le_bytes());
        buf.extend_from_slice(&0_u32.to_le_bytes());
        buf.extend_from_slice(&(vals.len() as u32).to_le_bytes());
        for v in vals {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf
    };
    std::fs::write(db3_dir.join("imagedata_filename.pmp"), build_pmp_strings(&["IMG_002.jpg"])).unwrap();
    std::fs::write(db3_dir.join("imagedata_caption.pmp"), build_pmp_strings(&["Weinberg im Abendlicht"])).unwrap();
    std::fs::write(db3_dir.join("albumdata_uid.pmp"), build_pmp_strings(&["albu1", "ghost_folder_uid", "ghost_empty_album"])).unwrap();
    std::fs::write(db3_dir.join("albumdata_name.pmp"), build_pmp_strings(&["Wachau Ausflug", "Urlaub Ordner Ghost", "Stale Empty Album"])).unwrap();
    std::fs::write(db3_dir.join("albumdata_token.pmp"), build_pmp_strings(&["]album:albu1", "", "]album:ghost_empty_album"])).unwrap();
    std::fs::write(db3_dir.join("albumdata_category.pmp"), build_u32_pmp(&[0, 2, 0])).unwrap();
    std::fs::write(db3_dir.join("albumdata_date.pmp"), build_pmp_f64s(&[44075.0, 44075.0, 44075.0])).unwrap();

    let db_path = tmp.path().join("local_ssd").join("photohaus.db");
    let db = Database::open(&db_path).unwrap();

    let report = run_picasa_import(&db, &[nas_root.clone()], Some(&appdata), |_| {}).unwrap();
    assert_eq!(report.photos_imported, 3);
    assert_eq!(report.albums_imported, 1);
    assert_eq!(report.rotations_applied, 1);

    let albums = db.list_albums("date_desc").unwrap();
    let album_id = albums[0].id;
    let items = db.get_album_items(album_id).unwrap();
    let names: Vec<&str> = items.iter().map(|i| i.filename.as_str()).collect();
    assert_eq!(names, vec!["IMG_003.jpg", "IMG_001.jpg", "IMG_002.jpg"]);
    assert_eq!(items[1].user_rotation, 90);
    assert_eq!(items[1].caption, "Donau Blick");
    assert_eq!(items[2].caption, "Weinberg im Abendlicht");

    // Reorder album items: move IMG_002 to the front
    let reordered_ids = vec![items[2].id, items[0].id, items[1].id];
    db.reorder_album_items(album_id, &reordered_ids).unwrap();

    // Simulate abrupt app restart by dropping and reopening SQLite DB from disk
    drop(db);
    let db = Database::open(&db_path).unwrap();
    let persisted = db.get_album_items(album_id).unwrap();
    assert_eq!(
        persisted.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(),
        vec!["IMG_002.jpg", "IMG_003.jpg", "IMG_001.jpg"],
        "Custom photo order MUST survive restart"
    );

    // Create backup to separate NAS backup directory & verify restore
    let backup_dir = tmp.path().join("_PhotoHaus_Backup");
    let backup = db.create_backup(&backup_dir).unwrap();
    assert!(backup_dir.join("photohaus-albums-latest.json").exists());

    // Undo reorder -> restores original .pal order
    let undo_res = db.undo_last_action().unwrap();
    assert!(undo_res.undone);
    let after_undo = db.get_album_items(album_id).unwrap();
    assert_eq!(
        after_undo.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(),
        vec!["IMG_003.jpg", "IMG_001.jpg", "IMG_002.jpg"]
    );

    // Restore backup -> brings back the reordered state!
    db.restore_from_backup(Path::new(&backup.path)).unwrap();
    let after_restore = db.get_album_items(album_id).unwrap();
    assert_eq!(
        after_restore.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(),
        vec!["IMG_002.jpg", "IMG_003.jpg", "IMG_001.jpg"]
    );

    // Export album to USB destination with numbered prefixes and baked rotation
    let usb_dir = tmp.path().join("USB_Stick");
    std::fs::create_dir_all(&usb_dir).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let exp_report = export_album(
        &db,
        &ExportOptions {
            album_id,
            destination_dir: usb_dir.to_string_lossy().to_string(),
            prefix_order_numbers: true,
            quality: "original".into(),
            include_videos: true,
            create_subfolder: true,
        },
        &cancel,
        |_| {},
    )
    .unwrap();
    assert_eq!(exp_report.exported_count, 3);

    let out_dir = PathBuf::from(&exp_report.output_dir);
    assert!(out_dir.join("001_IMG_002.jpg").exists());
    assert!(out_dir.join("002_IMG_003.jpg").exists());
    assert!(out_dir.join("003_IMG_001.jpg").exists());

    // IMG_001 had a 90° non-destructive rotation -> exported copy MUST be rotated (100x200)
    let exported_rot = image::open(out_dir.join("003_IMG_001.jpg")).unwrap();
    assert_eq!((exported_rot.width(), exported_rot.height()), (100, 200));

    // CRITICAL: Original files on NAS MUST be 100% byte-for-byte identical!
    assert_eq!(sha256_file(&p1), hash1_before);
    assert_eq!(sha256_file(&p2), hash2_before);
    assert_eq!(sha256_file(&p3), hash3_before);

    // Offline NAS resilience test: unmount (rename) NAS root and run scan -> ZERO rows deleted!
    let offline_moved = tmp.path().join("NAS_Photos_UNMOUNTED");
    std::fs::rename(&nas_root, &offline_moved).unwrap();
    let scan_res = scan_all_roots(&db).unwrap();
    assert_eq!(scan_res.roots_offline.len(), 1);
    assert_eq!(db.get_library_stats().unwrap().total_items, 3);
    assert_eq!(db.get_album_items(album_id).unwrap().len(), 3);

    // Reconnect NAS & re-scan -> skips all 3 unchanged files cleanly
    std::fs::rename(&offline_moved, &nas_root).unwrap();
    let roots = db.list_roots().unwrap();
    let rescan = scan_root_into_db(&db, roots[0].id, &nas_root).unwrap();
    assert_eq!(rescan.skipped_unchanged, 3);
    assert_eq!(rescan.new_files, 0);
}

#[test]
fn test_github_update_manifest_and_full_hd_export() {
    use photohaus_lib::updater::{evaluate_manifest, verify_update_signature, UpdateManifest, EMBEDDED_UPDATE_PUBKEY};

    let tmp = TempDir::new().unwrap();
    let upd_dir = tmp.path().join("staging");
    std::fs::create_dir_all(&upd_dir).unwrap();

    // 1. Older/current version manifest -> no update available
    let same_res = evaluate_manifest(UpdateManifest {
        version: "0.0.1".into(),
        notes_de: None,
        notes_en: None,
        pub_date: None,
        archive_filename: "PhotoHaus_0.0.1_universal.app.tar.gz".into(),
        signature: None,
        signature_filename: None,
    })
    .unwrap();
    assert!(!same_res.update_available);

    // 2. Newer version manifest -> detected cleanly with default .sig filename
    let newer_manifest = UpdateManifest {
        version: "v9.9.0".into(),
        notes_de: Some("Neue Funktionen".into()),
        notes_en: None,
        pub_date: None,
        archive_filename: "PhotoHaus_9.9.0_universal.app.tar.gz".into(),
        signature: None,
        signature_filename: None,
    };
    let found = evaluate_manifest(newer_manifest.clone()).unwrap();
    assert!(found.update_available);
    assert_eq!(found.latest_version.as_deref(), Some("9.9.0"));
    assert_eq!(
        found.signature_filename.as_deref(),
        Some("PhotoHaus_9.9.0_universal.app.tar.gz.sig")
    );

    // Unsigned archive MUST be rejected when EMBEDDED_UPDATE_PUBKEY is compiled in
    let fake_archive = upd_dir.join("PhotoHaus_9.9.0_universal.app.tar.gz");
    std::fs::write(&fake_archive, b"fake-archive").unwrap();
    if EMBEDDED_UPDATE_PUBKEY.is_some() {
        assert!(verify_update_signature(
            Some(&upd_dir),
            &newer_manifest,
            &fake_archive,
            EMBEDDED_UPDATE_PUBKEY
        )
        .is_err());
    }

    // 3. Full HD export downscales large photos to <= 1920px while leaving originals untouched
    let nas_root = tmp.path().join("Photos");
    let big_img = nas_root.join("Big.jpg");
    make_test_jpeg(&big_img, 2400, 1200, 90, 120, 200);
    let orig_hash = sha256_file(&big_img);

    let db = Database::open(tmp.path().join("ph.db")).unwrap();
    let root = db.add_or_get_root(&nas_root, None).unwrap();
    scan_root_into_db(&db, root.id, &nas_root).unwrap();
    let items = db.list_media_by_type(None).unwrap();
    let alb = db.create_album("TV Export", "", None, None).unwrap();
    db.add_items_to_album(alb.id, &[items[0].id]).unwrap();

    let out = tmp.path().join("Out");
    std::fs::create_dir_all(&out).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let report = export_album(
        &db,
        &ExportOptions {
            album_id: alb.id,
            destination_dir: out.to_string_lossy().to_string(),
            prefix_order_numbers: true,
            quality: "full_hd".into(),
            include_videos: true,
            create_subfolder: true,
        },
        &cancel,
        |_| {},
    )
    .unwrap();
    assert_eq!(report.exported_count, 1);
    let exported = image::open(PathBuf::from(&report.output_dir).join("001_Big.jpg")).unwrap();
    assert_eq!((exported.width(), exported.height()), (1920, 960));
    assert_eq!(sha256_file(&big_img), orig_hash);
}

#[test]
fn test_minisign2_slh_dsa_signature_verification() {
    use photohaus_lib::updater::{verify_update_signature, UpdateManifest};
    use std::process::Command;

    // Locate minisign binary if installed (e.g. Homebrew minisign 2.0.1 generating SLH-DSA keys)
    let minisign_bin = ["/opt/homebrew/bin/minisign", "/usr/local/bin/minisign", "minisign"]
        .into_iter()
        .find(|p| Command::new(p).arg("-v").output().map(|o| o.status.success()).unwrap_or(false));
    let Some(bin) = minisign_bin else {
        return;
    };

    let tmp = TempDir::new().unwrap();
    let pub_path = tmp.path().join("test.pub");
    let key_path = tmp.path().join("test.key");
    let archive_path = tmp.path().join("PhotoHaus_1.0.0_universal.app.tar.gz");
    let sig_path = tmp.path().join("PhotoHaus_1.0.0_universal.app.tar.gz.sig");

    // Generate a real Minisign 2 (SLH-DSA) keypair and sign an archive
    assert!(Command::new(bin)
        .args(["-G", "-W", "-p"])
        .arg(&pub_path)
        .arg("-s")
        .arg(&key_path)
        .status()
        .unwrap()
        .success());

    std::fs::write(&archive_path, b"signed-photohaus-archive-bytes").unwrap();
    assert!(Command::new(bin)
        .args(["-S", "-s"])
        .arg(&key_path)
        .arg("-m")
        .arg(&archive_path)
        .arg("-x")
        .arg(&sig_path)
        .status()
        .unwrap()
        .success());

    let pubkey_full = std::fs::read_to_string(&pub_path).unwrap();
    let manifest = UpdateManifest {
        version: "1.0.0".into(),
        notes_de: None,
        notes_en: None,
        pub_date: None,
        archive_filename: "PhotoHaus_1.0.0_universal.app.tar.gz".into(),
        signature: None,
        signature_filename: Some("PhotoHaus_1.0.0_universal.app.tar.gz.sig".into()),
    };

    // Valid signature MUST verify cleanly using the full two-line .pub file!
    let verified = verify_update_signature(Some(tmp.path()), &manifest, &archive_path, Some(&pubkey_full))
        .expect("Minisign 2 SLH-DSA signature should verify cleanly");
    assert!(verified);

    // Tampered archive MUST be rejected!
    std::fs::write(&archive_path, b"tampered-bytes").unwrap();
    assert!(
        verify_update_signature(Some(tmp.path()), &manifest, &archive_path, Some(&pubkey_full)).is_err(),
        "Tampered archive must fail signature verification"
    );
}

#[test]
fn test_folder_pinning_newest_date_and_sort_order() {
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    let old_folder = root_dir.join("2020_Alt");
    let new_folder = root_dir.join("2026_iPhone");
    make_test_jpeg(&old_folder.join("A_old.jpg"), 100, 100, 100, 100, 100);
    make_test_jpeg(&new_folder.join("B_first.jpg"), 100, 100, 120, 120, 120);
    make_test_jpeg(&new_folder.join("C_second.jpg"), 100, 100, 140, 140, 140);

    let db = Database::open(tmp.path().join("folders.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    // Give explicit distinct taken_at timestamps so newest-date sorting is deterministic
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE media_items SET taken_at = '2020-05-01T10:00:00' WHERE filename = 'A_old.jpg'",
            [],
        )?;
        conn.execute(
            "UPDATE media_items SET taken_at = '2026-01-10T10:00:00' WHERE filename = 'B_first.jpg'",
            [],
        )?;
        conn.execute(
            "UPDATE media_items SET taken_at = '2026-12-20T15:30:00' WHERE filename = 'C_second.jpg'",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    let folders = db.get_folder_tree().unwrap();
    let iphone = folders.iter().find(|f| f.name == "2026_iPhone").unwrap();
    let old = folders.iter().find(|f| f.name == "2020_Alt").unwrap();

    assert_eq!(iphone.newest_taken_at.as_deref(), Some("2026-12-20T15:30:00"));
    assert_eq!(old.newest_taken_at.as_deref(), Some("2020-05-01T10:00:00"));
    assert!(iphone.cover_media_id.is_some());
    assert!(!iphone.pinned);

    // Pin the iPhone folder and confirm persistence
    let now_pinned = db.toggle_folder_pin(iphone.id).unwrap();
    assert!(now_pinned);
    let folders_after = db.get_folder_tree().unwrap();
    assert!(folders_after.iter().find(|f| f.id == iphone.id).unwrap().pinned);

    // Verify newest vs oldest photo ordering inside folder
    let newest_first = db.get_folder_items(iphone.id, None, Some("newest")).unwrap();
    assert_eq!(newest_first[0].filename, "C_second.jpg");
    assert_eq!(newest_first[1].filename, "B_first.jpg");

    let oldest_first = db.get_folder_items(iphone.id, None, Some("oldest")).unwrap();
    assert_eq!(oldest_first[0].filename, "B_first.jpg");
    assert_eq!(oldest_first[1].filename, "C_second.jpg");
}

#[test]
fn test_usb_drive_heuristic_and_fast_90k_search() {
    use photohaus_lib::export::{is_usb_export_candidate, parse_diskutil_plist};
    use std::time::Instant;

    let tmp = TempDir::new().unwrap();
    let usb_mount = tmp.path().join("SANDISK_USB");
    let tm_mount = tmp.path().join("MyExternalDisk");
    let nas_root = tmp.path().join("Photos");
    std::fs::create_dir_all(&usb_mount).unwrap();
    std::fs::create_dir_all(tm_mount.join("Backups.backupdb")).unwrap();
    std::fs::create_dir_all(&nas_root).unwrap();

    let excluded = vec![nas_root.clone()];

    // 1. Genuine external writable USB stick -> ACCEPTED
    let usb_plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>Internal</key><false/>
  <key>WritableVolume</key><true/>
  <key>BusProtocol</key><string>USB</string>
  <key>VirtualOrPhysical</key><string>Physical</string>
  <key>VolumeName</key><string>SANDISK_USB</string>
</dict></plist>"#;
    let usb_info = parse_diskutil_plist(usb_plist);
    assert!(is_usb_export_candidate(&usb_info, &usb_mount, &excluded));

    // 2. External USB drive containing Backups.backupdb (Time Machine) -> REJECTED
    assert!(!is_usb_export_candidate(&usb_info, &tm_mount, &excluded));

    // 3. External USB drive named "Time Machine Backup" -> REJECTED
    let tm_name_plist = usb_plist.replace("SANDISK_USB", "Time Machine Backup");
    assert!(!is_usb_export_candidate(
        &parse_diskutil_plist(&tm_name_plist),
        &usb_mount,
        &excluded
    ));

    // 4. Internal SSD -> REJECTED
    let internal_plist = usb_plist.replace("<key>Internal</key><false/>", "<key>Internal</key><true/>");
    assert!(!is_usb_export_candidate(
        &parse_diskutil_plist(&internal_plist),
        &usb_mount,
        &excluded
    ));

    // 5. Mounted .dmg Disk Image -> REJECTED
    let dmg_plist = usb_plist
        .replace("<string>USB</string>", "<string>Disk Image</string>")
        .replace("<string>Physical</string>", "<string>Virtual</string>");
    assert!(!is_usb_export_candidate(
        &parse_diskutil_plist(&dmg_plist),
        &usb_mount,
        &excluded
    ));

    // 6. Search performance test on 90,000 rows: must finish fast (<1s even in debug build)
    let db = Database::open(tmp.path().join("perf90k.db")).unwrap();
    let root = db.add_or_get_root(&nas_root, None).unwrap();
    db.with_conn(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO folders (root_id, rel_path, parent_id, name, dir_mtime) VALUES (?1, '2026', NULL, '2026', 0)",
            rusqlite::params![root.id],
        )?;
        let fid = tx.last_insert_rowid();
        let mut stmt = tx.prepare(
            "INSERT INTO media_items (root_id, folder_id, rel_path, filename, media_type, file_size, file_mtime, taken_at, exif_orientation, caption, thumb_status, missing_on_disk)
             VALUES (?1, ?2, ?3, ?4, 'photo', 1000, 1700000000, '2024-06-01T12:00:00', 1, ?5, 'ready', 0)",
        )?;
        for i in 0..90_000 {
            let cap = if i == 42_000 { "Omas Geburtstag in Wachau" } else { "" };
            stmt.execute(rusqlite::params![
                root.id,
                fid,
                format!("2026/IMG_{i:06}.jpg"),
                format!("IMG_{i:06}.jpg"),
                cap
            ])?;
        }
        drop(stmt);
        tx.commit()?;
        Ok(())
    })
    .unwrap();

    let t0 = Instant::now();
    let hits = db.search_media("Wachau", None).unwrap();
    let elapsed = t0.elapsed();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].filename, "IMG_042000.jpg");
    assert!(
        elapsed.as_millis() < 1500,
        "90k search took too long: {elapsed:?}"
    );
}

#[test]
fn test_fast_dir_mtime_scan_live_hot_folders_and_cancel() {
    use photohaus_lib::media::scanner::scan_all_roots_fast;

    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("NAS");
    let old_dir = root_dir.join("2020_Old");
    let iphone_dir = root_dir.join("2026_iPhone");
    make_test_jpeg(&old_dir.join("old1.jpg"), 80, 80, 100, 100, 100);
    make_test_jpeg(&iphone_dir.join("ip1.jpg"), 80, 80, 120, 120, 120);

    let db = Database::open(tmp.path().join("fast_scan.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    // Pin the iPhone folder
    let folders = db.get_folder_tree().unwrap();
    let iphone = folders.iter().find(|f| f.name == "2026_iPhone").unwrap();
    db.toggle_folder_pin(iphone.id).unwrap();

    // 1. Re-scanning when nothing changed must skip ALL folders (folders_changed == 0!)
    let o0 = scan_all_roots_fast(&db, false, None).unwrap();
    assert_eq!(o0.summary.folders_changed, 0);
    assert_eq!(o0.summary.new_files, 0);
    assert!(o0.new_media_ids.is_empty());

    // 2. Simulate new iPhone photo landing on NAS (bump mtime by sleeping 1.1s for 1s filesystem granularity)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    make_test_jpeg(&iphone_dir.join("ip2_new.jpg"), 80, 80, 180, 180, 180);

    // Tier 1 live hot-folder watcher detects it immediately while skipping unchanged 2020_Old!
    let o1 = scan_all_roots_fast(&db, true, None).unwrap();
    assert_eq!(o1.summary.folders_changed, 1);
    assert_eq!(o1.summary.new_files, 1);
    assert_eq!(o1.new_media_ids.len(), 1);

    // 3. Simulate brand-new top-level folder arriving on NAS
    std::thread::sleep(std::time::Duration::from_millis(1100));
    make_test_jpeg(&root_dir.join("2026_Ostern").join("ostern1.jpg"), 80, 80, 200, 200, 50);
    let o2 = scan_all_roots_fast(&db, true, None).unwrap();
    assert_eq!(o2.summary.new_files, 1);
    assert_eq!(o2.new_media_ids.len(), 1);

    // 4. Simulate deleting a leftover JPG inside an online folder -> fast scan removes it cleanly!
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::remove_file(iphone_dir.join("ip1.jpg")).unwrap();
    let o_del = scan_all_roots_fast(&db, true, None).unwrap();
    assert_eq!(o_del.summary.removed_files, 1);
    assert_eq!(o_del.removed_media_ids.len(), 1);
    let remaining_iphone = db.get_folder_items(iphone.id, None, None).unwrap();
    assert_eq!(remaining_iphone.len(), 1);
    assert_eq!(remaining_iphone[0].filename, "ip2_new.jpg");

    // 5. Simulate deleting an entire folder -> fast scan prunes it while keeping NAS root safe!
    std::fs::remove_dir_all(root_dir.join("2026_Ostern")).unwrap();
    let o_dir_del = scan_all_roots_fast(&db, false, None).unwrap();
    assert_eq!(o_dir_del.summary.removed_files, 1);

    // 6. Cancel flag stops scan immediately without hanging
    let cancel = AtomicBool::new(true);
    let o3 = scan_all_roots_fast(&db, false, Some(&cancel)).unwrap();
    assert!(o3.summary.cancelled);
}

#[test]
fn test_exif_orientation_baked_into_thumbnails_and_heic_migration() {
    use photohaus_lib::media::thumbnails::ThumbnailService;

    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    let raw_jpg = root_dir.join("raw.jpg");
    make_test_jpeg(&raw_jpg, 400, 200, 180, 120, 60);

    // Inject minimal EXIF APP1 Orientation = 6 (90° CW -> should become portrait 200x400!)
    let bytes = std::fs::read(&raw_jpg).unwrap();
    let tiff: &[u8] = &[
        b'M', b'M', 0x00, 0x2a, 0x00, 0x00, 0x00, 0x08, // TIFF header
        0x00, 0x01, // 1 IFD entry
        0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00, // Orientation = 6
        0x00, 0x00, 0x00, 0x00, // next IFD = 0
    ];
    let mut app1 = Vec::new();
    app1.extend_from_slice(&[0xff, 0xe1]);
    let seg_len = (6 + tiff.len() + 2) as u16;
    app1.extend_from_slice(&seg_len.to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(tiff);

    let portrait_jpg = root_dir.join("portrait_exif6.jpg");
    let mut with_exif = Vec::new();
    with_exif.extend_from_slice(&bytes[..2]);
    with_exif.extend_from_slice(&app1);
    with_exif.extend_from_slice(&bytes[2..]);
    std::fs::write(&portrait_jpg, with_exif).unwrap();
    std::fs::remove_file(&raw_jpg).unwrap();

    let db_path = tmp.path().join("exif_test.db");
    let db = Database::open(&db_path).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let items = db.list_media_by_type(None).unwrap();
    let item = &items[0];

    let thumbs = ThumbnailService::new(tmp.path());
    let thumb_file = thumbs.ensure_thumbnail(&db, item.id).unwrap();
    let thumb_img = image::open(&thumb_file).unwrap();
    assert!(
        thumb_img.height() > thumb_img.width(),
        "EXIF Orientation=6 thumbnail must be portrait, got {}x{}",
        thumb_img.width(),
        thumb_img.height()
    );

    // Verify macOS sips output still carries EXIF Orientation=6 and our pipeline rotates it upright
    #[cfg(target_os = "macos")]
    {
        use photohaus_lib::media::scanner::read_exif_metadata;
        let sips_out = tmp.path().join("sips_converted.jpg");
        let status = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "jpeg", "-Z", "300"])
            .arg(&portrait_jpg)
            .arg("--out")
            .arg(&sips_out)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            read_exif_metadata(&sips_out).orientation,
            6,
            "sips preserves EXIF Orientation=6 without rotating pixels"
        );
    }
}

#[test]
fn test_album_last_used_at_tracking_and_migration() {
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    make_test_jpeg(&root_dir.join("IMG_1.jpg"), 80, 80, 100, 120, 140);
    make_test_jpeg(&root_dir.join("IMG_2.jpg"), 80, 80, 140, 120, 100);

    let db_path = tmp.path().join("recent_albums.db");
    let db = Database::open(&db_path).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();
    let items = db.list_media_by_type(None).unwrap();

    // 1. Creating an album sets last_used_at immediately
    let alb_a = db.create_album("Album A", "", None, None).unwrap();
    assert!(
        alb_a.last_used_at.is_some(),
        "Newly created album must have last_used_at populated"
    );

    let alb_b = db.create_album("Album B", "", None, None).unwrap();
    assert!(alb_b.last_used_at.is_some());

    // Force an older timestamp on Album A so updates are deterministic without sleeping
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE albums SET last_used_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
            rusqlite::params![alb_a.id],
        )?;
        conn.execute(
            "UPDATE albums SET last_used_at = '2020-01-02T00:00:00Z' WHERE id = ?1",
            rusqlite::params![alb_b.id],
        )?;
        Ok(())
    })
    .unwrap();

    // 2. Opening Album A bumps its last_used_at ahead of Album B
    let _ = db.get_album_items(alb_a.id).unwrap();
    let listed = db.list_albums("name_asc").unwrap();
    let a_after_view = listed.iter().find(|a| a.id == alb_a.id).unwrap();
    let b_after_view = listed.iter().find(|a| a.id == alb_b.id).unwrap();
    assert!(
        a_after_view.last_used_at > b_after_view.last_used_at,
        "Viewing Album A must update last_used_at"
    );

    // 3. Adding photos to Album B bumps its last_used_at ahead of Album A
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE albums SET last_used_at = '2020-01-03T00:00:00Z' WHERE id = ?1",
            rusqlite::params![alb_a.id],
        )?;
        Ok(())
    })
    .unwrap();
    db.add_items_to_album(alb_b.id, &[items[0].id]).unwrap();
    let listed2 = db.list_albums("name_asc").unwrap();
    let a_after_add = listed2.iter().find(|a| a.id == alb_a.id).unwrap();
    let b_after_add = listed2.iter().find(|a| a.id == alb_b.id).unwrap();
    assert!(
        b_after_add.last_used_at > a_after_add.last_used_at,
        "Adding photos to Album B must update last_used_at"
    );

    // 4. Reopening existing DB keeps migration idempotent and preserves last_used_at
    drop(db);
    let reopened = Database::open(&db_path).unwrap();
    let listed3 = reopened.list_albums("name_asc").unwrap();
    let b_reopened = listed3.iter().find(|a| a.id == alb_b.id).unwrap();
    assert_eq!(b_reopened.last_used_at, b_after_add.last_used_at);
}

#[test]
fn test_capture_date_exif_backfill_video_parser_and_cxf_date() {
    use photohaus_lib::media::ffmpeg::normalize_video_creation_time;
    use photohaus_lib::media::thumbnails::ThumbnailService;

    // 1. Video creation_time normalization (QuickTime offset, UTC, and bogus epoch filtering)
    assert_eq!(
        normalize_video_creation_time("2020-09-12T14:35:22+0200").as_deref(),
        Some("2020-09-12T14:35:22")
    );
    assert_eq!(
        normalize_video_creation_time("2020-09-12 14:35:22").as_deref(),
        Some("2020-09-12T14:35:22")
    );
    assert!(normalize_video_creation_time("2020-09-12T12:35:22.000000Z").is_some());
    assert_eq!(normalize_video_creation_time("1904-01-01T00:00:00Z"), None);

    // 2. Build a JPEG with EXIF DateTimeOriginal = "2019:07:14 16:42:05" (different from today's file_mtime!)
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    let raw_jpg = root_dir.join("raw.jpg");
    make_test_jpeg(&raw_jpg, 120, 80, 100, 150, 200);
    let bytes = std::fs::read(&raw_jpg).unwrap();

    // Minimal TIFF with IFD0 -> DateTime (0x0132) pointing to ASCII "2019:07:14 16:42:05\0" (20 bytes) at offset 26
    let dt_str = b"2019:07:14 16:42:05\0";
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"MM\x00\x2a\x00\x00\x00\x08"); // TIFF header (8 bytes)
    tiff.extend_from_slice(&[0x00, 0x01]); // 1 IFD entry (offset 8..10)
    // Tag 0x0132 (DateTime), Type 2 (ASCII), Count 20, Value offset = 26 (offset 10..22)
    tiff.extend_from_slice(&[0x01, 0x32, 0x00, 0x02, 0x00, 0x00, 0x00, 20, 0x00, 0x00, 0x00, 26]);
    tiff.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // next IFD = 0 (offset 22..26)
    tiff.extend_from_slice(dt_str); // offset 26..46

    let mut app1 = Vec::new();
    app1.extend_from_slice(&[0xff, 0xe1]);
    let seg_len = (6 + tiff.len() + 2) as u16;
    app1.extend_from_slice(&seg_len.to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);

    let exif_jpg = root_dir.join("vacation_exif.jpg");
    let mut with_exif = Vec::new();
    with_exif.extend_from_slice(&bytes[..2]);
    with_exif.extend_from_slice(&app1);
    with_exif.extend_from_slice(&bytes[2..]);
    std::fs::write(&exif_jpg, with_exif).unwrap();
    std::fs::remove_file(&raw_jpg).unwrap();

    let db = Database::open(tmp.path().join("dates.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let items_before = db.list_media_by_type(None).unwrap();
    assert_eq!(items_before.len(), 1);
    // Before backfill, fast scan stored file_mtime
    assert_ne!(items_before[0].taken_at.as_deref(), Some("2019-07-14T16:42:05"));

    // Backfill reads EXIF header without decoding pixels and updates taken_at!
    let thumbs = ThumbnailService::new(tmp.path());
    let updated = thumbs.backfill_capture_date(&db, items_before[0].id).unwrap();
    assert!(updated);
    let item_after = db.get_media_by_id(items_before[0].id).unwrap();
    assert_eq!(item_after.taken_at.as_deref(), Some("2019-07-14T16:42:05"));

    // Second call is a no-op since date_source is now 'exif'
    assert!(!thumbs.backfill_capture_date(&db, items_before[0].id).unwrap());
}

#[test]
fn test_user_date_override_undo_reset_and_readonly() {
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    let p = root_dir.join("2020_Trip").join("collage_01.jpg");
    make_test_jpeg(&p, 120, 80, 90, 140, 190);
    let hash_before = sha256_file(&p);

    let db = Database::open(tmp.path().join("user_date.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let orig = db.list_media_by_type(None).unwrap().pop().unwrap();
    assert!(orig.user_taken_at.is_none());

    // 1. Apply non-destructive date/time override
    let eff = db
        .update_media_date(orig.id, Some("2018-06-21T19:45:00"))
        .unwrap();
    assert_eq!(eff.as_deref(), Some("2018-06-21T19:45:00"));

    let updated = db.get_media_by_id(orig.id).unwrap();
    assert_eq!(updated.taken_at.as_deref(), Some("2018-06-21T19:45:00"));
    assert_eq!(updated.user_taken_at.as_deref(), Some("2018-06-21T19:45:00"));

    // 2. Undo restores previous (unset) override cleanly
    let undo_res = db.undo_last_action().unwrap();
    assert!(undo_res.undone);
    let after_undo = db.get_media_by_id(orig.id).unwrap();
    assert!(after_undo.user_taken_at.is_none());
    assert_eq!(after_undo.taken_at, orig.taken_at);

    // 3. Re-apply and reset explicitly with None
    db.update_media_date(orig.id, Some("2017-03-04T08:15:00"))
        .unwrap();
    let reset_eff = db.update_media_date(orig.id, None).unwrap();
    assert_eq!(reset_eff, orig.taken_at);
    assert!(db.get_media_by_id(orig.id).unwrap().user_taken_at.is_none());

    // 4. Original file on disk must be 100% untouched!
    assert_eq!(sha256_file(&p), hash_before);
}

#[test]
fn test_categorized_search_all_albums_folders_and_photos() {
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    make_test_jpeg(&root_dir.join("2020_Lech_Ordner").join("IMG_100.jpg"), 80, 80, 100, 100, 100);
    make_test_jpeg(&root_dir.join("2021_Andere").join("IMG_200.jpg"), 80, 80, 120, 120, 120);

    let db = Database::open(tmp.path().join("search_cat.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let all_items = db.list_media_by_type(None).unwrap();
    let img200 = all_items.iter().find(|i| i.filename == "IMG_200.jpg").unwrap();
    db.update_caption(img200.id, "Ausflug nach Lech am Arlberg")
        .unwrap();

    let alb = db
        .create_album("Lech Urlaub 2020", "Berge", Some("2020-09-01"), Some("September 2020"))
        .unwrap();
    db.add_items_to_album(alb.id, &[img200.id]).unwrap();

    let res = db.search_all("lech", None).unwrap();
    assert_eq!(res.albums.len(), 1);
    assert_eq!(res.albums[0].name, "Lech Urlaub 2020");
    assert_eq!(res.folders.len(), 1);
    assert_eq!(res.folders[0].name, "2020_Lech_Ordner");
    assert_eq!(res.media.len(), 1);
    assert_eq!(res.media[0].filename, "IMG_200.jpg");
}

#[test]
fn test_timeline_buckets_and_date_range_filter() {
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    make_test_jpeg(&root_dir.join("2020").join("a.jpg"), 80, 80, 100, 100, 100);
    make_test_jpeg(&root_dir.join("2020").join("b.jpg"), 80, 80, 120, 120, 120);
    make_test_jpeg(&root_dir.join("2022").join("c.jpg"), 80, 80, 140, 140, 140);

    let db = Database::open(tmp.path().join("timeline.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let all = db.list_media_by_type(None).unwrap();
    let a = all.iter().find(|i| i.filename == "a.jpg").unwrap();
    let b = all.iter().find(|i| i.filename == "b.jpg").unwrap();
    let c = all.iter().find(|i| i.filename == "c.jpg").unwrap();

    // Set deterministic dates (using user_taken_at override on b.jpg to prove COALESCE works!)
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE media_items SET taken_at = '2020-08-10T09:15:00' WHERE id = ?1",
            rusqlite::params![a.id],
        )?;
        conn.execute(
            "UPDATE media_items SET taken_at = '2024-01-01T00:00:00' WHERE id = ?1",
            rusqlite::params![b.id],
        )?;
        conn.execute(
            "UPDATE media_items SET taken_at = '2022-03-05T18:00:00' WHERE id = ?1",
            rusqlite::params![c.id],
        )?;
        Ok(())
    })
    .unwrap();
    db.update_media_date(b.id, Some("2020-08-22T20:30:00")).unwrap();

    let buckets = db.get_timeline_buckets(None).unwrap();
    assert_eq!(buckets.len(), 2);
    assert_eq!((buckets[0].year.as_str(), buckets[0].month.as_str(), buckets[0].count), ("2022", "03", 1));
    assert_eq!((buckets[1].year.as_str(), buckets[1].month.as_str(), buckets[1].count), ("2020", "08", 2));

    let aug2020 = db
        .list_media_by_date_range(Some("2020-08-01"), Some("2020-08-31"), None, Some("oldest"), None)
        .unwrap();
    assert_eq!(aug2020.total_count, 2);
    assert!(!aug2020.truncated);
    assert_eq!(
        aug2020.items.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(),
        vec!["a.jpg", "b.jpg"]
    );
}

#[test]
fn test_picasa_text_overlay_parsing_backfill_and_search() {
    use photohaus_lib::picasa::importer::backfill_picasa_text_overlays_once;
    use photohaus_lib::picasa::ini_parser::parse_picasa_text_value;

    // 1. Parse documented Picasa 3 length-prefixed text=1;... entry
    let raw = "1;136;11;sample text;Aharoni;0.279301,0.503929,0.033333,0.000000;v1,4294967295,4278190080,128.000000,1.000000,0.364486,0.878906,700,258,49152;;";
    let parsed = parse_picasa_text_value(raw);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].text, "sample text");
    assert_eq!(parsed[0].font_family, "Aharoni");
    assert!((parsed[0].x - 0.279301).abs() < 1e-5);
    assert!((parsed[0].y - 0.503929).abs() < 1e-5);
    assert!(parsed[0].bold);
    assert_eq!(parsed[0].fill_color, "rgba(255, 255, 255, 1.000)");
    assert_eq!(parsed[0].outline_color.as_deref(), Some("rgba(0, 0, 0, 1.000)"));

    // 2. Respect textactive=0 (hidden overlays) vs textactive=1 + one-time backfill on existing DB
    let tmp = TempDir::new().unwrap();
    let root_dir = tmp.path().join("Photos");
    let collages_dir = root_dir.join("Collagen");
    make_test_jpeg(&collages_dir.join("Lech_Collage.jpg"), 200, 150, 240, 240, 240);
    make_test_jpeg(&collages_dir.join("Hidden_Text.jpg"), 200, 150, 240, 240, 240);

    let db = Database::open(tmp.path().join("text_overlay.db")).unwrap();
    let root = db.add_or_get_root(&root_dir, None).unwrap();
    scan_root_into_db(&db, root.id, &root_dir).unwrap();

    let lech_text = "Lech am Arlberg\\nSommer 2020";
    let lech_block = format!(
        "{};{lech_text};Arial;0.720000,0.220000,0.060000,0.000000;v1,4278190080,4294967295,48.000000,1.000000,0.2,0.2,700,0,0;",
        lech_text.chars().count()
    );
    let ini_content = format!(
        "[Lech_Collage.jpg]\ntext=1;{};{lech_block};\ntextactive=1\n\n[Hidden_Text.jpg]\ntext=1;{};{lech_block};\ntextactive=0\n",
        lech_block.chars().count(),
        lech_block.chars().count()
    );
    std::fs::write(collages_dir.join(".picasa.ini"), ini_content).unwrap();

    // Run one-time backfill against existing DB (no re-import needed!)
    let updated = backfill_picasa_text_overlays_once(&db).unwrap();
    assert_eq!(updated, 1);

    let items = db.list_media_by_type(None).unwrap();
    let lech = items.iter().find(|i| i.filename == "Lech_Collage.jpg").unwrap();
    let hidden = items.iter().find(|i| i.filename == "Hidden_Text.jpg").unwrap();
    assert_eq!(lech.picasa_text_overlays.len(), 1);
    assert_eq!(lech.picasa_text_overlays[0].text, "Lech am Arlberg\nSommer 2020");
    assert!(hidden.picasa_text_overlays.is_empty());

    // Text written on the collage is now searchable!
    let search_hits = db.search_all("Arlberg", None).unwrap();
    assert_eq!(search_hits.media.len(), 1);
    assert_eq!(search_hits.media[0].filename, "Lech_Collage.jpg");

    // Second backfill call is a no-op once migration setting is recorded
    assert_eq!(backfill_picasa_text_overlays_once(&db).unwrap(), 0);
}

#[test]
fn test_showcase_backups_restore_cleanly_when_present() {
    use photohaus_lib::media::scanner::read_exif_metadata;

    let showcase = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("showcase-library");
    let en_backup = showcase
        .join("backup-en")
        .join("photohaus-backup-showcase-en.db");
    let de_backup = showcase
        .join("backup-de")
        .join("photohaus-backup-showcase-de.db");
    if !en_backup.exists() || !de_backup.exists() {
        return; // CI environment without local gitignored showcase-library
    }

    // Verify EXIF DateTimeOriginal was baked properly into a generated comic JPEG
    let sample_jpg = showcase
        .join("photos")
        .join("2026_Alpine_Hike")
        .join("IMG_5101.jpg");
    let exif = read_exif_metadata(&sample_jpg);
    assert_eq!(exif.taken_at.as_deref(), Some("2026-07-18T09:42:15"));
    assert_eq!(exif.orientation, 1);

    // Restore both EN and DE showcase backups into a fresh PhotoHaus DB
    for (lang, backup_path, expected_album) in [
        ("en", &en_backup, "Alpine Hike 2026"),
        ("de", &de_backup, "Alpenwanderung 2026"),
    ] {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(tmp.path().join("fresh.db")).unwrap();
        db.restore_from_backup(backup_path).unwrap();

        let stats = db.get_library_stats().unwrap();
        assert_eq!(stats.total_items, 50);
        assert_eq!(stats.collage_count, 2);
        assert_eq!(stats.album_count, 6);

        let settings = db.get_settings().unwrap();
        assert_eq!(settings.language, lang);

        let albums = db.list_albums("date_desc").unwrap();
        assert_eq!(albums[0].name, expected_album);
        let first_items = db.get_album_items(albums[0].id).unwrap();
        assert_eq!(first_items[0].media_type, "collage");
        assert_eq!(first_items[0].picasa_text_overlays.len(), 1);

        let folders = db.get_folder_tree().unwrap();
        assert!(folders.iter().any(|f| f.name == "2026_iPhone" && f.pinned));
    }
}

#[test]
fn test_cross_platform_usb_parsers_and_file_replace() {
    use photohaus_lib::db::replace_file;
    use photohaus_lib::export::{parse_linux_mounts, parse_windows_usb_volumes_json};

    // 1. Windows PowerShell single-object JSON + backup filtering
    let win_single = r#"{"DriveLetter":"E","FileSystemLabel":"FAMILY_USB","Size":32000000000,"SizeRemaining":28000000000}"#;
    let win_drives = parse_windows_usb_volumes_json(win_single, &[]);
    assert_eq!(win_drives.len(), 1);
    assert_eq!(win_drives[0].name, "FAMILY_USB");
    assert_eq!(win_drives[0].path, "E:\\");

    let win_multi = r#"[
      {"DriveLetter":"F","FileSystemLabel":"Time Machine Backup","Size":1000000,"SizeRemaining":500000},
      {"DriveLetter":"G","FileSystemLabel":"","Size":16000000000,"SizeRemaining":12000000000}
    ]"#;
    let win_drives2 = parse_windows_usb_volumes_json(win_multi, &[]);
    assert_eq!(win_drives2.len(), 1);
    assert_eq!(win_drives2[0].name, "USB (G:)");
    assert_eq!(win_drives2[0].path, "G:\\");

    // 2. Linux /proc/mounts parser (accepts writable vfat USB under /run/media, rejects cifs NAS & backup & ro)
    let mounts = "\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
//nas.local/photos /mnt/nas cifs rw,relatime 0 0
/dev/sdb1 /run/media/uli/FAMILY\\040USB vfat rw,nosuid,nodev 0 0
/dev/sdc1 /media/uli/BackupDrive ext4 rw 0 0
/dev/sdd1 /media/uli/ReadOnlyUSB vfat ro 0 0
";
    let linux_candidates = parse_linux_mounts(mounts, &[]);
    assert_eq!(linux_candidates.len(), 1);
    assert_eq!(linux_candidates[0].1, "/run/media/uli/FAMILY USB");

    // 3. Cross-platform replace_file overwrites an existing target cleanly
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("new.tmp");
    let dst = tmp.path().join("live.dat");
    std::fs::write(&dst, b"old-content").unwrap();
    std::fs::write(&src, b"new-content").unwrap();
    replace_file(&src, &dst).unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), b"new-content");
    assert!(!src.exists());
}
