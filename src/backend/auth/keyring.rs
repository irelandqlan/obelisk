use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};

const APP_ID: &str = "io.github.irelandqlan.Obelisk";
const TOKEN_TYPE: &str = "microsoft_oauth";

/// Microsoft OAuth & Minecraft tokens stored securely in the system keyring.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountTokens {
    pub access_token: String,
    pub refresh_token: String,
}

impl fmt::Debug for AccountTokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountTokens")
            .field("access_token", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .finish()
    }
}

impl AccountTokens {
    pub fn is_empty(&self) -> bool {
        self.access_token.is_empty() && self.refresh_token.is_empty()
    }
}

static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
static SYNCED_CACHE: OnceLock<Mutex<HashMap<String, AccountTokens>>> = OnceLock::new();

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("obelisk-keyring")
                .enable_all()
                .build()
                .map_err(|e| format!("Failed to initialize keyring runtime: {}", e))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

fn cache() -> &'static Mutex<HashMap<String, AccountTokens>> {
    SYNCED_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn block_on<F: std::future::Future>(future: F) -> Result<F::Output, String> {
    let rt = runtime()?;
    Ok(rt.block_on(future))
}

fn item_attributes(uuid: &str) -> HashMap<&'static str, String> {
    let mut attrs = HashMap::with_capacity(3);
    attrs.insert("application", APP_ID.to_string());
    attrs.insert("account_uuid", uuid.to_string());
    attrs.insert("token_type", TOKEN_TYPE.to_string());
    attrs
}

/// Stores tokens for an account in the system keyring (GNOME Keyring, KWallet,
/// or the Flatpak Secret Portal). Skips IPC if the exact same tokens were
/// already synced during this session.
pub fn store_tokens(uuid: &str, username: &str, tokens: &AccountTokens) -> Result<(), String> {
    if let Ok(guard) = cache().lock() {
        if guard.get(uuid) == Some(tokens) {
            return Ok(());
        }
    }

    let payload = serde_json::to_vec(tokens)
        .map_err(|e| format!("Failed to serialize account tokens: {}", e))?;
    let label = format!("Obelisk Minecraft Account ({})", username);
    let attrs = item_attributes(uuid);

    let result: Result<(), oo7::Error> = block_on(async move {
        let keyring = oo7::Keyring::new().await?;
        keyring.create_item(&label, &attrs, payload, true).await?;
        Ok(())
    })?;

    result.map_err(|e| format!("Keyring store failed: {}", e))?;

    if let Ok(mut guard) = cache().lock() {
        guard.insert(uuid.to_string(), tokens.clone());
    }
    Ok(())
}

/// Loads tokens for an account from the system keyring.
/// Returns `Ok(None)` if no entry exists for this UUID.
pub fn load_tokens(uuid: &str) -> Result<Option<AccountTokens>, String> {
    let attrs = item_attributes(uuid);

    let result: Result<Option<Vec<u8>>, oo7::Error> = block_on(async move {
        let keyring = oo7::Keyring::new().await?;
        let items = keyring.search_items(&attrs).await?;
        if let Some(item) = items.into_iter().next() {
            let secret = item.secret().await?;
            Ok(Some(secret.as_bytes().to_vec()))
        } else {
            Ok(None)
        }
    })?;

    let bytes = result.map_err(|e| format!("Keyring load failed: {}", e))?;
    let Some(bytes) = bytes else {
        return Ok(None);
    };

    let tokens: AccountTokens = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Failed to deserialize keyring tokens: {}", e))?;

    if let Ok(mut guard) = cache().lock() {
        guard.insert(uuid.to_string(), tokens.clone());
    }
    Ok(Some(tokens))
}

/// Deletes stored tokens for a single account UUID from the system keyring.
pub fn delete_tokens(uuid: &str) -> Result<(), String> {
    if let Ok(mut guard) = cache().lock() {
        guard.remove(uuid);
    }

    let attrs = item_attributes(uuid);
    let result: Result<(), oo7::Error> = block_on(async move {
        let keyring = oo7::Keyring::new().await?;
        keyring.delete(&attrs).await?;
        Ok(())
    })?;

    result.map_err(|e| format!("Keyring delete failed: {}", e))
}

/// Deletes all Obelisk Microsoft OAuth tokens from the system keyring.
pub fn delete_all_tokens() -> Result<(), String> {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }

    let mut attrs = HashMap::with_capacity(2);
    attrs.insert("application", APP_ID.to_string());
    attrs.insert("token_type", TOKEN_TYPE.to_string());

    let result: Result<(), oo7::Error> = block_on(async move {
        let keyring = oo7::Keyring::new().await?;
        keyring.delete(&attrs).await?;
        Ok(())
    })?;

    result.map_err(|e| format!("Keyring delete-all failed: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_account_tokens_roundtrip() {
        let tokens = AccountTokens {
            access_token: "mc-access-123".to_string(),
            refresh_token: "ms-refresh-456".to_string(),
        };
        let bytes = serde_json::to_vec(&tokens).expect("serialize");
        let parsed: AccountTokens = serde_json::from_slice(&bytes).expect("deserialize");
        assert_eq!(parsed, tokens);
    }

    #[test]
    fn test_account_tokens_debug_redacts_secrets() {
        let tokens = AccountTokens {
            access_token: "super-secret-access".to_string(),
            refresh_token: "super-secret-refresh".to_string(),
        };
        let debug_str = format!("{:?}", tokens);
        assert!(!debug_str.contains("super-secret-access"));
        assert!(!debug_str.contains("super-secret-refresh"));
        assert!(debug_str.contains("[REDACTED]"));
    }

    #[test]
    fn test_item_attributes() {
        let attrs = item_attributes("abc-123");
        assert_eq!(attrs.get("application").map(String::as_str), Some(APP_ID));
        assert_eq!(attrs.get("account_uuid").map(String::as_str), Some("abc-123"));
        assert_eq!(attrs.get("token_type").map(String::as_str), Some(TOKEN_TYPE));
    }
}
