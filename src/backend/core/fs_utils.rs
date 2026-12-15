use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Atomically writes content to a file by writing to a temporary sibling file and renaming it.
pub fn atomic_write(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_sibling_path(path);
    let write_res: io::Result<()> = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(content.as_ref())?;
        file.flush()?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

/// Atomically writes content to a file with owner-only (`0600`) permissions on Unix.
/// The temporary file is created with `0600` permissions before any bytes are written
/// so sensitive data is never exposed with world- or group-readable permissions.
pub fn atomic_write_private(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        let existed = parent.exists();
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        if !existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        let _ = file.sync_all();
        drop(file);

        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    write_res
}

/// Ensures an existing non-symlink file has owner-only (`0600`) permissions on Unix.
pub fn ensure_private_permissions(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing to modify permissions on symlink",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Validates a relative path (no absolute paths, no `..`, no `.`, no backslashes, no NUL)
/// and joins it safely onto `base`.
pub fn safe_join_relative(base: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(format!("Invalid relative path: {:?}", rel));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(format!("Absolute path not allowed: {:?}", rel));
    }
    let mut clean = PathBuf::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            _ => return Err(format!("Disallowed path component in {:?}", rel)),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("Empty relative path: {:?}", rel));
    }
    Ok(base.join(clean))
}

/// Validates a single filename segment (no directory separators, no `..`, no `.`, no NUL)
/// and joins it safely onto `base`.
pub fn safe_join_filename(base: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains('\0') || name.contains('/') || name.contains('\\') {
        return Err(format!("Invalid filename: {:?}", name));
    }
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(seg)), None) => Ok(base.join(seg)),
        _ => Err(format!("Disallowed filename: {:?}", name)),
    }
}

/// Copies from `reader` into `writer`, aborting with an error if more than `max_bytes` are read.
pub fn copy_bounded<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    max_bytes: u64,
) -> io::Result<u64> {
    let mut limited = reader.take(max_bytes.saturating_add(1));
    let n = io::copy(&mut limited, writer)?;
    if n > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Exceeded maximum allowed size of {} bytes", max_bytes),
        ));
    }
    Ok(n)
}

/// Streaming SHA-1 verification of a file on disk.
pub fn verify_sha1_file(path: &Path, expected_hex: &str) -> io::Result<bool> {
    use sha1::Digest;
    let mut file = fs::File::open(path)?;
    let mut hasher = sha1::Sha1::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected_hex.trim()))
}

/// Streaming SHA-512 verification of a file on disk.
pub fn verify_sha512_file(path: &Path, expected_hex: &str) -> io::Result<bool> {
    use sha2::Digest;
    let mut file = fs::File::open(path)?;
    let mut hasher = sha2::Sha512::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected_hex.trim()))
}

fn temp_sibling_path(path: &Path) -> PathBuf {
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    path.with_extension(format!("tmp.{}.{}", std::process::id(), &suffix[..12]))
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

    #[test]
    fn test_safe_join_relative_blocks_traversal() {
        let base = Path::new("/tmp/instance");
        assert_eq!(
            safe_join_relative(base, "mods/sodium.jar").unwrap(),
            PathBuf::from("/tmp/instance/mods/sodium.jar")
        );
        assert!(safe_join_relative(base, "../etc/passwd").is_err());
        assert!(safe_join_relative(base, "mods/../../evil.jar").is_err());
        assert!(safe_join_relative(base, "/etc/passwd").is_err());
        assert!(safe_join_relative(base, "mods\\evil.jar").is_err());
        assert!(safe_join_relative(base, "").is_err());
        assert!(safe_join_relative(base, ".").is_err());
    }

    #[test]
    fn test_safe_join_filename_blocks_separators_and_dots() {
        let base = Path::new("/tmp/mods");
        assert_eq!(
            safe_join_filename(base, "sodium.jar").unwrap(),
            PathBuf::from("/tmp/mods/sodium.jar")
        );
        assert!(safe_join_filename(base, "../sodium.jar").is_err());
        assert!(safe_join_filename(base, "sub/sodium.jar").is_err());
        assert!(safe_join_filename(base, ".").is_err());
        assert!(safe_join_filename(base, "..").is_err());
        assert!(safe_join_filename(base, "").is_err());
    }

    #[test]
    fn test_copy_bounded_enforces_limit() {
        let data = vec![b'a'; 100];
        let mut out = Vec::new();
        assert_eq!(copy_bounded(&mut &data[..], &mut out, 100).unwrap(), 100);

        let mut out2 = Vec::new();
        assert!(copy_bounded(&mut &data[..], &mut out2, 99).is_err());
    }
}
