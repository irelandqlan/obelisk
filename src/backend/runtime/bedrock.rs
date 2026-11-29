use crate::backend::core::http::client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BedrockRuntimeSource {
    Managed,
    System,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BedrockRuntimeKind {
    /// Valve/GE Proton-based build (invoked via `proton run <exe>` with `STEAM_COMPAT_DATA_PATH`).
    Proton,
    /// Standalone WineGDK / Xodus Wine build (invoked via `bin/wine <exe>` with `WINEPREFIX`).
    Wine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BedrockRuntime {
    pub name: String,
    pub path: PathBuf,
    pub executable: PathBuf,
    pub kind: BedrockRuntimeKind,
    pub version: String,
    pub source: BedrockRuntimeSource,
}

#[derive(Debug, Clone)]
pub struct GdkProtonRelease {
    pub tag_name: String,
    pub asset_name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Returns the managed runtimes directory (`<bedrock_data_dir>/runtimes`).
pub fn runtimes_dir(bedrock_data_dir: &Path) -> PathBuf {
    bedrock_data_dir.join("runtimes")
}

/// Returns the default shared Wine/Proton prefix directory (`<bedrock_data_dir>/prefix`).
pub fn shared_prefix_dir(bedrock_data_dir: &Path) -> PathBuf {
    bedrock_data_dir.join("prefix")
}

/// Returns the isolated per-instance prefix directory (`<instance_path>/prefix`).
pub fn instance_prefix_dir(instance_path: &Path) -> PathBuf {
    instance_path.join("prefix")
}

/// Probes a runtime directory or direct binary path to identify a valid GDK-Proton or WineGDK runtime.
pub fn probe_bedrock_runtime(
    path: &Path,
    source: BedrockRuntimeSource,
) -> Option<BedrockRuntime> {
    if !path.exists() {
        return None;
    }

    // Direct executable path (e.g., user picked `/path/to/proton` or `/path/to/bin/wine`)
    if path.is_file() {
        let fname = path.file_name()?.to_string_lossy();
        let kind = if fname == "proton" {
            BedrockRuntimeKind::Proton
        } else if fname == "wine" || fname == "wine64" {
            BedrockRuntimeKind::Wine
        } else {
            return None;
        };
        let root = path.parent().unwrap_or(path).to_path_buf();
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| fname.to_string());
        return Some(BedrockRuntime {
            version: name.clone(),
            name,
            path: root,
            executable: path.to_path_buf(),
            kind,
            source,
        });
    }

    // Directory probe: check for `proton`, `files/bin/wine`, or `bin/wine`
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "GDK Runtime".to_string());

    let proton_bin = path.join("proton");
    if proton_bin.is_file() {
        return Some(BedrockRuntime {
            version: name.clone(),
            name,
            path: path.to_path_buf(),
            executable: proton_bin,
            kind: BedrockRuntimeKind::Proton,
            source,
        });
    }

    for rel in ["bin/wine", "bin/wine64", "files/bin/wine", "files/bin/wine64"] {
        let wine_bin = path.join(rel);
        if wine_bin.is_file() {
            return Some(BedrockRuntime {
                version: name.clone(),
                name,
                path: path.to_path_buf(),
                executable: wine_bin,
                kind: BedrockRuntimeKind::Wine,
                source,
            });
        }
    }

    None
}

/// Scans Obelisk's managed Bedrock runtimes and common Linux Steam/Heroic/Lutris paths
/// for `GDK-Proton`, `WineGDK`, or `Xodus` runtimes.
pub fn find_bedrock_runtimes(bedrock_data_dir: &Path) -> Vec<BedrockRuntime> {
    let mut runtimes = Vec::new();

    // 1. Managed runtimes in `<bedrock_data_dir>/runtimes/`
    let managed_dir = runtimes_dir(bedrock_data_dir);
    if let Ok(entries) = fs::read_dir(&managed_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Some(rt) = probe_bedrock_runtime(&p, BedrockRuntimeSource::Managed) {
                    runtimes.push(rt);
                }
            }
        }
    }

    // 2. System / Steam / Heroic / Lutris compatibility tool directories
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        let search_dirs = [
            home_path.join(".steam/root/compatibilitytools.d"),
            home_path.join(".local/share/Steam/compatibilitytools.d"),
            home_path.join(".config/heroic/tools/proton"),
            home_path.join(".local/share/lutris/runners/wine"),
        ];

        for dir in search_dirs {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let lower = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if lower.contains("gdk") || lower.contains("xodus") || lower.contains("bedrock")
                    {
                        if let Some(rt) = probe_bedrock_runtime(&p, BedrockRuntimeSource::System) {
                            if !runtimes.iter().any(|r| r.executable == rt.executable) {
                                runtimes.push(rt);
                            }
                        }
                    }
                }
            }
        }
    }

    // Prefer managed GDK-Proton-xuser runtimes first, then other managed runtimes, then newest name descending
    runtimes.sort_by(|a, b| {
        let a_xuser = a.name.to_lowercase().contains("xuser");
        let b_xuser = b.name.to_lowercase().contains("xuser");
        let a_prio = matches!(a.source, BedrockRuntimeSource::Managed);
        let b_prio = matches!(b.source, BedrockRuntimeSource::Managed);
        b_xuser
            .cmp(&a_xuser)
            .then_with(|| b_prio.cmp(&a_prio))
            .then_with(|| b.name.cmp(&a.name))
    });

    runtimes
}

