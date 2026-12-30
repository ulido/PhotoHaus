use crate::error::{AppError, AppResult};
#[cfg(target_os = "macos")]
use flate2::read::GzDecoder;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
use std::fs::File;
use std::path::Path;
use std::process::Command;
#[cfg(target_os = "macos")]
use tar::Archive;

/// Public GitHub Releases base URL for automatic update checks and downloads.
pub const DEFAULT_RELEASES_BASE_URL: &str = "https://github.com/ulido/PhotoHaus/releases";

/// Optional compile-time Minisign public key (set via PHOTOHAUS_UPDATE_PUBKEY at release build time).
/// When present, every downloaded update archive MUST pass cryptographic verification before installation.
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
    pub archive_filename: Option<String>,
    pub signature_filename: Option<String>,
    pub inline_signature: Option<String>,
    pub signature_verified: bool,
}

fn releases_base_url() -> String {
    std::env::var("PHOTOHAUS_UPDATE_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASES_BASE_URL.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn curl_bin() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "/usr/bin/curl"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "curl"
    }
}

fn http_get_string(url: &str, timeout_secs: u32) -> AppResult<String> {
    let out = Command::new(curl_bin())
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout_secs.to_string(),
            "-H",
            "User-Agent: PhotoHaus-Updater",
            url,
        ])
        .output()?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(AppError::Update(format!(
            "Update-Server nicht erreichbar ({stderr})"
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(target_os = "macos")]
fn http_download_file(url: &str, dest: &Path, timeout_secs: u32) -> AppResult<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("download.tmp");
    let _ = std::fs::remove_file(&tmp);

    let out = Command::new(curl_bin())
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            &timeout_secs.to_string(),
            "-H",
            "User-Agent: PhotoHaus-Updater",
            "-o",
        ])
        .arg(&tmp)
        .arg(url)
        .output()?;

    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(AppError::Update(format!(
            "Update-Download fehlgeschlagen ({stderr})"
        )));
    }

    crate::db::replace_file(&tmp, dest)?;
    Ok(())
}

/// Evaluates a parsed `latest.json` manifest against the currently running app version.
pub fn evaluate_manifest(manifest: UpdateManifest) -> AppResult<UpdateCheckResult> {
    let current_str = env!("CARGO_PKG_VERSION").to_string();
    let current_ver = Version::parse(&current_str)
        .map_err(|e| AppError::Update(format!("Ungültige aktuelle Version: {e}")))?;
    let latest_clean = manifest.version.trim_start_matches('v').to_string();
    let latest_ver = Version::parse(&latest_clean)
        .map_err(|e| AppError::Update(format!("Ungültige Update-Version: {e}")))?;

    if latest_ver <= current_ver {
        return Ok(UpdateCheckResult {
            update_available: false,
            current_version: current_str,
            latest_version: Some(latest_clean),
            notes_de: manifest.notes_de,
            notes_en: manifest.notes_en,
            pub_date: manifest.pub_date,
            archive_filename: None,
            signature_filename: None,
            inline_signature: None,
            signature_verified: false,
        });
    }

    let sig_filename = manifest
        .signature_filename
        .clone()
        .or_else(|| Some(format!("{}.sig", manifest.archive_filename)));

    Ok(UpdateCheckResult {
        update_available: true,
        current_version: current_str,
        latest_version: Some(latest_clean),
        notes_de: manifest.notes_de,
        notes_en: manifest.notes_en,
        pub_date: manifest.pub_date,
        archive_filename: Some(manifest.archive_filename),
        signature_filename: sig_filename,
        inline_signature: manifest.signature,
        signature_verified: false,
    })
}

/// Checks GitHub Releases (`.../releases/latest/download/latest.json`) for a newer version.
pub fn check_github_update() -> AppResult<UpdateCheckResult> {
    let base = releases_base_url();
    let manifest_url = format!("{base}/latest/download/latest.json");
    let raw = http_get_string(&manifest_url, 15)?;
    let manifest: UpdateManifest = serde_json::from_str(&raw)?;
    evaluate_manifest(manifest)
}

