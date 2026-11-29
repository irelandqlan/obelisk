use crate::backend::auth::error::AuthError;
use crate::backend::auth::microsoft::{now_secs, DeviceCodeResponse};
use crate::config::Config;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use p256::SecretKey;
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Official Microsoft GDK Bedrock Application ID used by WineGDK's XUser.
pub const BEDROCK_MSA_CLIENT_ID: &str = "0000000048183522";
pub const BEDROCK_MSA_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
pub const MSA_CONNECT_URL: &str = "https://login.live.com/oauth20_connect.srf";
pub const MSA_TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";

const XBOX_DEVICE_AUTH_URL: &str = "https://device.auth.xboxlive.com/device/authenticate";
const XBOX_USER_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XBOX_XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const XBOX_SISU_AUTH_URL: &str = "https://sisu.xboxlive.com/authorize";

const XAL_USER_AGENT: &str = "XAL Xbox Live Game (Windows; SDK; 1.0.0.0)";
const PREAUTH_REUSE_MARGIN_SECS: i64 = 1800;
const BCRYPT_ECDSA_PRIVATE_P256_MAGIC: u32 = 0x3253_4345;
const WINDOWS_EPOCH_OFFSET_SECS: u128 = 11_644_473_600;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BedrockAccount {
    pub gamertag: String,
    pub xuid: String,
    pub refresh_token: String,
    #[serde(default)]
    pub modern_gamertag: Option<String>,
    #[serde(default)]
    pub last_authenticated: u64,
}

#[derive(Debug, Deserialize)]
struct LiveDeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: Option<String>,
    expires_in: Option<u64>,
    interval: Option<u64>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LiveTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

fn build_client() -> &'static reqwest::blocking::Client {
    crate::backend::core::http::client()
}

// ─── Microsoft Live OAuth (Device Code & Refresh) ────────────────────────────

/// Initiates the legacy `login.live.com` device-code flow required by WineGDK's XUser.
pub fn start_bedrock_device_code_flow() -> Result<DeviceCodeResponse, AuthError> {
    let client = build_client();
    let resp = client
        .post(MSA_CONNECT_URL)
        .form(&[
            ("client_id", BEDROCK_MSA_CLIENT_ID),
            ("scope", BEDROCK_MSA_SCOPE),
            ("response_type", "device_code"),
        ])
        .send()
        .map_err(|e| AuthError::Network(format!("Failed to request Xbox device code: {}", e)))?;

    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        return Err(AuthError::DeviceCodeRequestFailed(format!(
            "({}) {}",
            status, body
        )));
    }

    let parsed: LiveDeviceCodeResponse = serde_json::from_str(&body).map_err(|e| {
        AuthError::DeviceCodeRequestFailed(format!("Failed to parse device code response: {}", e))
    })?;

    let verification_uri = parsed
        .verification_uri
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://www.microsoft.com/link".to_string());
    let expires_in = parsed.expires_in.unwrap_or(900).max(60);
    let interval = parsed.interval.unwrap_or(5).max(1);
    let message = parsed.message.unwrap_or_else(|| {
        format!(
            "Go to {} and enter code {} to sign in.",
            verification_uri, parsed.user_code
        )
    });

    Ok(DeviceCodeResponse {
        device_code: parsed.device_code,
        user_code: parsed.user_code,
        verification_uri,
        expires_in,
        interval,
        message,
    })
}