/// Resolves the runtime to use for a Bedrock launch, checking:
/// 1. Per-instance override
/// 2. Global config override
/// 3. Best discovered managed or system GDK-Proton / WineGDK runtime
pub fn resolve_bedrock_runtime(
    instance_override: Option<&Path>,
    global_override: Option<&Path>,
    bedrock_data_dir: &Path,
) -> Option<BedrockRuntime> {
    if let Some(p) = instance_override {
        if let Some(rt) = probe_bedrock_runtime(p, BedrockRuntimeSource::Custom) {
            return Some(rt);
        }
    }
    if let Some(p) = global_override {
        if let Some(rt) = probe_bedrock_runtime(p, BedrockRuntimeSource::Custom) {
            return Some(rt);
        }
    }
    find_bedrock_runtimes(bedrock_data_dir).into_iter().next()
}

/// Fetches the latest patched GDK-Proton-xuser release (with `combase.dll.RoOriginateErrorW` & XUser support),
/// falling back to Weather-OS/GDK-Proton if unavailable.
pub fn fetch_latest_gdk_proton_release() -> Result<GdkProtonRelease, String> {
    let http = client();
    let mut last_err = String::from("No GDK-Proton/WineGDK release repositories reachable.");

    // 1. Prefer GDK-Proton-xuser builds from Wyze3306/BedrockOnLinux (includes WineGDK + combase patches)
    let want_arm = cfg!(target_arch = "aarch64");
    if let Ok(resp) = http
        .get("https://api.github.com/repos/Wyze3306/BedrockOnLinux/releases?per_page=25")
        .header("User-Agent", "Obelisk-Launcher")
        .header("Accept", "application/vnd.github+json")
        .send()
    {
        if resp.status().is_success() {
            if let Ok(releases) = resp.json::<Vec<GithubRelease>>() {
                for rel in releases {
                    if let Some(asset) = rel.assets.into_iter().find(|a| {
                        let lower = a.name.to_lowercase();
                        let is_arm = lower.contains("arm64") || lower.contains("aarch64");
                        lower.starts_with("gdk-proton-xuser")
                            && (lower.ends_with(".tar.gz")
                                || lower.ends_with(".tar.xz")
                                || lower.ends_with(".tar.zst"))
                            && is_arm == want_arm
                    }) {
                        return Ok(GdkProtonRelease {
                            tag_name: rel.tag_name,
                            asset_name: asset.name,
                            download_url: asset.browser_download_url,
                            size: asset.size,
                        });
                    }
                }
            }
        }
    }

    // 2. Fallback to Weather-OS/GDK-Proton or xodus-gaming/wine
    let repos = [
        "https://api.github.com/repos/Weather-OS/GDK-Proton/releases/latest",
        "https://api.github.com/repos/xodus-gaming/wine/releases/latest",
    ];

    for url in repos {
        let resp = match http
            .get(url)
            .header("User-Agent", "Obelisk-Launcher")
            .header("Accept", "application/vnd.github+json")
            .send()
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Failed to query {}: {}", url, e);
                continue;
            }
        };

        if !resp.status().is_success() {
            last_err = format!("GitHub API {} returned {}", url, resp.status());
            continue;
        }

        let release: GithubRelease = match resp.json() {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Failed to parse GitHub release JSON: {}", e);
                continue;
            }
        };

        if let Some(asset) = release.assets.into_iter().find(|a| {
            let n = a.name.to_lowercase();
            n.ends_with(".tar.gz") || n.ends_with(".tar.xz") || n.ends_with(".tar.zst")
        }) {
            return Ok(GdkProtonRelease {
                tag_name: release.tag_name,
                asset_name: asset.name,
                download_url: asset.browser_download_url,
                size: asset.size,
            });
        }
    }

    Err(last_err)
}

