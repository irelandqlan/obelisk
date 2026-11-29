use crate::backend::core::http::client;
use crate::backend::instance::bedrock_launcher::{find_bedrock_executable, shared_version_dir};
use crate::backend::instance::manager::BedrockChannel;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Microsoft Store Product IDs for Minecraft for Windows (GDK).
pub const BEDROCK_STABLE_PRODUCT_ID: &str = "9NBLGGH2JHXJ";
pub const BEDROCK_PREVIEW_PRODUCT_ID: &str = "9P5X4QVLC2XR";

/// Live community GDK links index (official Microsoft Xbox CDN `.msixvc` URLs).
pub const GDK_LINKS_URL: &str =
    "https://raw.githubusercontent.com/MinecraftBedrockArchiver/GdkLinks/master/urls.json";

/// Pinned prebuilt `xodus-cli` asset published in BedrockOnLinux GitHub releases.
const XODUS_PREBUILT_REPO: &str = "Wyze3306/BedrockOnLinux";
const XODUS_ASSET_PREFIX: &str = "xodus-cli-";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BedrockGdkVersion {
    pub version: String,
    pub channel: BedrockChannel,
    pub download_urls: Vec<String>,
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

fn parse_version_tuple(v: &str) -> Vec<u32> {
    v.split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect()
}

/// Fetches available Windows GDK Bedrock versions from `MinecraftBedrockArchiver/GdkLinks`.
pub fn fetch_bedrock_gdk_versions(
    channel: BedrockChannel,
) -> Result<Vec<BedrockGdkVersion>, String> {
    let resp = client()
        .get(GDK_LINKS_URL)
        .header("User-Agent", "Obelisk-Launcher")
        .send()
        .map_err(|e| format!("Failed to fetch Bedrock GDK version list: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Bedrock GDK version DB returned HTTP {}",
            resp.status()
        ));
    }

    let raw: HashMap<String, HashMap<String, Vec<String>>> = resp
        .json()
        .map_err(|e| format!("Failed to parse Bedrock GDK version JSON: {}", e))?;

    let target_key = match channel {
        BedrockChannel::Stable => "release",
        BedrockChannel::Preview => "preview",
    };

    let mut versions: Vec<BedrockGdkVersion> = raw
        .get(target_key)
        .map(|map| {
            map.iter()
                .map(|(ver, urls)| BedrockGdkVersion {
                    version: ver.clone(),
                    channel,
                    download_urls: urls.clone(),
                })
                .collect()
        })
        .unwrap_or_default();

    // Sort newest version first (semver/numeric tuple descending)
    versions.sort_by(|a, b| parse_version_tuple(&b.version).cmp(&parse_version_tuple(&a.version)));
    Ok(versions)
}

/// Lists all locally installed Bedrock GDK versions in `<bedrock_data_dir>/versions/`.
pub fn list_installed_bedrock_versions(
    bedrock_data_dir: &Path,
) -> Vec<(BedrockChannel, String, PathBuf)> {
    let versions_dir = bedrock_data_dir.join("versions");
    let mut results = Vec::new();

    if let Ok(entries) = fs::read_dir(&versions_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || find_bedrock_executable(&path).is_none() {
                continue;
            }
            let folder = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(ver) = folder.strip_prefix("preview-") {
                results.push((BedrockChannel::Preview, ver.to_string(), path));
            } else if let Some(ver) = folder.strip_prefix("stable-") {
                results.push((BedrockChannel::Stable, ver.to_string(), path));
            } else {
                results.push((BedrockChannel::Stable, folder, path));
            }
        }
    }

    results.sort_by(|a, b| parse_version_tuple(&b.1).cmp(&parse_version_tuple(&a.1)));
    results
}

