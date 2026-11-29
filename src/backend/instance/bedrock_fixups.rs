use crate::backend::runtime::bedrock::BedrockRuntime;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CACERT_URL: &str = "https://curl.se/ca/cacert.pem";
const GDK_DEPS_LIBHTTPCLIENT_URL: &str =
    "https://github.com/minecraft-linux/mcpelauncher-gdk-dependencies/releases/download/v0.0.0/libHttpClient.GDK.dll";
const GDK_DEPS_LIBHTTPCLIENT_SHA256: &str =
    "718f0c6842c8e35d7cac5c18ec025404c83be03ec035f0d3904e70d6508b9e24";

const OPENSSL_XCURL_REV: &str = "504bb166e4e7";
const OPENSSL_XCURL_ASSET: &str = "openssl-xcurl-set-504bb166e4e7.tar.gz";
const OPENSSL_XCURL_ARCHIVE_SHA256: &str =
    "504bb166e4e737ad81c3ac8e7a917740b28478f69acd89e538c3bf921c29523f";
const BEDROCK_ON_LINUX_RELEASES_API: &str =
    "https://api.github.com/repos/Wyze3306/BedrockOnLinux/releases";

const HBUI_GATE_MARKS: [&str; 4] = [
    "isSignedInPlatformNetwork",
    "isLoggedInWithMicrosoftAccount",
    "\"not-signed-in\"",
    "\"msa-guest-playstation\"",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchStatus {
    Applied,
    AlreadyPatched,
    PatternMissing,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn file_matches_sha256(path: &Path, expected_hex: &str) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    sha256_hex(&bytes).eq_ignore_ascii_case(expected_hex.trim())
}

fn same_file_sha256(a: &Path, b: &Path) -> bool {
    let (Ok(ab), Ok(bb)) = (fs::read(a), fs::read(b)) else {
        return false;
    };
    sha256_hex(&ab) == sha256_hex(&bb)
}

fn backup_once(path: &Path) {
    let mut os = path.as_os_str().to_os_string();
    os.push(".obelisk-orig");
    let backup = PathBuf::from(os);
    if backup.symlink_metadata().is_ok() {
        return;
    }
    if let Ok(meta) = path.symlink_metadata() {
        if meta.file_type().is_file() {
            let _ = fs::copy(path, &backup);
        }
    }
}

fn copy_file_replacing(src: &Path, dst: &Path) -> Result<(), String> {
    if same_file_sha256(src, dst) {
        return Ok(());
    }
    if dst.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = fs::remove_file(dst);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {:?}: {}", parent, e))?;
    }
    fs::copy(src, dst).map_err(|e| format!("Failed to copy {:?} -> {:?}: {}", src, dst, e))?;
    Ok(())
}

fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = crate::backend::core::http::client()
        .get(url)
        .send()
        .map_err(|e| format!("GET {} failed: {}", url, e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GET {} returned HTTP {}", url, status));
    }
    resp.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| format!("Failed reading body from {}: {}", url, e))
}

fn ensure_cacert(cache_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("Failed to create cache dir {:?}: {}", cache_dir, e))?;
    let cached = cache_dir.join("cacert.pem");
    if cached.is_file() && fs::metadata(&cached).is_ok_and(|m| m.len() > 1024) {
        return Ok(cached);
    }

    match download_bytes(CACERT_URL) {
        Ok(bytes) if bytes.len() > 1024 => {
            fs::write(&cached, &bytes)
                .map_err(|e| format!("Failed to save cacert.pem: {}", e))?;
            return Ok(cached);
        }
        Ok(_) => {}
        Err(download_err) => {
            for sys_ca in [
                "/etc/ssl/certs/ca-bundle.crt",
                "/etc/pki/tls/certs/ca-bundle.crt",
                "/etc/ssl/certs/ca-certificates.crt",
            ] {
                let p = Path::new(sys_ca);
                if p.is_file() && fs::copy(p, &cached).is_ok() {
                    return Ok(cached);
                }
            }
            return Err(format!("Failed to obtain CA bundle: {}", download_err));
        }
    }

    Err("Downloaded cacert.pem was unexpectedly small".to_string())
}

