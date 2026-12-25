use crate::error::{AppError, AppResult};
use flate2::read::GzDecoder;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use tar::Archive;

/// Optional compile-time Minisign public key (set via PHOTOHAUS_UPDATE_PUBKEY at release build time).
/// When present, every NAS update archive MUST match this cryptographic signature before installation.
pub const EMBEDDED_UPDATE_PUBKEY: Option<&str> = option_env!("PHOTOHAUS_UPDATE_PUBKEY");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub version: String,
    pub notes_de: Option<String>,
    pub notes_en: Option<String>,
    pub pub_date: Option<String>,
    pub archive_filename: String,
    pub signature: Option<String>,
    pub signature_filename: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub update_available: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes_de: Option<String>,
    pub notes_en: Option<String>,
    pub pub_date: Option<String>,
    pub archive_path: Option<String>,
    pub signature_verified: bool,
}

pub fn check_nas_update(update_dir: &Path) -> AppResult<UpdateCheckResult> {
    let current_str = env!("CARGO_PKG_VERSION").to_string();
    let manifest_path = update_dir.join("latest.json");

    if !manifest_path.exists() {
        return Ok(UpdateCheckResult {
            update_available: false,
            current_version: current_str,
            latest_version: None,
            notes_de: None,
            notes_en: None,
            pub_date: None,
            archive_path: None,
            signature_verified: false,
        });
    }

    let raw = std::fs::read_to_string(&manifest_path)?;
    let manifest: UpdateManifest = serde_json::from_str(&raw)?;

    let current_ver = Version::parse(&current_str)
        .map_err(|e| AppError::Update(format!("Ungültige aktuelle Version: {e}")))?;
    let latest_ver = Version::parse(manifest.version.trim_start_matches('v'))
        .map_err(|e| AppError::Update(format!("Ungültige Update-Version: {e}")))?;

    if latest_ver <= current_ver {
        return Ok(UpdateCheckResult {
            update_available: false,
            current_version: current_str,
            latest_version: Some(manifest.version),
            notes_de: manifest.notes_de,
            notes_en: manifest.notes_en,
            pub_date: manifest.pub_date,
            archive_path: None,
            signature_verified: false,
        });
    }

    let archive_path = update_dir.join(&manifest.archive_filename);
    if !archive_path.exists() {
        return Err(AppError::Update(format!(
            "Update-Archiv fehlt im Update-Ordner: {}",
            manifest.archive_filename
        )));
    }

    let sig_verified = verify_update_signature(update_dir, &manifest, &archive_path, EMBEDDED_UPDATE_PUBKEY)?;

    Ok(UpdateCheckResult {
        update_available: true,
        current_version: current_str,
        latest_version: Some(manifest.version),
        notes_de: manifest.notes_de,
        notes_en: manifest.notes_en,
        pub_date: manifest.pub_date,
        archive_path: Some(archive_path.to_string_lossy().to_string()),
        signature_verified: sig_verified,
    })
}

/// Verifies the Minisign cryptographic signature of `archive_path` when a public key is configured.
pub fn verify_update_signature(
    update_dir: &Path,
    manifest: &UpdateManifest,
    archive_path: &Path,
    pubkey_str: Option<&str>,
) -> AppResult<bool> {
    let Some(pk_str) = pubkey_str.filter(|s| !s.trim().is_empty()) else {
        return Ok(false);
    };

    let sig_text = if let Some(inline) = &manifest.signature {
        inline.clone()
    } else {
        let sig_name = manifest
            .signature_filename
            .clone()
            .unwrap_or_else(|| format!("{}.sig", manifest.archive_filename));
        let sig_path = update_dir.join(&sig_name);
        if !sig_path.exists() {
            return Err(AppError::Update(format!(
                "Signaturdatei fehlt: {sig_name}"
            )));
        }
        std::fs::read_to_string(&sig_path)?
    };

    let pubkey = PublicKey::from_base64(pk_str.trim())
        .or_else(|_| PublicKey::decode(pk_str.trim()))
        .map_err(|e| AppError::Update(format!("Ungültiger Update-Schlüssel: {e}")))?;

    let sig = Signature::decode(sig_text.trim())
        .map_err(|e| AppError::Update(format!("Ungültige Update-Signatur: {e}")))?;

    let archive_bytes = std::fs::read(archive_path)?;
    pubkey
        .verify(&archive_bytes, &sig, false)
        .map_err(|e| AppError::Update(format!("Signaturprüfung fehlgeschlagen: {e}")))?;

    Ok(true)
}

/// Extracts a verified `.app.tar.gz` update into a local staging directory and launches
/// a tiny detached macOS helper script that atomically replaces the running `.app` and relaunches it.
pub fn install_nas_update(update_dir: &Path, app_data_dir: &Path) -> AppResult<String> {
    let check = check_nas_update(update_dir)?;
    if !check.update_available {
        return Err(AppError::Update("Kein neues Update verfügbar".into()));
    }
    if EMBEDDED_UPDATE_PUBKEY.is_some() && !check.signature_verified {
        return Err(AppError::Update(
            "Update-Signatur konnte nicht verifiziert werden".into(),
        ));
    }

    let archive_path = PathBuf::from(
        check
            .archive_path
            .ok_or_else(|| AppError::Update("Kein Archivpfad".into()))?,
    );

    let staging_dir = app_data_dir.join("update_staging");
    if staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    std::fs::create_dir_all(&staging_dir)?;

    let tar_gz = File::open(&archive_path)?;
    let decompressor = GzDecoder::new(tar_gz);
    let mut archive = Archive::new(decompressor);
    archive.unpack(&staging_dir)?;

    // Locate extracted `.app` bundle inside staging_dir
    let extracted_app = std::fs::read_dir(&staging_dir)?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
        .ok_or_else(|| {
            AppError::Update("Kein .app-Paket im Update-Archiv gefunden".into())
        })?;

    #[cfg(target_os = "macos")]
    {
        let current_exe = std::env::current_exe()?;
        // Typical bundle layout: /Applications/PhotoHaus.app/Contents/MacOS/photohaus
        let target_app = current_exe
            .ancestors()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .map(|p| p.to_path_buf())
            .ok_or_else(|| {
                AppError::Update(
                    "Auto-Update kann nur aus der installierten PhotoHaus.app ausgeführt werden"
                        .into(),
                )
            })?;

        let pid = std::process::id();
        let script_path = app_data_dir.join("apply_update.sh");
        let script = format!(
            "#!/bin/sh\nset -e\nwhile kill -0 {pid} 2>/dev/null; do sleep 0.3; done\nrm -rf \"{target}.old\"\nmv \"{target}\" \"{target}.old\"\nmv \"{staged}\" \"{target}\"\nrm -rf \"{target}.old\" \"{staging}\"\nopen \"{target}\"\n",
            pid = pid,
            target = target_app.display(),
            staged = extracted_app.display(),
            staging = staging_dir.display(),
        );
        std::fs::write(&script_path, script)?;

        std::process::Command::new("/bin/sh")
            .arg(&script_path)
            .spawn()?;

        return Ok(check.latest_version.unwrap_or_default());
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = extracted_app;
        Err(AppError::Update(
            "Automatische Installation wird derzeit unter macOS unterstützt".into(),
        ))
    }
}