/// Polls `login.live.com/oauth20_token.srf` until the user finishes Xbox sign-in.
/// Returns `(access_token, refresh_token)`.
pub fn poll_bedrock_ms_token(
    device_code: &str,
    interval: u64,
    expires_in: u64,
) -> Result<(String, String), AuthError> {
    let client = build_client();
    let deadline = now_secs() + expires_in;
    let mut poll_interval = Duration::from_secs(interval.max(1));

    loop {
        if now_secs() >= deadline {
            return Err(AuthError::DeviceCodeExpired);
        }

        std::thread::sleep(poll_interval);

        let resp = client
            .post(MSA_TOKEN_URL)
            .form(&[
                ("client_id", BEDROCK_MSA_CLIENT_ID),
                ("grant_type", "device_code"),
                ("device_code", device_code),
            ])
            .send()
            .map_err(|e| AuthError::Network(format!("Xbox token poll failed: {}", e)))?;

        let status = resp.status();
        let body = resp.text().unwrap_or_default();
        let parsed: LiveTokenResponse = serde_json::from_str(&body).map_err(|e| {
            AuthError::Network(format!("Failed to parse Xbox token response ({}): {}", status, e))
        })?;

        if let Some(err) = parsed.error.as_deref() {
            match err {
                "authorization_pending" => continue,
                "slow_down" => {
                    poll_interval += Duration::from_secs(5);
                    continue;
                }
                "authorization_declined" => return Err(AuthError::AuthorizationDeclined),
                "expired_token" => return Err(AuthError::DeviceCodeExpired),
                other => {
                    let desc = parsed.error_description.unwrap_or_default();
                    return Err(AuthError::Network(format!(
                        "Microsoft sign-in failed: {}: {}",
                        other, desc
                    )));
                }
            }
        }

        if status.is_success() {
            let access = parsed.access_token.filter(|s| !s.is_empty()).ok_or_else(|| {
                AuthError::Network("Missing access_token in Microsoft response".to_string())
            })?;
            let refresh = parsed.refresh_token.filter(|s| !s.is_empty()).ok_or_else(|| {
                AuthError::Network("Missing refresh_token in Microsoft response".to_string())
            })?;
            return Ok((access, refresh));
        }

        return Err(AuthError::Network(format!(
            "Unexpected Xbox auth response ({})",
            status
        )));
    }
}

/// Trades a stored refresh token for a fresh `(access_token, refresh_token)` pair.
pub fn refresh_bedrock_ms_token(refresh_token: &str) -> Result<(String, String), AuthError> {
    if refresh_token.trim().is_empty() {
        return Err(AuthError::TokenRefreshFailed(
            "No refresh token available. Please sign in again.".to_string(),
        ));
    }

    let client = build_client();
    let resp = client
        .post(MSA_TOKEN_URL)
        .form(&[
            ("client_id", BEDROCK_MSA_CLIENT_ID),
            ("scope", BEDROCK_MSA_SCOPE),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .send()
        .map_err(|e| AuthError::TokenRefreshFailed(e.to_string()))?;

    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    let parsed: LiveTokenResponse = serde_json::from_str(&body).map_err(|e| {
        AuthError::TokenRefreshFailed(format!("Invalid JSON response ({}): {}", status, e))
    })?;

    if !status.is_success() || parsed.error.is_some() {
        let code = parsed.error.unwrap_or_else(|| format!("HTTP {}", status));
        let desc = parsed.error_description.unwrap_or_default();
        return Err(AuthError::TokenRefreshFailed(format!("{} {}", code, desc)));
    }

    let access = parsed.access_token.filter(|s| !s.is_empty()).ok_or_else(|| {
        AuthError::TokenRefreshFailed("Missing access_token in refresh response".to_string())
    })?;
    let next_refresh = parsed
        .refresh_token
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| refresh_token.to_string());

    Ok((access, next_refresh))
}

// ─── Xbox Live Device Proof-of-Possession & Signing ──────────────────────────

fn preauth_dir(bedrock_data_dir: &Path) -> PathBuf {
    bedrock_data_dir.join("preauth")
}

pub fn preauth_device_path(bedrock_data_dir: &Path, xuid: &str) -> PathBuf {
    let safe_xuid: String = xuid.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    preauth_dir(bedrock_data_dir).join(format!("device-{}.json", safe_xuid))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

fn atomic_write_private(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create preauth directory: {}", e))?;
        set_mode(parent, 0o700);
    }

    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, contents).map_err(|e| format!("Failed to write temp file: {}", e))?;
    set_mode(&tmp_path, 0o600);
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed to persist {:?}: {}", path, e));
    }
    set_mode(path, 0o600);
    Ok(())
}

fn load_or_create_device_identity(
    bedrock_data_dir: &Path,
) -> Result<(SigningKey, String), String> {
    let dir = preauth_dir(bedrock_data_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create preauth dir: {}", e))?;
    set_mode(&dir, 0o700);

    let key_path = dir.join("device-key.pem");
    let id_path = dir.join("device-id.txt");

    if key_path.is_file() && id_path.is_file() {
        if let (Ok(pem), Ok(dev_id)) = (fs::read_to_string(&key_path), fs::read_to_string(&id_path))
        {
            let dev_id = dev_id.trim().to_string();
            if !dev_id.is_empty() {
                if let Ok(secret) = SecretKey::from_pkcs8_pem(&pem) {
                    return Ok((SigningKey::from(secret), dev_id));
                }
            }
        }
    }

    let signing_key = SigningKey::random(&mut OsRng);
    let secret = SecretKey::from(&signing_key);
    let pem = secret
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|e| format!("Failed to encode device private key: {}", e))?;
    let device_id = format!("{{{}}}", uuid::Uuid::new_v4());

    atomic_write_private(&key_path, pem.as_bytes())?;
    atomic_write_private(&id_path, device_id.as_bytes())?;

    Ok((signing_key, device_id))
}