fn install_ca_bundles(game_dir: &Path, cacert_path: &Path) -> Result<(), String> {
    let mut targets = vec![
        game_dir.join("etc/ssl/certs/ca-bundle.crt"),
        game_dir.join("cacert.pem"),
    ];
    if let Some(parent) = game_dir.parent() {
        targets.push(parent.join("etc/ssl/certs/ca-bundle.crt"));
    }
    for dst in targets {
        copy_file_replacing(cacert_path, &dst)?;
    }
    Ok(())
}

/// Patches the 6-byte `ja rel32` console check in `libHttpClient.GDK.dll` so XCurl is always used.
/// Signature: `add eax,-2; mov edx,4; lea rcx,[rip+disp32]; cmp eax,6; ja rel32`
pub fn patch_libhttpclient_xcurl_gate_bytes(data: &mut [u8]) -> PatchStatus {
    const PREFIX: [u8; 8] = [0x83, 0xc0, 0xfe, 0xba, 0x04, 0x00, 0x00, 0x00];
    const MID: [u8; 3] = [0x48, 0x8d, 0x0d];
    const CMP: [u8; 3] = [0x83, 0xf8, 0x06];
    const TOTAL_LEN: usize = 24;

    if data.len() < TOTAL_LEN {
        return PatchStatus::PatternMissing;
    }

    for i in 0..=data.len() - TOTAL_LEN {
        if data[i..i + 8] == PREFIX
            && data[i + 8..i + 11] == MID
            && data[i + 15..i + 18] == CMP
        {
            let ja_slice = &mut data[i + 18..i + 24];
            if ja_slice == [0x90; 6] {
                return PatchStatus::AlreadyPatched;
            }
            if ja_slice[0] == 0x0f && ja_slice[1] == 0x87 {
                ja_slice.copy_from_slice(&[0x90; 6]);
                return PatchStatus::Applied;
            }
        }
    }

    PatchStatus::PatternMissing
}

fn ensure_libhttpclient_gdk(game_dir: &Path, cache_dir: &Path) -> Result<(), String> {
    let cached = cache_dir.join("gdkdeps-libHttpClient.GDK.dll");
    if !file_matches_sha256(&cached, GDK_DEPS_LIBHTTPCLIENT_SHA256) {
        let _ = fs::remove_file(&cached);
        let bytes = download_bytes(GDK_DEPS_LIBHTTPCLIENT_URL)?;
        if !sha256_hex(&bytes).eq_ignore_ascii_case(GDK_DEPS_LIBHTTPCLIENT_SHA256) {
            return Err(
                "libHttpClient.GDK.dll SHA-256 verification failed; refusing to install."
                    .to_string(),
            );
        }
        fs::write(&cached, &bytes)
            .map_err(|e| format!("Failed caching libHttpClient.GDK.dll: {}", e))?;
    }

    let dst = game_dir.join("libHttpClient.GDK.dll");
    backup_once(&dst);

    let mut dll_bytes =
        fs::read(&cached).map_err(|e| format!("Failed reading cached libHttpClient.GDK.dll: {}", e))?;
    let _ = patch_libhttpclient_xcurl_gate_bytes(&mut dll_bytes);

    let needs_write = match fs::read(&dst) {
        Ok(cur) => sha256_hex(&cur) != sha256_hex(&dll_bytes),
        Err(_) => true,
    };
    if needs_write {
        if dst.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = fs::remove_file(&dst);
        }
        fs::write(&dst, &dll_bytes)
            .map_err(|e| format!("Failed installing {:?}: {}", dst, e))?;
    }

    Ok(())
}

