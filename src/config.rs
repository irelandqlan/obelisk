use crate::backend::auth::microsoft::Account;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const DEFAULT_MICROSOFT_CLIENT_ID: &str = "95fdde67-8a9d-44ad-a1b3-a9f8ab2fb3b2";

static SANDBOX_ROOT: OnceLock<PathBuf> = OnceLock::new();

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PreferredViewType {
    #[default]
    Grid,
    List,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Alphabetical,
    LastPlayed,
    Playtime,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub instances_path: Option<PathBuf>,
    #[serde(alias = "fallback_data_path")]
    pub shared_data_path: Option<PathBuf>,
    pub minecraft_data_path: PathBuf,
    pub java_path: Option<PathBuf>,
    pub max_memory: u32,
    pub min_memory: u32,
    pub microsoft_client_id: Option<String>,
    #[serde(default)]
    pub accounts: Vec<Account>,
    pub active_account_uuid: Option<String>,
    /// Path to the global default instance icon image.
    #[serde(default)]
    pub default_instance_icon: Option<PathBuf>,
    /// Total playtime across all instances (persistent even if instances are deleted).
    #[serde(default)]
    pub total_playtime: u64,
    #[serde(default)]
    pub preferred_view_type: PreferredViewType,
    #[serde(default)]
    pub sort_by: SortBy,
    #[serde(skip)]
    pub is_demo: bool,
    /// Redact sensitive data from launch console logs (session-only; always re-enables on relaunch).
    #[serde(skip, default = "default_true")]
    pub redact_console_logs: bool,
    /// Automatically load third-party images in mod/modpack descriptions without showing the warning dialog.
    #[serde(default)]
    pub auto_load_external_images: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mc_data = Self::get_data_dir();

        Self {
            instances_path: None,
            shared_data_path: None,
            minecraft_data_path: mc_data,
            java_path: Some(PathBuf::from("java")),
            max_memory: 4096,
            min_memory: 512,
            microsoft_client_id: None,
            accounts: Vec::new(),
            active_account_uuid: None,
            default_instance_icon: None,
            total_playtime: 0,
            preferred_view_type: PreferredViewType::default(),
            sort_by: SortBy::default(),
            is_demo: false,
            redact_console_logs: true,
            auto_load_external_images: false,
        }
    }
}

/// Checks if a path is located inside the XDG Document Portal FUSE mount (/run/user/<uid>/doc/).
pub fn is_portal_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with("/run/user/") && s.contains("/doc/")
}