fn extract_ec_coords(signing_key: &SigningKey) -> Result<([u8; 32], [u8; 32], [u8; 32]), String> {
    let point = signing_key.verifying_key().to_encoded_point(false);
    let x_bytes = point
        .x()
        .ok_or_else(|| "Missing EC public key X coordinate".to_string())?;
    let y_bytes = point
        .y()
        .ok_or_else(|| "Missing EC public key Y coordinate".to_string())?;
    let d_bytes = signing_key.to_bytes();

    let mut x = [0u8; 32];
    let mut y = [0u8; 32];
    let mut d = [0u8; 32];
    x.copy_from_slice(x_bytes.as_slice());
    y.copy_from_slice(y_bytes.as_slice());
    d.copy_from_slice(d_bytes.as_slice());
    Ok((x, y, d))
}

/// Builds Windows `BCRYPT_ECCPRIVATE_BLOB` (104 bytes: magic LE, cbKey=32 LE, X, Y, d).
pub fn build_bcrypt_ecc_private_blob(
    x: &[u8; 32],
    y: &[u8; 32],
    d: &[u8; 32],
) -> Vec<u8> {
    let mut blob = Vec::with_capacity(104);
    blob.extend_from_slice(&BCRYPT_ECDSA_PRIVATE_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(x);
    blob.extend_from_slice(y);
    blob.extend_from_slice(d);
    blob
}

/// Builds the 76-byte Xbox Live `Signature` header (`ver(4) || ts(8) || raw r||s(64)`).
pub fn sign_xbox_request_at(
    signing_key: &SigningKey,
    method: &str,
    path: &str,
    body_bytes: &[u8],
    unix_secs: u64,
) -> String {
    let ver = 1u32.to_be_bytes();
    let now_ft = ((unix_secs as u128) + WINDOWS_EPOCH_OFFSET_SECS) * 10_000_000;
    let ts = (now_ft as u64).to_be_bytes();

    let mut hash_input = Vec::with_capacity(32 + method.len() + path.len() + body_bytes.len());
    hash_input.extend_from_slice(&ver);
    hash_input.push(0);
    hash_input.extend_from_slice(&ts);
    hash_input.push(0);
    hash_input.extend_from_slice(method.as_bytes());
    hash_input.push(0);
    hash_input.extend_from_slice(path.as_bytes());
    hash_input.push(0);
    // Authorization header is empty for these requests
    hash_input.push(0);
    hash_input.extend_from_slice(body_bytes);
    hash_input.push(0);

    let sig: Signature = signing_key.sign(&hash_input);
    let raw_sig = sig.to_bytes();

    let mut wire = Vec::with_capacity(76);
    wire.extend_from_slice(&ver);
    wire.extend_from_slice(&ts);
    wire.extend_from_slice(raw_sig.as_slice());

    BASE64.encode(&wire)
}

fn sign_xbox_request(
    signing_key: &SigningKey,
    method: &str,
    path: &str,
    body_bytes: &[u8],
) -> String {
    sign_xbox_request_at(signing_key, method, path, body_bytes, now_secs())
}

fn xbl_post(signing_key: &SigningKey, url: &str, body: &Value) -> Result<(u16, Value), String> {
    let parsed_url =
        reqwest::Url::parse(url).map_err(|e| format!("Invalid Xbox URL {}: {}", url, e))?;
    let path = parsed_url.path().to_string();
    let body_bytes =
        serde_json::to_vec(body).map_err(|e| format!("Failed to serialize Xbox request: {}", e))?;
    let sig = sign_xbox_request(signing_key, "POST", &path, &body_bytes);

    let resp = build_client()
        .post(url)
        .header("User-Agent", XAL_USER_AGENT)
        .header("Content-Type", "application/json")
        .header("x-xbl-contract-version", "1")
        .header("Signature", sig)
        .body(body_bytes)
        .send()
        .map_err(|e| format!("Xbox network error ({}): {}", path, e))?;

    let status = resp.status().as_u16();
    let text = resp.text().unwrap_or_default();
    let json_val = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    Ok((status, json_val))
}

fn format_xbl_error(stage: &str, status: u16, body: &Value) -> String {
    if let Some(xerr) = body.get("XErr").and_then(|v| v.as_u64()) {
        return match xerr {
            2148916233 => format!(
                "{}: This Microsoft account has no Xbox Live profile. Create one at xbox.com and try again.",
                stage
            ),
            2148916234 => format!(
                "{}: Xbox Live terms of use must be accepted on xbox.com first.",
                stage
            ),
            2148916235 => format!(
                "{}: Xbox Live is not available in this account's region.",
                stage
            ),
            2148916236 | 2148916237 => format!(
                "{}: Adult verification is required on this Xbox Live account.",
                stage
            ),
            2148916238 | 2148916229 => format!(
                "{}: Child/family Xbox Live settings block online play.",
                stage
            ),
            2148916227 => format!(
                "{}: This Xbox Live account is suspended.",
                stage
            ),
            other => format!("{} failed (HTTP {}, XErr {})", stage, status, other),
        };
    }
    format!("{} failed (HTTP {})", stage, status)
}

// ─── Timestamp & Claims Helpers ──────────────────────────────────────────────

pub fn parse_xbox_expiry_epoch(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp());
    }
    // Fallback if timezone suffix is omitted
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(ndt.and_utc().timestamp());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Some(ndt.and_utc().timestamp());
    }
    None
}