fn find_openssl_xcurl_download_url() -> Result<String, String> {
    let client = crate::backend::core::http::client();
    for page in 1..=5 {
        let url = format!("{}?per_page=100&page={}", BEDROCK_ON_LINUX_RELEASES_API, page);
        let resp = client
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .map_err(|e| format!("GitHub releases query failed: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("GitHub releases HTTP {}", resp.status()));
        }
        let releases: serde_json::Value = resp
            .json()
            .map_err(|e| format!("Failed parsing GitHub releases JSON: {}", e))?;
        let Some(arr) = releases.as_array() else {
            break;
        };
        if arr.is_empty() {
            break;
        }
        for rel in arr {
            if let Some(assets) = rel.get("assets").and_then(|a| a.as_array()) {
                for asset in assets {
                    if asset.get("name").and_then(|n| n.as_str()) == Some(OPENSSL_XCURL_ASSET) {
                        if let Some(dl_url) =
                            asset.get("browser_download_url").and_then(|u| u.as_str())
                        {
                            return Ok(dl_url.to_string());
                        }
                    }
                }
            }
        }
    }

    Err(format!(
        "Could not locate {} on Wyze3306/BedrockOnLinux releases.",
        OPENSSL_XCURL_ASSET
    ))
}

fn ensure_openssl_xcurl_set(cache_dir: &Path) -> Result<PathBuf, String> {
    let set_dir = cache_dir.join("openssl-xcurl-set");
    let marker = set_dir.join(".rev");
    let ready = set_dir.join("libcurl-4.dll").is_file()
        && set_dir.join("xcurl-cashim.dll").is_file()
        && fs::read_to_string(&marker)
            .map(|s| s.trim() == OPENSSL_XCURL_REV)
            .unwrap_or(false);
    if ready {
        return Ok(set_dir);
    }

    let archive_path = cache_dir.join(OPENSSL_XCURL_ASSET);
    if !file_matches_sha256(&archive_path, OPENSSL_XCURL_ARCHIVE_SHA256) {
        let _ = fs::remove_file(&archive_path);
        let dl_url = find_openssl_xcurl_download_url()?;
        let bytes = download_bytes(&dl_url)?;
        if !sha256_hex(&bytes).eq_ignore_ascii_case(OPENSSL_XCURL_ARCHIVE_SHA256) {
            return Err(format!(
                "{} SHA-256 verification failed; refusing to extract.",
                OPENSSL_XCURL_ASSET
            ));
        }
        fs::write(&archive_path, &bytes)
            .map_err(|e| format!("Failed caching {}: {}", OPENSSL_XCURL_ASSET, e))?;
    }

    let tmp_extract = cache_dir.join(format!("openssl-xcurl-tmp-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&tmp_extract)
        .map_err(|e| format!("Failed creating temp extract dir: {}", e))?;

    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&tmp_extract)
        .status()
        .map_err(|e| format!("Failed executing tar for {}: {}", OPENSSL_XCURL_ASSET, e))?;
    if !status.success() {
        let _ = fs::remove_dir_all(&tmp_extract);
        return Err(format!(
            "tar extraction failed for {} with status {}",
            OPENSSL_XCURL_ASSET, status
        ));
    }

    fs::create_dir_all(&set_dir)
        .map_err(|e| format!("Failed creating {:?}: {}", set_dir, e))?;

    for entry in walkdir::WalkDir::new(&tmp_extract)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file() {
            let name = entry.file_name().to_string_lossy();
            if name.ends_with(".dll") {
                let dst = set_dir.join(entry.file_name());
                let _ = fs::copy(entry.path(), &dst);
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp_extract);

    if !set_dir.join("libcurl-4.dll").is_file() || !set_dir.join("xcurl-cashim.dll").is_file() {
        return Err(
            "Extracted OpenSSL XCurl archive is missing libcurl-4.dll or xcurl-cashim.dll."
                .to_string(),
        );
    }

    fs::write(&marker, OPENSSL_XCURL_REV)
        .map_err(|e| format!("Failed writing .rev marker: {}", e))?;

    Ok(set_dir)
}

fn install_openssl_xcurl(game_dir: &Path, cache_dir: &Path) -> Result<(), String> {
    let set_dir = ensure_openssl_xcurl_set(cache_dir)?;
    let libcurl = set_dir.join("libcurl-4.dll");
    let shim = set_dir.join("xcurl-cashim.dll");

    for nm in ["XCurl.dll", "Xcurl.dll"] {
        let dst = game_dir.join(nm);
        backup_once(&dst);
    }

    let entries = fs::read_dir(&set_dir)
        .map_err(|e| format!("Failed reading {:?}: {}", set_dir, e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".dll")
            || name == "cryptbase.dll"
            || name == "xcurl-cashim.dll"
            || name.ends_with(".bak")
            || name.ends_with(".fwd-bak")
            || name.ends_with(".1export-bak")
        {
            continue;
        }
        copy_file_replacing(&path, &game_dir.join(&name))?;
    }

    copy_file_replacing(&libcurl, &game_dir.join("xcurl_real.dll"))?;
    for nm in ["XCurl.dll", "Xcurl.dll"] {
        copy_file_replacing(&shim, &game_dir.join(nm))?;
    }

    Ok(())
}

fn install_cryptbase(
    cache_dir: &Path,
    runtime: &BedrockRuntime,
    wine_pfx: &Path,
) -> Result<(), String> {
    let sys32 = wine_pfx.join("drive_c/windows/system32");
    if !sys32.is_dir() {
        return Ok(());
    }

    let set_cryptbase = cache_dir.join("openssl-xcurl-set/cryptbase.dll");
    let runtime_cryptbase = runtime.path.join("files/lib/wine/x86_64-windows/cryptbase.dll");
    let src = if set_cryptbase.is_file() {
        set_cryptbase
    } else if runtime_cryptbase.is_file() {
        runtime_cryptbase
    } else {
        return Err("No cryptbase.dll source found in OpenSSL XCurl set or GDK-Proton runtime."
            .to_string());
    };

    let dst = sys32.join("cryptbase.dll");
    if same_file_sha256(&src, &dst) {
        return Ok(());
    }

    backup_once(&dst);
    copy_file_replacing(&src, &dst)?;
    Ok(())
}

/// Applies the OreUI not-logged-in gate patch inside `index-*.js`.
pub fn patch_hbui_gate_str(data: &str) -> (String, PatchStatus) {
    let Ok(gate_re) = Regex::new(r"function\s+\w+\(\)\{return(?:\(0,\w+\.useFacetMap\)|\s[\w$]+)\(")
    else {
        return (data.to_string(), PatchStatus::PatternMissing);
    };
    let Ok(sel_re) = Regex::new(r"^\(?\([\w$,\s]*\)=>\{") else {
        return (data.to_string(), PatchStatus::PatternMissing);
    };

    for m in gate_re.find_iter(data) {
        let rest = &data[m.end()..];
        let stop = rest.find("}function ").unwrap_or_else(|| rest.len().min(2000));
        let body = &rest[..stop];
        if !HBUI_GATE_MARKS.iter().all(|mark| body.contains(mark)) {
            continue;
        }
        let Some(sel) = sel_re.find(rest) else {
            continue;
        };
        let insert_pos = m.end() + sel.end();
        if data[insert_pos..].starts_with(r#"return"";"#) {
            return (data.to_string(), PatchStatus::AlreadyPatched);
        }
        let mut out = String::with_capacity(data.len() + 10);
        out.push_str(&data[..insert_pos]);
        out.push_str(r#"return"";"#);
        out.push_str(&data[insert_pos..]);
        return (out, PatchStatus::Applied);
    }

    (data.to_string(), PatchStatus::PatternMissing)
}

/// Removes the dead in-game Sign-in link from the OreUI warning panel.
pub fn patch_hbui_link_str(data: &str) -> (String, PatchStatus) {
    let Ok(done_re) = Regex::new(r"_NotLoggedInWarning_OreUI`\)\}\)?,\[[^\]]*\]\);return null;")
    else {
        return (data.to_string(), PatchStatus::PatternMissing);
    };
    if done_re.is_match(data) {
        return (data.to_string(), PatchStatus::AlreadyPatched);
    }

    let Ok(link_re) =
        Regex::new(r"(_NotLoggedInWarning_OreUI`\)\}\)?,\[[^\]]*\]\);)(return \w+\.createElement\(\w+,)")
    else {
        return (data.to_string(), PatchStatus::PatternMissing);
    };
    if !link_re.is_match(data) {
        return (data.to_string(), PatchStatus::PatternMissing);
    }

    let replaced = link_re.replace(data, "${1}return null;${2}").into_owned();
    (replaced, PatchStatus::Applied)
}

fn patch_hbui_bundles(game_dir: &Path) -> Result<(), String> {
    let hbui_dir = game_dir.join("data/gui/dist/hbui");
    if !hbui_dir.is_dir() {
        return Ok(());
    }

    let entries = fs::read_dir(&hbui_dir)
        .map_err(|e| format!("Failed reading {:?}: {}", hbui_dir, e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("index-") && name.ends_with(".js") && path.is_file()) {
            continue;
        }
        let Ok(orig) = fs::read_to_string(&path) else {
            continue;
        };
        let (after_gate, _) = patch_hbui_gate_str(&orig);
        let (after_link, _) = patch_hbui_link_str(&after_gate);
        if after_link != orig {
            backup_once(&path);
            fs::write(&path, after_link)
                .map_err(|e| format!("Failed writing patched HBUI {:?}: {}", path, e))?;
        }
    }

    Ok(())
}

/// Applies online networking and UI compatibility fixups idempotently.
/// Returns non-fatal warning strings if optional network downloads failed (offline play still works).
pub fn ensure_bedrock_online_fixups(
    game_dir: &Path,
    bedrock_data_dir: &Path,
    runtime: &BedrockRuntime,
    wine_pfx: &Path,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let cache_dir = bedrock_data_dir.join("cache");

    match ensure_cacert(&cache_dir) {
        Ok(cacert_path) => {
            if let Err(e) = install_ca_bundles(game_dir, &cacert_path) {
                warnings.push(format!("CA bundle install warning: {}", e));
            }
        }
        Err(e) => warnings.push(format!("CA bundle download warning: {}", e)),
    }

    if let Err(e) = ensure_libhttpclient_gdk(game_dir, &cache_dir) {
        warnings.push(format!("libHttpClient.GDK warning: {}", e));
    }

    if let Err(e) = install_openssl_xcurl(game_dir, &cache_dir) {
        warnings.push(format!("OpenSSL XCurl warning: {}", e));
    }

    if let Err(e) = install_cryptbase(&cache_dir, runtime, wine_pfx) {
        warnings.push(format!("cryptbase.dll warning: {}", e));
    }

    if let Err(e) = patch_hbui_bundles(game_dir) {
        warnings.push(format!("HBUI sign-in patch warning: {}", e));
    }

    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_patch_libhttpclient_xcurl_gate_bytes() {
        let mut buf = vec![0x00, 0x11];
        // add eax,-2; mov edx,4; lea rcx,[rip+0x12345678]; cmp eax,6; ja +0x00000120
        buf.extend_from_slice(&[
            0x83, 0xc0, 0xfe, 0xba, 0x04, 0x00, 0x00, 0x00, 0x48, 0x8d, 0x0d, 0x78, 0x56, 0x34,
            0x12, 0x83, 0xf8, 0x06, 0x0f, 0x87, 0x20, 0x01, 0x00, 0x00,
        ]);
        buf.push(0xc3);

        assert_eq!(patch_libhttpclient_xcurl_gate_bytes(&mut buf), PatchStatus::Applied);
        assert_eq!(&buf[20..26], &[0x90; 6]);
        // Idempotent second run
        assert_eq!(
            patch_libhttpclient_xcurl_gate_bytes(&mut buf),
            PatchStatus::AlreadyPatched
        );
    }

    #[test]
    fn test_patch_hbui_gate_str_idempotent() {
        let sample = r#"function Foo(){return(0,r.useFacetMap)((e,t)=>{const a=e.isSignedInPlatformNetwork&&e.isLoggedInWithMicrosoftAccount;return a?"ok":"not-signed-in"||"msa-guest-playstation"},[x])}function Bar(){}"#;
        let (patched, status) = patch_hbui_gate_str(sample);
        assert_eq!(status, PatchStatus::Applied);
        assert!(patched.contains(r#"(e,t)=>{return"";const a="#));

        let (second, status2) = patch_hbui_gate_str(&patched);
        assert_eq!(status2, PatchStatus::AlreadyPatched);
        assert_eq!(second, patched);
    }

    #[test]
    fn test_patch_hbui_link_str_idempotent() {
        let sample = r#"const x=useCallback(()=>{foo(`_NotLoggedInWarning_OreUI`)},[bar]);return r.createElement(Div,{});"#;
        let (patched, status) = patch_hbui_link_str(sample);
        assert_eq!(status, PatchStatus::Applied);
        assert!(patched.contains("_NotLoggedInWarning_OreUI`)},[bar]);return null;return r.createElement(Div,{});"));

        let (second, status2) = patch_hbui_link_str(&patched);
        assert_eq!(status2, PatchStatus::AlreadyPatched);
        assert_eq!(second, patched);
    }
}