/// Imports an already-extracted local Windows Bedrock GDK directory (containing `Minecraft.Windows.exe`)
/// into Obelisk's shared Bedrock version cache via symlink (fast, zero extra disk space).
pub fn import_local_gdk_folder(
    source_dir: &Path,
    bedrock_data_dir: &Path,
    channel: BedrockChannel,
    version: &str,
) -> Result<PathBuf, String> {
    if find_bedrock_executable(source_dir).is_none() {
        return Err(format!(
            "No Minecraft.Windows.exe found in {:?} (or its Content/ subfolder).",
            source_dir
        ));
    }

    let dest = shared_version_dir(bedrock_data_dir, channel, version);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create Bedrock versions dir: {}", e))?;
    }

    if dest.symlink_metadata().is_ok() {
        if dest.is_symlink() {
            let _ = fs::remove_file(&dest);
        } else {
            return Err(format!(
                "Target Bedrock version directory {:?} already exists.",
                dest
            ));
        }
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(source_dir, &dest).map_err(|e| {
        format!(
            "Failed to link local Bedrock GDK folder {:?} -> {:?}: {}",
            source_dir, dest, e
        )
    })?;

    Ok(dest)
}

/// Directory where Obelisk stores Xodus credentials/keyring cleanly isolated from host `$HOME`.
pub fn xodus_home_dir(bedrock_data_dir: &Path) -> PathBuf {
    bedrock_data_dir.join("xodus_home")
}

/// Returns true if an Xodus keyring/session exists in `<bedrock_data_dir>/xodus_home`.
pub fn is_xodus_signed_in(bedrock_data_dir: &Path) -> bool {
    let home = xodus_home_dir(bedrock_data_dir);
    let candidates = [
        home.join(".local/share/xodus/keyring.json"),
        home.join(".config/xodus/keyring.json"),
        home.join("xodus/keyring.json"),
    ];
    candidates.into_iter().any(|p| p.is_file() && fs::metadata(&p).map(|m| m.len() > 2).unwrap_or(false))
}

/// Checks that an ELF binary matches the current host CPU architecture (`x86_64` vs `aarch64`).
fn is_matching_host_elf_arch(path: &Path) -> bool {
    let mut header = [0u8; 20];
    if let Ok(mut f) = fs::File::open(path) {
        if f.read_exact(&mut header).is_ok() && &header[0..4] == b"\x7fELF" {
            let e_machine = u16::from_le_bytes([header[18], header[19]]);
            if cfg!(target_arch = "x86_64") {
                return e_machine == 0x3E; // EM_X86_64
            } else if cfg!(target_arch = "aarch64") {
                return e_machine == 0xB7; // EM_AARCH64
            }
        }
    }
    true
}