/// Verifies a Minisign cryptographic signature against `archive_path` when a public key is provided.
pub fn verify_update_signature(
    sig_dir_or_none: Option<&Path>,
    manifest: &UpdateManifest,
    archive_path: &Path,
    pubkey_str: Option<&str>,
) -> AppResult<bool> {
    let Some(pk_str) = pubkey_str.filter(|s| !s.trim().is_empty()) else {
        return Ok(false);
    };

    let sig_text = if let Some(inline) = &manifest.signature {
        inline.clone()
    } else if let Some(dir) = sig_dir_or_none {
        let sig_name = manifest
            .signature_filename
            .clone()
            .unwrap_or_else(|| format!("{}.sig", manifest.archive_filename));
        let sig_path = dir.join(&sig_name);
        if !sig_path.exists() {
            return Err(AppError::Update(format!(
                "Signaturdatei fehlt: {sig_name}"
            )));
        }
        std::fs::read_to_string(&sig_path)?
    } else {
        return Err(AppError::Update("Update-Signatur fehlt".into()));
    };

    let pubkey = PublicKey::from_base64(pk_str.trim())
        .or_else(|_| PublicKey::decode(pk_str.trim()))
        .map_err(|e| AppError::Update(format!("Ungültiger Update-Schlüssel: {e}")))?;

    let sig = Signature::decode(sig_text.trim())
        .map_err(|e| AppError::Update(format!("Ungültige Update-Signatur: {e}")))?;

    let archive_bytes = std::fs::read(archive_path)?;
    pubkey
        .verify(&archive_bytes, &sig, true)
        .map_err(|e| AppError::Update(format!("Signaturprüfung fehlgeschlagen: {e}")))?;

    Ok(true)
}

/// Downloads the latest release archive & signature from GitHub Releases, verifies its Minisign
/// signature, unpacks the new `.app` into staging, and spawns a detached helper to replace & relaunch.
pub fn install_github_update(app_data_dir: &Path) -> AppResult<String> {
    let base = releases_base_url();
    let manifest_url = format!("{base}/latest/download/latest.json");
    let raw = http_get_string(&manifest_url, 15)?;
    let manifest: UpdateManifest = serde_json::from_str(&raw)?;
    let check = evaluate_manifest(manifest.clone())?;

    if !check.update_available {
        return Err(AppError::Update("Kein neues Update verfügbar".into()));
    }

    let latest_ver = check
        .latest_version
        .clone()
        .ok_or_else(|| AppError::Update("Fehlende Versionsnummer".into()))?;

    // On Windows & Linux, open the GitHub Releases download page directly in the user's browser
    // so they can run the latest native installer (.exe/.msi/.AppImage/.deb).
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_data_dir;
        let release_url = format!("{base}/tag/v{latest_ver}");
        #[cfg(target_os = "windows")]
        {
            Command::new("cmd")
                .args(["/C", "start", "", &release_url])
                .spawn()?;
        }
        #[cfg(target_os = "linux")]
        {
            Command::new("xdg-open").arg(&release_url).spawn()?;
        }
        return Ok(latest_ver);
    }

    #[cfg(target_os = "macos")]
    {
        let archive_name = manifest.archive_filename.clone();

        let staging_dir = app_data_dir.join("update_staging");
        if staging_dir.exists() {
            let _ = std::fs::remove_dir_all(&staging_dir);
        }
        std::fs::create_dir_all(&staging_dir)?;

        // Pin download URL to the exact tag `v<latest_ver>` matching latest.json
        let tag_base = format!("{base}/download/v{latest_ver}");
        let archive_url = format!("{tag_base}/{archive_name}");
        let archive_path = staging_dir.join(&archive_name);
        http_download_file(&archive_url, &archive_path, 300)?;

        // Download detached `.sig` if no inline signature and a pubkey is embedded
        if EMBEDDED_UPDATE_PUBKEY.is_some() && manifest.signature.is_none() {
            let sig_name = manifest
                .signature_filename
                .clone()
                .unwrap_or_else(|| format!("{archive_name}.sig"));
            let sig_url = format!("{tag_base}/{sig_name}");
            let sig_path = staging_dir.join(&sig_name);
            http_download_file(&sig_url, &sig_path, 30)?;
        }

        let verified = verify_update_signature(
            Some(&staging_dir),
            &manifest,
            &archive_path,
            EMBEDDED_UPDATE_PUBKEY,
        )?;
        if EMBEDDED_UPDATE_PUBKEY.is_some() && !verified {
            return Err(AppError::Update(
                "Update-Signatur konnte nicht verifiziert werden".into(),
            ));
        }

        let unpack_dir = staging_dir.join("unpacked");
        std::fs::create_dir_all(&unpack_dir)?;
        let tar_gz = File::open(&archive_path)?;
        let decompressor = GzDecoder::new(tar_gz);
        let mut archive = Archive::new(decompressor);
        archive.unpack(&unpack_dir)?;

        let extracted_app = std::fs::read_dir(&unpack_dir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .ok_or_else(|| {
                AppError::Update("Kein .app-Paket im Update-Archiv gefunden".into())
            })?;

        let current_exe = std::env::current_exe()?;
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

        Command::new("/bin/sh").arg(&script_path).spawn()?;
        Ok(latest_ver)
    }
}
