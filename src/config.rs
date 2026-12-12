use crate::backend::auth::bedrock::BedrockAccount;
use crate::backend::auth::microsoft::Account;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub instances_path: Option<PathBuf>,
    #[serde(default)]
    pub bedrock_instances_path: Option<PathBuf>,
    #[serde(default)]
    pub bedrock_runtime_path: Option<PathBuf>,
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
    #[serde(default)]
    pub bedrock_accounts: Vec<BedrockAccount>,
    #[serde(default)]
    pub active_bedrock_account_xuid: Option<String>,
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
}

impl Default for Config {
    fn default() -> Self {
        let mc_data = Self::get_data_dir();

        Self {
            instances_path: None,
            bedrock_instances_path: None,
            bedrock_runtime_path: None,
            shared_data_path: None,
            minecraft_data_path: mc_data,
            java_path: Some(PathBuf::from("java")),
            max_memory: 4096,
            min_memory: 512,
            microsoft_client_id: None,
            accounts: Vec::new(),
            active_account_uuid: None,
            bedrock_accounts: Vec::new(),
            active_bedrock_account_xuid: None,
            default_instance_icon: None,
            total_playtime: 0,
            preferred_view_type: PreferredViewType::default(),
            sort_by: SortBy::default(),
            is_demo: false,
        }
    }
}

/// Checks if a path is located inside the XDG Document Portal FUSE mount (/run/user/<uid>/doc/).
pub fn is_portal_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with("/run/user/") && s.contains("/doc/")
}

impl Config {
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

    pub fn default_bedrock_instances_dir() -> PathBuf {
        Self::get_data_dir().join("bedrock_instances")
    }

    pub fn default_bedrock_data_dir() -> PathBuf {
        Self::get_data_dir().join("bedrock")
    }

    pub fn effective_bedrock_instances_dir(&self) -> PathBuf {
        self.bedrock_instances_path
            .clone()
            .unwrap_or_else(Self::default_bedrock_instances_dir)
    }

    pub fn bedrock_data_dir(&self) -> PathBuf {
        self.minecraft_data_path.join("bedrock")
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
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(mut config) = serde_json::from_str::<Config>(&content) {
                    // Auto-heal if minecraft_data_path points to an invalid/inaccessible path
                    if !config.minecraft_data_path.exists() {
                        let valid_data = Self::get_data_dir();
                        if valid_data.exists() {
                            config.minecraft_data_path = valid_data;
                        }
                    }
                    return config;
                }
            }
        }
        Config::default()
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        if self.is_demo {
            return Ok(());
        }
        let path = Self::config_path();
        let content = serde_json::to_string_pretty(self)?;
        crate::backend::core::fs_utils::atomic_write(&path, content)?;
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
}
