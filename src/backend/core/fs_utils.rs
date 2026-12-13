use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Atomically writes content to a file by writing to a temporary sibling file and renaming it.
pub fn atomic_write(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_sibling_path(path);
    fs::write(&tmp_path, content)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Atomically writes content to a file with owner-only (`0600`) permissions on Unix.
/// The temporary file is created with `0600` permissions before any bytes are written
/// so sensitive data is never exposed with world- or group-readable permissions.
pub fn atomic_write_private(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_sibling_path(path);

    let write_res: io::Result<()> = (|| {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp_path)?
        };

        #[cfg(not(unix))]
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;

        file.write_all(content.as_ref())?;
        file.flush()?;
        drop(file);

        ensure_private_permissions(&tmp_path)?;
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    write_res
}

/// Ensures an existing file has owner-only (`0600`) permissions on Unix.
pub fn ensure_private_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn temp_sibling_path(path: &Path) -> std::path::PathBuf {
    path.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ))
}

/// Ensures the directory for a path exists.
pub fn ensure_dir(dir_path: &Path) -> io::Result<()> {
    if !dir_path.exists() {
        fs::create_dir_all(dir_path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn test_atomic_write_private_sets_0600() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("obelisk-fs-test-{}", std::process::id()));
        let file_path = dir.join("config.json");

        atomic_write_private(&file_path, b"{\"secret\":true}").expect("atomic_write_private");

        let meta = fs::metadata(&file_path).expect("metadata");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&file_path).unwrap(), "{\"secret\":true}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn test_ensure_private_permissions_tightens_mode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("obelisk-perm-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("legacy_config.json");
        fs::write(&file_path, b"{}").unwrap();
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o644)).unwrap();

        ensure_private_permissions(&file_path).expect("ensure_private_permissions");

        let meta = fs::metadata(&file_path).expect("metadata");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);

        let _ = fs::remove_dir_all(&dir);
    }
}