/// Locates `xodus-cli` either in `<bedrock_data_dir>/tools/xodus-cli` or on `$PATH`.
/// Automatically removes a managed binary if its ELF architecture doesn't match the host.
pub fn find_xodus_cli(bedrock_data_dir: &Path) -> Option<PathBuf> {
    let managed = bedrock_data_dir.join("tools").join("xodus-cli");
    if managed.is_file() {
        if is_matching_host_elf_arch(&managed) {
            return Some(managed);
        } else {
            let _ = fs::remove_file(&managed);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("xodus-cli");
            if cand.is_file() && is_matching_host_elf_arch(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

/// Ensures `xodus-cli` is installed in `<bedrock_data_dir>/tools/xodus-cli`,
/// downloading the prebuilt Linux archive from GitHub Releases if not present.
pub fn ensure_xodus_cli<F>(bedrock_data_dir: &Path, mut progress_cb: F) -> Result<PathBuf, String>
where
    F: FnMut(String, f32),
{
    if let Some(existing) = find_xodus_cli(bedrock_data_dir) {
        return Ok(existing);
    }

    progress_cb("Looking up Xodus CLI release...".to_string(), 0.05);
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=20",
        XODUS_PREBUILT_REPO
    );
    let resp = client()
        .get(&url)
        .header("User-Agent", "Obelisk-Launcher")
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("Failed to query GitHub releases for xodus-cli: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub releases API returned HTTP {} while looking up xodus-cli",
            resp.status()
        ));
    }

    let releases: Vec<GithubRelease> = resp
        .json()
        .map_err(|e| format!("Failed to parse GitHub releases JSON: {}", e))?;

    let want_aarch64 = cfg!(target_arch = "aarch64");
    let mut found_asset: Option<(String, GithubAsset)> = None;
    for rel in releases {
        if let Some(asset) = rel.assets.into_iter().find(|a| {
            let lower = a.name.to_lowercase();
            let is_arm = lower.contains("aarch64") || lower.contains("arm64");
            lower.starts_with(XODUS_ASSET_PREFIX)
                && lower.ends_with(".tar.gz")
                && is_arm == want_aarch64
        }) {
            found_asset = Some((rel.tag_name, asset));
            break;
        }
    }

    let (_tag, asset) = found_asset.ok_or_else(|| {
        "Could not find a prebuilt xodus-cli-*.tar.gz release asset on GitHub.".to_string()
    })?;

    let tools_dir = bedrock_data_dir.join("tools");
    fs::create_dir_all(&tools_dir)
        .map_err(|e| format!("Failed to create Bedrock tools dir: {}", e))?;

    let archive_path = tools_dir.join(&asset.name);
    progress_cb(format!("Downloading {}...", asset.name), 0.1);

    let mut dl_resp = client()
        .get(&asset.browser_download_url)
        .header("User-Agent", "Obelisk-Launcher")
        .send()
        .map_err(|e| format!("Failed to download {}: {}", asset.name, e))?
        .error_for_status()
        .map_err(|e| format!("xodus-cli download failed: {}", e))?;

    let total = dl_resp.content_length().unwrap_or(asset.size);
    let mut file = fs::File::create(&archive_path)
        .map_err(|e| format!("Failed to create xodus archive: {}", e))?;
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 32768];
    loop {
        let n = dl_resp
            .read(&mut buf)
            .map_err(|e| format!("Error reading xodus download: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Error writing xodus archive: {}", e))?;
        downloaded += n as u64;
        if total > 0 {
            progress_cb(
                format!("Downloading {}...", asset.name),
                0.1 + 0.7 * (downloaded as f32 / total as f32),
            );
        }
    }
    drop(file);

    progress_cb("Extracting xodus-cli...".to_string(), 0.85);
    let staging = tools_dir.join(".xodus-staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| format!("Failed to create xodus staging dir: {}", e))?;

    let status = Command::new("tar")
        .arg("-xf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&staging)
        .status()
        .map_err(|e| format!("Failed to run tar for xodus-cli: {}", e))?;
    let _ = fs::remove_file(&archive_path);

    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("tar extraction for xodus-cli failed ({})", status));
    }

    // Locate `xodus-cli` binary anywhere inside the extracted archive
    let mut extracted_bin: Option<PathBuf> = None;
    for entry in walkdir::WalkDir::new(&staging).into_iter().flatten() {
        if entry.file_type().is_file()
            && entry.file_name().to_string_lossy() == "xodus-cli"
        {
            extracted_bin = Some(entry.path().to_path_buf());
            break;
        }
    }

    let bin_src = extracted_bin.ok_or_else(|| {
        let _ = fs::remove_dir_all(&staging);
        "Extracted xodus archive did not contain an `xodus-cli` binary.".to_string()
    })?;

    let final_bin = tools_dir.join("xodus-cli");
    let _ = fs::remove_file(&final_bin);
    fs::copy(&bin_src, &final_bin)
        .map_err(|e| format!("Failed to install xodus-cli binary: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(&final_bin) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = fs::set_permissions(&final_bin, perms);
        }
    }

    let _ = fs::remove_dir_all(&staging);
    progress_cb("xodus-cli ready.".to_string(), 1.0);
    Ok(final_bin)
}

