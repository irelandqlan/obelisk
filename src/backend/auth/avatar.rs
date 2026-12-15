use crate::config::Config;
use std::fs;
use std::io::Read;
use std::path::PathBuf;

const AVATAR_API_URL: &str = "https://crafatar.com/avatars";
const MAX_AVATAR_BYTES: u64 = 1024 * 1024;

fn is_valid_uuid(uuid: &str) -> bool {
    !uuid.is_empty()
        && uuid.len() <= 36
        && uuid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Returns the cache file path for an account's avatar PNG.
pub fn get_avatar_cache_path(uuid: &str) -> PathBuf {
    let dir = Config::get_data_dir().join("avatars");
    let _ = fs::create_dir_all(&dir);
    let safe_uuid: String = uuid
        .chars()
        .filter(|c| c.is_ascii_hexdigit() || *c == '-')
        .take(36)
        .collect();
    let filename = if safe_uuid.is_empty() {
        "invalid.png".to_string()
    } else {
        format!("{}.png", safe_uuid)
    };
    dir.join(filename)
}

/// Checks if an avatar is already cached locally.
pub fn is_avatar_cached(uuid: &str) -> bool {
    if !is_valid_uuid(uuid) {
        return false;
    }
    let path = get_avatar_cache_path(uuid);
    path.exists() && path.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Synchronously fetches and caches a 2D head avatar PNG for the given UUID.
pub fn fetch_and_cache_avatar(uuid: &str) -> Result<PathBuf, String> {
    if !is_valid_uuid(uuid) {
        return Err("Invalid account UUID for avatar fetch".to_string());
    }
    let cache_path = get_avatar_cache_path(uuid);
    if is_avatar_cached(uuid) {
        return Ok(cache_path);
    }

    let url = format!("{}/{}?size=64&overlay", AVATAR_API_URL, uuid);
    let client = crate::backend::core::http::client();

    let resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Avatar fetch failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Avatar request failed with status: {}", resp.status()));
    }

    let mut bytes = Vec::new();
    resp.take(MAX_AVATAR_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read avatar bytes: {}", e))?;
    if bytes.len() as u64 > MAX_AVATAR_BYTES {
        return Err("Avatar image exceeds maximum allowed size".to_string());
    }

    crate::backend::core::fs_utils::atomic_write(&cache_path, &bytes)
        .map_err(|e| format!("Failed to save avatar image: {}", e))?;

    Ok(cache_path)
}