/// Downloads and extracts a GDK-Proton / WineGDK release tarball into `<bedrock_data_dir>/runtimes/`.
pub fn download_and_install_runtime<F>(
    release: &GdkProtonRelease,
    bedrock_data_dir: &Path,
    mut progress_cb: F,
) -> Result<BedrockRuntime, String>
where
    F: FnMut(u64, u64, &str),
{
    let target_runtimes_dir = runtimes_dir(bedrock_data_dir);
    fs::create_dir_all(&target_runtimes_dir)
        .map_err(|e| format!("Failed to create Bedrock runtimes dir: {}", e))?;

    let archive_path = target_runtimes_dir.join(&release.asset_name);

    let mut resp = client()
        .get(&release.download_url)
        .header("User-Agent", "Obelisk-Launcher")
        .send()
        .map_err(|e| format!("Failed to download {}: {}", release.asset_name, e))?
        .error_for_status()
        .map_err(|e| format!("Download returned error status: {}", e))?;

    let total = resp.content_length().unwrap_or(release.size);
    let mut file = fs::File::create(&archive_path)
        .map_err(|e| format!("Failed to create archive file: {}", e))?;

    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 65536];
    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Error reading runtime download stream: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Error writing runtime archive: {}", e))?;
        downloaded += n as u64;
        progress_cb(downloaded, total, "Downloading GDK-Proton runtime...");
    }
    drop(file);

    progress_cb(total, total, "Extracting GDK-Proton runtime...");

    // Extract into a staging directory so we can cleanly identify the extracted root folder
    let staging_dir = target_runtimes_dir.join(format!(".staging-{}", release.tag_name));
    let _ = fs::remove_dir_all(&staging_dir);
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed to create staging dir: {}", e))?;

    let status = Command::new("tar")
        .arg("-xf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&staging_dir)
        .status()
        .map_err(|e| format!("Failed to run tar to extract runtime: {}", e))?;

    let _ = fs::remove_file(&archive_path);

    if !status.success() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(format!("tar extraction failed with exit status {}", status));
    }

    // If the tarball contained a single top-level directory, promote it; otherwise rename staging_dir
    let entries: Vec<PathBuf> = fs::read_dir(&staging_dir)
        .map_err(|e| format!("Failed to read extracted runtime dir: {}", e))?
        .flatten()
        .map(|e| e.path())
        .collect();

    let final_dir = if entries.len() == 1 && entries[0].is_dir() {
        let inner_name = entries[0]
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| release.tag_name.clone());
        let dest = target_runtimes_dir.join(inner_name);
        let _ = fs::remove_dir_all(&dest);
        fs::rename(&entries[0], &dest)
            .map_err(|e| format!("Failed to move extracted runtime: {}", e))?;
        let _ = fs::remove_dir_all(&staging_dir);
        dest
    } else {
        let dest = target_runtimes_dir.join(&release.tag_name);
        let _ = fs::remove_dir_all(&dest);
        fs::rename(&staging_dir, &dest)
            .map_err(|e| format!("Failed to finalize runtime directory: {}", e))?;
        dest
    };

    probe_bedrock_runtime(&final_dir, BedrockRuntimeSource::Managed).ok_or_else(|| {
        format!(
            "Extracted runtime at {:?} does not contain a valid `proton` or `bin/wine` executable.",
            final_dir
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_probe_proton_and_wine_runtimes() {
        let tmp = std::env::temp_dir().join(format!(
            "obelisk_bedrock_rt_test_{}",
            uuid::Uuid::new_v4()
        ));
        let proton_dir = tmp.join("GDK-Proton-Test");
        let wine_dir = tmp.join("WineGDK-Test");
        fs::create_dir_all(&proton_dir).unwrap();
        fs::create_dir_all(wine_dir.join("bin")).unwrap();
        fs::write(proton_dir.join("proton"), "#!/bin/sh\n").unwrap();
        fs::write(wine_dir.join("bin/wine"), "#!/bin/sh\n").unwrap();

        let p_rt = probe_bedrock_runtime(&proton_dir, BedrockRuntimeSource::Managed).unwrap();
        assert_eq!(p_rt.kind, BedrockRuntimeKind::Proton);
        assert_eq!(p_rt.executable, proton_dir.join("proton"));

        let w_rt = probe_bedrock_runtime(&wine_dir, BedrockRuntimeSource::System).unwrap();
        assert_eq!(w_rt.kind, BedrockRuntimeKind::Wine);
        assert_eq!(w_rt.executable, wine_dir.join("bin/wine"));

        // Resolution prefers instance override over global override
        let resolved = resolve_bedrock_runtime(Some(&wine_dir), Some(&proton_dir), &tmp).unwrap();
        assert_eq!(resolved.kind, BedrockRuntimeKind::Wine);
        assert_eq!(resolved.source, BedrockRuntimeSource::Custom);

        let _ = fs::remove_dir_all(&tmp);
    }
}