pub fn normalize_xbl_privileges(raw: &Value) -> Option<String> {
    let mut set = BTreeSet::new();
    match raw {
        Value::String(s) => {
            for part in s.split(|c: char| c.is_whitespace() || c == ',') {
                if !part.is_empty() && part.len() <= 10 && part.chars().all(|c| c.is_ascii_digit())
                {
                    if let Ok(val) = part.parse::<u32>() {
                        set.insert(val);
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                match item {
                    Value::Number(n) => {
                        if let Some(val) = n.as_u64().and_then(|u| u32::try_from(u).ok()) {
                            set.insert(val);
                        }
                    }
                    Value::String(s)
                        if !s.is_empty() && s.len() <= 10 && s.chars().all(|c| c.is_ascii_digit()) =>
                    {
                        if let Ok(val) = s.parse::<u32>() {
                            set.insert(val);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => return None,
    }

    if set.is_empty() {
        None
    } else {
        Some(
            set.into_iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

fn first_xui(val: &Value) -> Option<&Map<String, Value>> {
    val.get("DisplayClaims")?
        .get("xui")?
        .as_array()?
        .first()?
        .as_object()
}

fn non_empty_str(val: &Value, key: &str) -> Option<String> {
    val.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn validate_preauth_payload(payload: &Value, min_ttl_secs: i64) -> bool {
    let Some(obj) = payload.as_object() else {
        return false;
    };
    let now = now_secs() as i64;
    let required_tokens = [
        ("device_token", Some("device_token_expiry")),
        ("user_token", Some("user_token_expiry")),
        ("xbl_token", Some("xbl_token_expiry")),
        ("sisu_token", Some("sisu_expiry")),
        ("mp_token", Some("mp_expiry")),
        ("realms_token", Some("realms_expiry")),
        ("xbl_xuid", None),
        ("xbl_gamertag", None),
    ];

    for (field, expiry_field) in required_tokens {
        let valid_val = obj
            .get(field)
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        if !valid_val {
            return false;
        }
        if let Some(exp_key) = expiry_field {
            let Some(exp_raw) = obj.get(exp_key).and_then(|v| v.as_str()) else {
                return false;
            };
            let Some(exp_ts) = parse_xbox_expiry_epoch(exp_raw) else {
                return false;
            };
            if exp_ts <= now + min_ttl_secs {
                return false;
            }
        }
    }

    true
}

// ─── Xbox Pre-Auth Chain Execution ───────────────────────────────────────────

/// Executes the Device Auth -> User Auth -> XSTS/SISU pre-auth chain and writes
/// `device-<xuid>.json` atomically for `xgameruntime.dll`. Returns `(BedrockAccount, device_json_path)`.
pub fn run_xbox_preauth(
    bedrock_data_dir: &Path,
    msa_access_token: &str,
    msa_refresh_token: &str,
) -> Result<(BedrockAccount, PathBuf), String> {
    if msa_access_token.trim().is_empty() {
        return Err("Missing Microsoft access token for Xbox pre-auth.".to_string());
    }

    let (signing_key, device_id) = load_or_create_device_identity(bedrock_data_dir)?;
    let (x, y, d) = extract_ec_coords(&signing_key)?;
    let ecc_blob_b64 = BASE64.encode(build_bcrypt_ecc_private_blob(&x, &y, &d));

    let proof_key = json!({
        "alg": "ES256",
        "crv": "P-256",
        "kty": "EC",
        "use": "sig",
        "x": BASE64.encode(x),
        "y": BASE64.encode(y),
    });

    // 1. Device Auth
    let (dev_status, dev_json) = xbl_post(
        &signing_key,
        XBOX_DEVICE_AUTH_URL,
        &json!({
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
            "Properties": {
                "AuthMethod": "ProofOfPossession",
                "Id": device_id,
                "DeviceType": "Win32",
                "Version": "10.0.22631",
                "ProofKey": proof_key,
            },
        }),
    )?;
    if dev_status != 200 {
        return Err(format_xbl_error("Xbox device auth", dev_status, &dev_json));
    }
    let device_token = non_empty_str(&dev_json, "Token")
        .ok_or_else(|| "Xbox device auth response missing Token".to_string())?;
    let device_token_expiry = non_empty_str(&dev_json, "NotAfter").unwrap_or_default();

    // 2. User Auth (RPS t=<access_token>)
    let (usr_status, usr_json) = xbl_post(
        &signing_key,
        XBOX_USER_AUTH_URL,
        &json!({
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("t={}", msa_access_token),
            },
        }),
    )?;
    if usr_status != 200 {
        return Err(format_xbl_error("Xbox user auth", usr_status, &usr_json));
    }
    let user_token = non_empty_str(&usr_json, "Token")
        .ok_or_else(|| "Xbox user auth response missing Token".to_string())?;
    let user_token_expiry = non_empty_str(&usr_json, "NotAfter").unwrap_or_default();

    // Helper for XSTS fallback calls
    let xsts_user = |rp: &str, device_bound: bool| -> Option<Value> {
        let mut props = Map::new();
        props.insert("SandboxId".to_string(), json!("RETAIL"));
        props.insert("UserTokens".to_string(), json!([user_token]));
        if device_bound {
            props.insert("DeviceToken".to_string(), json!(device_token));
            props.insert("ProofKey".to_string(), proof_key.clone());
        }
        let Ok((status, payload)) = xbl_post(
            &signing_key,
            XBOX_XSTS_AUTH_URL,
            &json!({
                "RelyingParty": rp,
                "TokenType": "JWT",
                "Properties": Value::Object(props),
            }),
        ) else {
            return None;
        };
        if status == 200 && payload.get("Token").and_then(|v| v.as_str()).is_some() {
            Some(payload)
        } else {
            None
        }
    };

    // 3. Achievements XSTS (optional)
    let achievements_auth = xsts_user("http://xboxlive.com", false);
    let xsts_usable = achievements_auth.is_some();

    let mut sisu_first_error: Option<String> = None;
    let mut authorize_rp = |rp: &str, label: &str| -> Option<Value> {
        if let Ok((status, sisu_payload)) = xbl_post(
            &signing_key,
            XBOX_SISU_AUTH_URL,
            &json!({
                "AccessToken": format!("t={}", msa_access_token),
                "AppId": BEDROCK_MSA_CLIENT_ID,
                "deviceToken": device_token,
                "Sandbox": "RETAIL",
                "UseModernGamertag": true,
                "SiteName": "user.auth.xboxlive.com",
                "RelyingParty": rp,
                "OfferTermsAcceptance": true,
                "AcceptOffers": true,
                "ProofKey": proof_key,
            }),
        ) {
            if status == 200 {
                if let Some(auth_tok) = sisu_payload.get("AuthorizationToken") {
                    if non_empty_str(auth_tok, "Token").is_some() {
                        return Some(auth_tok.clone());
                    }
                }
            } else if sisu_first_error.is_none() {
                sisu_first_error = Some(format_xbl_error(label, status, &sisu_payload));
            }
        }

        if xsts_usable {
            if let Some(v) = xsts_user(rp, true) {
                return Some(v);
            }
            if let Some(v) = xsts_user(rp, false) {
                return Some(v);
            }
        }
        None
    };

    // 4. Relying parties required by Bedrock GDK
    let xbl_auth = match authorize_rp("http://xboxlive.com", "Xbox profile auth") {
        Some(v) => v,
        None => {
            return Err(sisu_first_error
                .unwrap_or_else(|| "Failed to authorize Xbox Live profile token".to_string()));
        }
    };
    let pf_auth = match authorize_rp("https://b980a380.minecraft.playfabapi.com/", "PlayFab auth") {
        Some(v) => v,
        None => {
            return Err(sisu_first_error
                .unwrap_or_else(|| "Failed to authorize Minecraft PlayFab token".to_string()));
        }
    };
    let mp_auth = match authorize_rp("https://multiplayer.minecraft.net/", "Multiplayer auth") {
        Some(v) => v,
        None => {
            return Err(sisu_first_error
                .unwrap_or_else(|| "Failed to authorize Minecraft Multiplayer token".to_string()));
        }
    };
    let realms_auth = match authorize_rp("https://pocket.realms.minecraft.net/", "Realms auth") {
        Some(v) => v,
        None => {
            return Err(sisu_first_error
                .unwrap_or_else(|| "Failed to authorize Minecraft Realms token".to_string()));
        }
    };
    let lic_auth = authorize_rp("http://licensing.xboxlive.com", "Licensing auth");

    let xbl_claims = first_xui(&xbl_auth)
        .ok_or_else(|| "Xbox Live profile response missing DisplayClaims.xui".to_string())?;
    let xuid = xbl_claims
        .get("xid")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox Live profile missing XUID (xid)".to_string())?
        .to_string();
    let gamertag = xbl_claims
        .get("gtg")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox Live profile missing Gamertag (gtg)".to_string())?
        .to_string();
    let modern_gamertag = xbl_claims
        .get("umg")
        .or_else(|| xbl_claims.get("mgt"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut out = Map::new();
    out.insert("device_id".to_string(), json!(device_id));
    out.insert("ecc_private_blob_b64".to_string(), json!(ecc_blob_b64));
    out.insert("device_token".to_string(), json!(device_token));
    out.insert("device_token_expiry".to_string(), json!(device_token_expiry));
    out.insert("user_token".to_string(), json!(user_token));
    out.insert("user_token_expiry".to_string(), json!(user_token_expiry));

    let xbl_token = non_empty_str(&xbl_auth, "Token").unwrap_or_default();
    let xbl_expiry = non_empty_str(&xbl_auth, "NotAfter").unwrap_or_default();
    out.insert("xbl_token".to_string(), json!(xbl_token));
    out.insert("xbl_token_expiry".to_string(), json!(xbl_expiry));
    out.insert("xbl_xuid".to_string(), json!(xuid));
    out.insert("xbl_gamertag".to_string(), json!(gamertag));
    if let Some(agg) = xbl_claims.get("agg").and_then(|v| v.as_str()) {
        out.insert("xbl_age_group".to_string(), json!(agg));
    }
    if let Some(uhs) = xbl_claims.get("uhs").and_then(|v| v.as_str()) {
        out.insert("xbl_uhs".to_string(), json!(uhs));
    }
    for (claim_key, out_key) in [
        ("mgt", "xbl_modern_gamertag"),
        ("mgs", "xbl_modern_gamertag_suffix"),
        ("umg", "xbl_unique_modern_gamertag"),
    ] {
        if let Some(val) = xbl_claims.get(claim_key).and_then(|v| v.as_str()) {
            out.insert(out_key.to_string(), json!(val));
        }
    }
    if let Some(prv_raw) = xbl_claims.get("prv") {
        let canonical = normalize_xbl_privileges(prv_raw).unwrap_or_default();
        out.insert("xbl_privileges".to_string(), json!(canonical));
    }

    // PlayFab SISU token
    out.insert(
        "sisu_rp".to_string(),
        json!("https://b980a380.minecraft.playfabapi.com/"),
    );
    out.insert(
        "sisu_token".to_string(),
        json!(non_empty_str(&pf_auth, "Token").unwrap_or_default()),
    );
    out.insert(
        "sisu_uhs".to_string(),
        json!(first_xui(&pf_auth)
            .and_then(|x| x.get("uhs"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()),
    );
    let sisu_expiry = non_empty_str(&pf_auth, "NotAfter").unwrap_or_default();
    out.insert("sisu_expiry".to_string(), json!(sisu_expiry));

    // Multiplayer token
    out.insert(
        "mp_rp".to_string(),
        json!("https://multiplayer.minecraft.net/"),
    );
    out.insert(
        "mp_token".to_string(),
        json!(non_empty_str(&mp_auth, "Token").unwrap_or_default()),
    );
    out.insert(
        "mp_uhs".to_string(),
        json!(first_xui(&mp_auth)
            .and_then(|x| x.get("uhs"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()),
    );
    let mp_expiry = non_empty_str(&mp_auth, "NotAfter").unwrap_or_default();
    out.insert("mp_expiry".to_string(), json!(mp_expiry));

    // Realms token
    out.insert(
        "realms_rp".to_string(),
        json!("https://pocket.realms.minecraft.net/"),
    );
    out.insert(
        "realms_token".to_string(),
        json!(non_empty_str(&realms_auth, "Token").unwrap_or_default()),
    );
    out.insert(
        "realms_uhs".to_string(),
        json!(first_xui(&realms_auth)
            .and_then(|x| x.get("uhs"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()),
    );
    let realms_expiry = non_empty_str(&realms_auth, "NotAfter").unwrap_or_default();
    out.insert("realms_expiry".to_string(), json!(realms_expiry));

    // Licensing token (optional if SISU/XSTS returned it)
    if let Some(ref lic) = lic_auth {
        out.insert("lic_rp".to_string(), json!("http://licensing.xboxlive.com"));
        out.insert(
            "lic_token".to_string(),
            json!(non_empty_str(lic, "Token").unwrap_or_default()),
        );
        out.insert(
            "lic_uhs".to_string(),
            json!(first_xui(lic)
                .and_then(|x| x.get("uhs"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()),
        );
        out.insert(
            "lic_expiry".to_string(),
            json!(non_empty_str(lic, "NotAfter").unwrap_or_default()),
        );
    }

    // Achievements XSTS token (optional)
    if let Some(ref ach) = achievements_auth {
        if let (Some(tok), Some(uhs), Some(exp)) = (
            non_empty_str(ach, "Token"),
            first_xui(ach)
                .and_then(|x| x.get("uhs"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty()),
            non_empty_str(ach, "NotAfter"),
        ) {
            out.insert("achievements_token".to_string(), json!(tok));
            out.insert("achievements_uhs".to_string(), json!(uhs));
            out.insert("achievements_expiry".to_string(), json!(exp));
        }
    }

    // Derive decimal Unix timestamp strings consumed by WineGDK's xgameruntime.dll
    for (iso_key, epoch_key) in [
        ("user_token_expiry", "user_token_expiry_epoch"),
        ("xbl_token_expiry", "xbl_token_expiry_epoch"),
        ("achievements_expiry", "achievements_expiry_epoch"),
        ("sisu_expiry", "sisu_expiry_epoch"),
        ("mp_expiry", "mp_expiry_epoch"),
        ("realms_expiry", "realms_expiry_epoch"),
        ("lic_expiry", "lic_expiry_epoch"),
    ] {
        if let Some(raw_iso) = out.get(iso_key).and_then(|v| v.as_str()) {
            if let Some(epoch) = parse_xbox_expiry_epoch(raw_iso) {
                out.insert(epoch_key.to_string(), json!(epoch.to_string()));
            }
        }
    }

    out.insert("obtained".to_string(), json!(now_secs()));

    let payload = Value::Object(out);
    if !validate_preauth_payload(&payload, 60) {
        return Err("Xbox Live returned an incomplete or expired token chain.".to_string());
    }

    let device_path = preauth_device_path(bedrock_data_dir, &xuid);
    let serialized = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("Failed to serialize preauth payload: {}", e))?;
    atomic_write_private(&device_path, &serialized)?;

    let account = BedrockAccount {
        gamertag,
        xuid,
        refresh_token: msa_refresh_token.to_string(),
        modern_gamertag,
        last_authenticated: now_secs(),
    };

    Ok((account, device_path))
}

/// Completes a fresh sign-in after obtaining `(access_token, refresh_token)`.
pub fn complete_bedrock_login(
    bedrock_data_dir: &Path,
    access_token: &str,
    refresh_token: &str,
) -> Result<BedrockAccount, String> {
    let (account, _) = run_xbox_preauth(bedrock_data_dir, access_token, refresh_token)?;
    Ok(account)
}

/// Prepares a valid Xbox Live pre-auth `device-<xuid>.json` file before launching Bedrock.
/// Reuses the cached pre-auth file if >= 30 minutes of lifetime remain; otherwise refreshes tokens.
pub fn prepare_bedrock_session(
    bedrock_data_dir: &Path,
    account: &BedrockAccount,
) -> Result<(BedrockAccount, PathBuf), String> {
    let cached_path = preauth_device_path(bedrock_data_dir, &account.xuid);
    if cached_path.is_file() {
        if let Ok(content) = fs::read_to_string(&cached_path) {
            if let Ok(val) = serde_json::from_str::<Value>(&content) {
                if validate_preauth_payload(&val, PREAUTH_REUSE_MARGIN_SECS) {
                    return Ok((account.clone(), cached_path));
                }
            }
        }
    }

    let (access_token, next_refresh) = refresh_bedrock_ms_token(&account.refresh_token)
        .map_err(|e| format!("Microsoft session refresh failed: {}", e))?;
    run_xbox_preauth(bedrock_data_dir, &access_token, &next_refresh)
}

// ─── Config Helpers ──────────────────────────────────────────────────────────

pub fn get_active_bedrock_account(config: &Config) -> Option<&BedrockAccount> {
    if let Some(ref xuid) = config.active_bedrock_account_xuid {
        config.bedrock_accounts.iter().find(|a| &a.xuid == xuid)
    } else {
        config.bedrock_accounts.first()
    }
}

pub fn add_bedrock_account(config: &mut Config, account: BedrockAccount) {
    config.bedrock_accounts.retain(|a| a.xuid != account.xuid);
    let xuid = account.xuid.clone();
    config.bedrock_accounts.push(account);
    if config.active_bedrock_account_xuid.is_none() {
        config.active_bedrock_account_xuid = Some(xuid);
    }
}

pub fn switch_bedrock_account(config: &mut Config, xuid: &str) -> Result<(), String> {
    if config.bedrock_accounts.iter().any(|a| a.xuid == xuid) {
        config.active_bedrock_account_xuid = Some(xuid.to_string());
        Ok(())
    } else {
        Err("Bedrock account not found".to_string())
    }
}

pub fn remove_bedrock_account(config: &mut Config, xuid: &str) {
    config.bedrock_accounts.retain(|a| a.xuid != xuid);
    if config.active_bedrock_account_xuid.as_deref() == Some(xuid) {
        config.active_bedrock_account_xuid =
            config.bedrock_accounts.first().map(|a| a.xuid.clone());
    }
}

pub fn purge_bedrock_preauth(bedrock_data_dir: &Path, xuid: &str) {
    let path = preauth_device_path(bedrock_data_dir, xuid);
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bcrypt_ecc_private_blob_format() {
        let x = [0x11u8; 32];
        let y = [0x22u8; 32];
        let d = [0x33u8; 32];
        let blob = build_bcrypt_ecc_private_blob(&x, &y, &d);

        assert_eq!(blob.len(), 104);
        assert_eq!(u32::from_le_bytes(blob[0..4].try_into().unwrap()), 0x32534345);
        assert_eq!(u32::from_le_bytes(blob[4..8].try_into().unwrap()), 32);
        assert_eq!(&blob[8..40], &x);
        assert_eq!(&blob[40..72], &y);
        assert_eq!(&blob[72..104], &d);
    }

    #[test]
    fn test_sign_xbox_request_wire_format() {
        let signing_key = SigningKey::random(&mut OsRng);
        let encoded = sign_xbox_request_at(
            &signing_key,
            "POST",
            "/device/authenticate",
            br#"{"test":1}"#,
            1_700_000_000,
        );
        let raw = BASE64.decode(encoded).unwrap();
        assert_eq!(raw.len(), 76);
        assert_eq!(u32::from_be_bytes(raw[0..4].try_into().unwrap()), 1);
        let expected_ft = ((1_700_000_000u128 + WINDOWS_EPOCH_OFFSET_SECS) * 10_000_000) as u64;
        assert_eq!(u64::from_be_bytes(raw[4..12].try_into().unwrap()), expected_ft);
    }

    #[test]
    fn test_normalize_xbl_privileges() {
        assert_eq!(
            normalize_xbl_privileges(&json!("254 190 254, 185")),
            Some("185 190 254".to_string())
        );
        assert_eq!(
            normalize_xbl_privileges(&json!([254, "190", "invalid", true])),
            Some("190 254".to_string())
        );
        assert_eq!(normalize_xbl_privileges(&json!("")), None);
    }

    #[test]
    fn test_parse_xbox_expiry_epoch() {
        let epoch = parse_xbox_expiry_epoch("2026-11-29T18:00:00.1234567Z");
        assert!(epoch.is_some());
        assert_eq!(
            parse_xbox_expiry_epoch("1970-01-01T00:01:00Z"),
            Some(60)
        );
    }
}