impl Config {
    /// Returns the effective Microsoft OAuth Client ID: the user's custom override
    /// if configured and non-empty, otherwise Obelisk's built-in default Client ID.
    pub fn effective_microsoft_client_id(&self) -> &str {
        self.microsoft_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_MICROSOFT_CLIENT_ID)
    }

    /// Returns true if at least one Microsoft account is configured.
    pub fn has_microsoft_account(&self) -> bool {
        self.accounts
            .iter()
            .any(|a| a.account_type == crate::backend::auth::microsoft::AccountType::Microsoft)
    }

    /// Enables an isolated temporary root for config, data, and cache directories.
    pub fn enable_sandbox(root: PathBuf) {
        let _ = SANDBOX_ROOT.set(root);
    }

    /// Returns true if the application is running in an isolated sandbox directory.
    pub fn is_sandbox() -> bool {
        SANDBOX_ROOT.get().is_some()
    }

    pub fn get_config_dir() -> PathBuf {
        if let Some(root) = SANDBOX_ROOT.get() {
            return root.join("config").join("obelisk");
        }
        Self::config_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn default_instances_dir() -> PathBuf {
        Self::get_data_dir().join("instances")
    }

    pub fn get_data_dir() -> PathBuf {
        if let Some(root) = SANDBOX_ROOT.get() {
            return root.join("data").join("obelisk");
        }
        if let Some(base) = directories::BaseDirs::new() {
            let dir = base.data_local_dir().join("obelisk");
            if dir.exists() {
                return dir;
            }
        }

        if let Ok(home) = std::env::var("HOME") {
            let host_obelisk = PathBuf::from(&home).join(".local/share/obelisk");
            if host_obelisk.exists() {
                return host_obelisk;
            }
            let host_legacy = PathBuf::from(&home).join(".local/share/obelisk-launcher");
            if host_legacy.exists() {
                return host_legacy;
            }
        }

        let new_dir = if let Some(base) = directories::BaseDirs::new() {
            base.data_local_dir().join("obelisk")
        } else {
            let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
            home.join(".local/share/obelisk")
        };
        if !new_dir.exists() {
            let legacy_dir = if let Some(base) = directories::BaseDirs::new() {
                base.data_local_dir().join("obelisk-launcher")
            } else {
                let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
                home.join(".local/share/obelisk-launcher")
            };
            if legacy_dir.exists() {
                return legacy_dir;
            }
        }
        new_dir
    }

    pub fn get_cache_dir() -> PathBuf {
        if let Some(root) = SANDBOX_ROOT.get() {
            return root.join("cache").join("obelisk");
        }
        if let Some(base) = directories::BaseDirs::new() {
            let dir = base.cache_dir().join("obelisk");
            if dir.exists() {
                return dir;
            }
        }

        if let Ok(home) = std::env::var("HOME") {
            let host_obelisk = PathBuf::from(&home).join(".cache/obelisk");
            if host_obelisk.exists() {
                return host_obelisk;
            }
            let host_legacy = PathBuf::from(&home).join(".cache/obelisk-launcher");
            if host_legacy.exists() {
                return host_legacy;
            }
        }

        let new_dir = if let Some(base) = directories::BaseDirs::new() {
            base.cache_dir().join("obelisk")
        } else {
            let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
            home.join(".cache/obelisk")
        };
        if !new_dir.exists() {
            let legacy_dir = if let Some(base) = directories::BaseDirs::new() {
                base.cache_dir().join("obelisk-launcher")
            } else {
                let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
                home.join(".cache/obelisk-launcher")
            };
            if legacy_dir.exists() {
                return legacy_dir;
            }
        }
        new_dir
    }

    fn config_path() -> PathBuf {
        if let Some(root) = SANDBOX_ROOT.get() {
            return root.join("config").join("obelisk").join("config.json");
        }
        if let Some(base) = directories::BaseDirs::new() {
            let path = base.config_dir().join("obelisk").join("config.json");
            if path.exists() {
                return path;
            }
        }

        if let Ok(home) = std::env::var("HOME") {
            let host_obelisk = PathBuf::from(&home).join(".config/obelisk/config.json");
            if host_obelisk.exists() {
                return host_obelisk;
            }
            let host_legacy = PathBuf::from(&home).join(".config/obelisk-launcher/config.json");
            if host_legacy.exists() {
                return host_legacy;
            }
        }

        let new_path = if let Some(base) = directories::BaseDirs::new() {
            base.config_dir().join("obelisk").join("config.json")
        } else {
            let mut path = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
            path.push(".config");
            path.push("obelisk");
            path.push("config.json");
            path
        };
        if !new_path.exists() {
            let legacy_path = if let Some(base) = directories::BaseDirs::new() {
                base.config_dir().join("obelisk-launcher").join("config.json")
            } else {
                let mut path = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
                path.push(".config");
                path.push("obelisk-launcher");
                path.push("config.json");
                path
            };
            if legacy_path.exists() {
                return legacy_path;
            }
        }
        new_path
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if path.exists() {
            // Tighten legacy config.json permissions to owner-only (0600).
            if let Err(e) = crate::backend::core::fs_utils::ensure_private_permissions(&path) {
                eprintln!("[Obelisk] Failed to set 0600 permissions on {}: {}", path.display(), e);
            }
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(mut config) = serde_json::from_str::<Config>(&content) {
                    // Auto-heal if minecraft_data_path points to an invalid/inaccessible path
                    if !config.minecraft_data_path.exists() {
                        let valid_data = Self::get_data_dir();
                        if valid_data.exists() {
                            config.minecraft_data_path = valid_data;
                        }
                    }
                    config.load_or_migrate_tokens_from_keyring();
                    return config;
                }
            }
        }
        Config::default()
    }

    /// Loads Microsoft OAuth tokens from the system keyring, or migrates any legacy
    /// plaintext tokens found in `config.json` into the keyring and rewrites `config.json`.
    fn load_or_migrate_tokens_from_keyring(&mut self) {
        use crate::backend::auth::keyring::{self, AccountTokens};
        use crate::backend::auth::microsoft::AccountType;

        if self.is_demo || Self::is_sandbox() {
            return;
        }

        let mut migrated_any = false;

        for account in &mut self.accounts {
            if account.account_type != AccountType::Microsoft {
                continue;
            }

            let has_plaintext =
                !account.access_token.is_empty() || !account.refresh_token.is_empty();

            if has_plaintext {
                let tokens = AccountTokens {
                    access_token: account.access_token.clone(),
                    refresh_token: account.refresh_token.clone(),
                };
                match keyring::store_tokens(&account.uuid, &account.username, &tokens) {
                    Ok(()) => {
                        migrated_any = true;
                    }
                    Err(e) => {
                        eprintln!(
                            "[Obelisk] System keyring unavailable while migrating account {}: {}",
                            account.username, e
                        );
                    }
                }
            } else {
                match keyring::load_tokens(&account.uuid) {
                    Ok(Some(tokens)) => {
                        account.access_token = tokens.access_token;
                        account.refresh_token = tokens.refresh_token;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!(
                            "[Obelisk] Failed to load tokens from system keyring for {}: {}",
                            account.username, e
                        );
                    }
                }
            }
        }

        if migrated_any {
            if let Err(e) = self.save() {
                eprintln!(
                    "[Obelisk] Failed to rewrite config.json after keyring migration: {}",
                    e
                );
            }
        }
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        use crate::backend::auth::keyring::{self, AccountTokens};
        use crate::backend::auth::microsoft::AccountType;

        if self.is_demo {
            return Ok(());
        }

        let mut disk_config = self.clone();

        if !Self::is_sandbox() {
            for account in &mut disk_config.accounts {
                if account.account_type != AccountType::Microsoft {
                    continue;
                }
                if account.access_token.is_empty() && account.refresh_token.is_empty() {
                    continue;
                }
                let tokens = AccountTokens {
                    access_token: account.access_token.clone(),
                    refresh_token: account.refresh_token.clone(),
                };
                match keyring::store_tokens(&account.uuid, &account.username, &tokens) {
                    Ok(()) => {
                        // Tokens are safely stored in the system keyring; omit from config.json.
                        account.access_token.clear();
                        account.refresh_token.clear();
                    }
                    Err(e) => {
                        eprintln!(
                            "[Obelisk] System keyring unavailable for {} ({}); falling back to 0600 config.json",
                            account.username, e
                        );
                    }
                }
            }
        }

        let path = Self::config_path();
        let content = serde_json::to_string_pretty(&disk_config)?;
        crate::backend::core::fs_utils::atomic_write_private(&path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_defaults() {
        let config = Config::default();
        assert_eq!(config.max_memory, 4096);
        assert_eq!(config.min_memory, 512);
        assert_eq!(config.preferred_view_type, PreferredViewType::Grid);
        assert_eq!(config.sort_by, SortBy::Alphabetical);
        assert!(config.accounts.is_empty());
        assert_eq!(config.total_playtime, 0);
        assert_eq!(config.microsoft_client_id, None);
        assert_eq!(
            config.effective_microsoft_client_id(),
            DEFAULT_MICROSOFT_CLIENT_ID
        );
    }

    #[test]
    fn test_effective_microsoft_client_id() {
        let mut config = Config::default();
        assert_eq!(
            config.effective_microsoft_client_id(),
            DEFAULT_MICROSOFT_CLIENT_ID
        );

        config.microsoft_client_id = Some("   ".to_string());
        assert_eq!(
            config.effective_microsoft_client_id(),
            DEFAULT_MICROSOFT_CLIENT_ID
        );

        config.microsoft_client_id = Some("  custom-client-id  ".to_string());
        assert_eq!(config.effective_microsoft_client_id(), "custom-client-id");
    }

    #[test]
    fn test_config_deserialize_partial() {
        let json = r#"{"minecraft_data_path": "/tmp/mc"}"#;
        let config: Config = serde_json::from_str(json).expect("Failed to deserialize partial config");
        assert_eq!(config.minecraft_data_path, PathBuf::from("/tmp/mc"));
        assert_eq!(config.max_memory, 4096);
        assert_eq!(config.preferred_view_type, PreferredViewType::Grid);
        assert_eq!(config.sort_by, SortBy::Alphabetical);
    }

    #[test]
    fn test_config_legacy_alias() {
        let json = r#"{"minecraft_data_path": "/tmp/mc", "fallback_data_path": "/tmp/shared"}"#;
        let config: Config = serde_json::from_str(json).expect("Failed to deserialize legacy alias");
        assert_eq!(config.shared_data_path, Some(PathBuf::from("/tmp/shared")));
    }

    #[test]
    fn test_config_roundtrip() {
        let mut config = Config::default();
        config.preferred_view_type = PreferredViewType::List;
        config.sort_by = SortBy::LastPlayed;
        config.max_memory = 8192;

        let json = serde_json::to_string(&config).expect("Serialize failed");
        let parsed: Config = serde_json::from_str(&json).expect("Deserialize failed");

        assert_eq!(parsed.preferred_view_type, PreferredViewType::List);
        assert_eq!(parsed.sort_by, SortBy::LastPlayed);
        assert_eq!(parsed.max_memory, 8192);
    }

    #[test]
    fn test_is_portal_path() {
        assert!(is_portal_path(Path::new("/run/user/1000/doc/68d020ae/instances")));
        assert!(is_portal_path(Path::new("/run/user/1000/doc/abc/instances/skyblock")));
        assert!(!is_portal_path(Path::new("/mnt/Games02/Minecraft/instances")));
        assert!(!is_portal_path(Path::new("/run/media/user/SSD/instances")));
        assert!(!is_portal_path(Path::new("/home/user/.var/app/io.github.irelandqlan.Obelisk/data/obelisk/instances")));
    }

    #[test]
    fn test_account_deserialize_without_tokens() {
        let json = r#"{
            "minecraft_data_path": "/tmp/mc",
            "accounts": [{
                "username": "Steve",
                "uuid": "uuid-1",
                "token_expiry": 1700000000,
                "account_type": "Microsoft"
            }]
        }"#;
        let config: Config =
            serde_json::from_str(json).expect("Failed to deserialize config without tokens");
        assert_eq!(config.accounts.len(), 1);
        assert_eq!(config.accounts[0].username, "Steve");
        assert!(config.accounts[0].access_token.is_empty());
        assert!(config.accounts[0].refresh_token.is_empty());
    }

    #[test]
    fn test_account_deserialize_legacy_plaintext_tokens() {
        let json = r#"{
            "minecraft_data_path": "/tmp/mc",
            "accounts": [{
                "username": "Steve",
                "uuid": "uuid-1",
                "access_token": "legacy-access",
                "refresh_token": "legacy-refresh",
                "token_expiry": 1700000000,
                "account_type": "Microsoft"
            }]
        }"#;
        let config: Config =
            serde_json::from_str(json).expect("Failed to deserialize legacy config");
        assert_eq!(config.accounts[0].access_token, "legacy-access");
        assert_eq!(config.accounts[0].refresh_token, "legacy-refresh");
    }

    #[test]
    fn test_account_serialize_omits_empty_tokens() {
        use crate::backend::auth::microsoft::AccountType;

        let mut config = Config::default();
        config.accounts.push(Account {
            username: "Steve".to_string(),
            uuid: "uuid-1".to_string(),
            access_token: String::new(),
            refresh_token: String::new(),
            token_expiry: 1700000000,
            account_type: AccountType::Microsoft,
        });

        let json = serde_json::to_string_pretty(&config).expect("Serialize failed");
        assert!(!json.contains("access_token"));
        assert!(!json.contains("refresh_token"));
    }

    #[test]
    fn test_redact_console_logs_is_session_only() {
        let mut config = Config::default();
        assert!(config.redact_console_logs);

        config.redact_console_logs = false;
        let json = serde_json::to_string_pretty(&config).expect("Serialize failed");
        assert!(!json.contains("redact_console_logs"));

        let loaded: Config = serde_json::from_str(&json).expect("Deserialize failed");
        assert!(loaded.redact_console_logs);
    }
}