/// Runs `xodus-cli login` so the user can interactively sign in with the Microsoft account
/// that owns Minecraft for Windows (creates the Xodus device/license keyring).
pub fn run_xodus_login(bedrock_data_dir: &Path, xodus_bin: &Path) -> Result<(), String> {
    let xhome = xodus_home_dir(bedrock_data_dir);
    fs::create_dir_all(&xhome)
        .map_err(|e| format!("Failed to create xodus home dir: {}", e))?;

    let output = Command::new(xodus_bin)
        .arg("login")
        .env("HOME", &xhome)
        .env("XDG_DATA_HOME", xhome.join(".local/share"))
        .env("XDG_CONFIG_HOME", xhome.join(".config"))
        .output()
        .map_err(|e| format!("Failed to start xodus-cli login: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "Microsoft Store sign-in via xodus-cli failed: {} {}",
            stderr.trim(),
            stdout.trim()
        ));
    }

    Ok(())
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for nc in chars.by_ref() {
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == ' ' {
            out.push(c);
        }
    }
    out
}

fn parse_size_unit_bytes(val: f64, unit: &str) -> Option<f64> {
    let mult = match unit.to_ascii_lowercase().as_str() {
        "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(val * mult)
}

/// Extracts fractional progress `0.0..=1.0` from indicatif lines like `512.3 MiB / 2.32 GiB` or `42%`.
fn parse_xodus_progress(line: &str) -> Option<f32> {
    // 1. Check for `X unit / Y unit`
    if let Some((left, right)) = line.split_once('/') {
        let l_tokens: Vec<&str> = left.split_whitespace().collect();
        let r_tokens: Vec<&str> = right.split_whitespace().collect();
        if l_tokens.len() >= 2 && r_tokens.len() >= 2 {
            if let (Ok(lv), Ok(rv)) = (
                l_tokens[l_tokens.len() - 2].parse::<f64>(),
                r_tokens[0].parse::<f64>(),
            ) {
                if let (Some(lb), Some(rb)) = (
                    parse_size_unit_bytes(lv, l_tokens[l_tokens.len() - 1]),
                    parse_size_unit_bytes(rv, r_tokens[1].trim_end_matches(|c: char| !c.is_alphabetic())),
                ) {
                    if rb > 0.0 {
                        return Some((lb / rb).clamp(0.0, 1.0) as f32);
                    }
                }
            }
        }
    }
    // 2. Check for `NN%`
    for token in line.split_whitespace() {
        if let Some(num_str) = token.strip_suffix('%') {
            if let Ok(pct) = num_str.parse::<f32>() {
                return Some((pct / 100.0).clamp(0.0, 1.0));
            }
        }
    }
    None
}

fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Downloads and unpacks a Windows Bedrock GDK build via `xodus-cli streaming <source> <dest>`.
/// Uses a PTY (`script -qefc`) so `indicatif` emits live progress bars.
pub fn download_bedrock_via_xodus<F>(
    bedrock_data_dir: &Path,
    xodus_bin: &Path,
    channel: BedrockChannel,
    version: &str,
    mut progress_cb: F,
) -> Result<PathBuf, String>
where
    F: FnMut(String, f32),
{
    let dest = shared_version_dir(bedrock_data_dir, channel, version);
    fs::create_dir_all(&dest)
        .map_err(|e| format!("Failed to create Bedrock version directory: {}", e))?;

    // Determine source: if a specific version was requested, look up its CDN URL(s) in GdkLinks;
    // otherwise use the Microsoft Store Product ID for `latest`.
    let mut sources: Vec<String> = Vec::new();
    if !version.eq_ignore_ascii_case("latest") {
        if let Ok(catalog) = fetch_bedrock_gdk_versions(channel) {
            if let Some(found) = catalog.into_iter().find(|v| v.version == version) {
                sources.extend(found.download_urls);
            }
        }
    }
    if sources.is_empty() {
        let product_id = match channel {
            BedrockChannel::Stable => BEDROCK_STABLE_PRODUCT_ID,
            BedrockChannel::Preview => BEDROCK_PREVIEW_PRODUCT_ID,
        };
        sources.push(product_id.to_string());
    }

    let xhome = xodus_home_dir(bedrock_data_dir);
    fs::create_dir_all(&xhome).ok();

    let mut last_err = String::from("No download sources succeeded.");
    for source in sources {
        progress_cb(
            format!("Streaming Bedrock {} ({}) via Xodus...", version, channel),
            0.02,
        );

        let shell_cmd = format!(
            "{} streaming {} {}",
            shell_escape(&xodus_bin.to_string_lossy()),
            shell_escape(&source),
            shell_escape(&dest.to_string_lossy()),
        );

        // Prefer `script` PTY wrapper so indicatif renders real-time progress bars; fall back to direct spawn.
        let mut child = Command::new("script")
            .arg("-qefc")
            .arg(&shell_cmd)
            .arg("/dev/null")
            .env("TERM", "xterm-256color")
            .env("COLUMNS", "120")
            .env("HOME", &xhome)
            .env("XDG_DATA_HOME", xhome.join(".local/share"))
            .env("XDG_CONFIG_HOME", xhome.join(".config"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .or_else(|_| {
                Command::new(xodus_bin)
                    .arg("streaming")
                    .arg(&source)
                    .arg(&dest)
                    .env("HOME", &xhome)
                    .env("XDG_DATA_HOME", xhome.join(".local/share"))
                    .env("XDG_CONFIG_HOME", xhome.join(".config"))
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
            })
            .map_err(|e| format!("Failed to start xodus-cli streaming: {}", e))?;

        let mut tail_lines: Vec<String> = Vec::new();
        let mut last_progress: f32 = 0.02;
        if let Some(mut stdout) = child.stdout.take() {
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(pos) = pending.find(['\r', '\n']) {
                    let raw_line: String = pending.drain(..=pos).collect();
                    let cleaned = strip_ansi(&raw_line).trim().to_string();
                    if !cleaned.is_empty() {
                        if let Some(p) = parse_xodus_progress(&cleaned) {
                            last_progress = p;
                        }
                        progress_cb(cleaned.clone(), last_progress);
                        if tail_lines.len() >= 25 {
                            tail_lines.remove(0);
                        }
                        tail_lines.push(cleaned);
                    }
                }
            }
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("Error waiting for xodus-cli streaming: {}", e))?;

        let stderr_str = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if output.status.success() && find_bedrock_executable(&dest).is_some() {
            progress_cb("Bedrock GDK download complete.".to_string(), 1.0);
            return Ok(dest);
        }

        let combined = format!("{} {}", tail_lines.join(" | "), stderr_str);
        if combined.to_lowercase().contains("not owned")
            || combined.to_lowercase().contains("not entitled")
            || combined.to_lowercase().contains("package was not found")
        {
            return Err(
                "Microsoft Store reported this account does not own Minecraft for Windows (Bedrock)."
                    .to_string(),
            );
        }

        last_err = if !stderr_str.is_empty() {
            stderr_str
        } else if let Some(last) = tail_lines.last() {
            last.clone()
        } else {
            format!("xodus-cli exited with {} without installing Minecraft.Windows.exe", output.status)
        };
    }

    Err(format!("Failed to download Bedrock GDK: {}", last_err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_import_and_list_local_gdk_folder() {
        let tmp = std::env::temp_dir().join(format!(
            "obelisk_bedrock_dl_test_{}",
            uuid::Uuid::new_v4()
        ));
        let src = tmp.join("extracted_gdk");
        let data_dir = tmp.join("bedrock_data");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("Minecraft.Windows.exe"), b"MZ").unwrap();

        let imported =
            import_local_gdk_folder(&src, &data_dir, BedrockChannel::Stable, "1.21.120").unwrap();
        assert!(find_bedrock_executable(&imported).is_some());

        let installed = list_installed_bedrock_versions(&data_dir);
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].0, BedrockChannel::Stable);
        assert_eq!(installed[0].1, "1.21.120");

        let _ = fs::remove_dir_all(&tmp);
    }
}
