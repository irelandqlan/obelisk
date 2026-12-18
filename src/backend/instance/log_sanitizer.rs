use crate::backend::auth::microsoft::Account;
use crate::config::Config;

const DUMMY_UUID: &str = "00000000-0000-0000-0000-000000000000";
const DUMMY_UUID_COMPACT: &str = "00000000000000000000000000000000";

/// Redacts sensitive values (tokens, client IDs, account info, home paths, and
/// socket IPs) from launch console logs so they can be viewed or shared safely.
#[derive(Debug, Clone, Default)]
pub struct LogSanitizer {
    /// Exact (literal) replacements applied before pattern matching, sorted
    /// longest-first so longer paths/tokens take precedence over substrings.
    exact_replacements: Vec<ExactRule>,
}

#[derive(Debug, Clone)]
struct ExactRule {
    needle: String,
    replacement: &'static str,
    case_insensitive: bool,
    word_boundary: bool,
}

impl LogSanitizer {
    /// Build a sanitizer from the current launcher config, an optional extra
    /// account (e.g., freshly refreshed before config is updated on the UI
    /// thread), and the current process's home directory.
    pub fn from_config(config: &Config, extra_account: Option<&Account>) -> Self {
        let mut sanitizer = Self::default();

        sanitizer.add_secret(crate::config::DEFAULT_MICROSOFT_CLIENT_ID, "<CLIENT_ID>", true);
        sanitizer.add_secret(config.effective_microsoft_client_id(), "<CLIENT_ID>", true);

        for account in &config.accounts {
            sanitizer.add_account(account);
        }
        if let Some(account) = extra_account {
            sanitizer.add_account(account);
        }

        if let Some(home) = detect_home_dir() {
            sanitizer.add_home_dir(&home);
        }

        sanitizer.finalize();
        sanitizer
    }

    /// Add an explicit client ID (e.g. resolved fallback client ID).
    pub fn add_client_id(&mut self, client_id: &str) {
        self.add_secret(client_id, "<CLIENT_ID>", true);
        self.finalize();
    }

    fn add_account(&mut self, account: &Account) {
        self.add_secret(&account.access_token, "<ACCESS_TOKEN>", false);
        self.add_secret(&account.refresh_token, "<REFRESH_TOKEN>", false);

        let uuid = account.uuid.trim();
        if !uuid.is_empty()
            && !uuid.eq_ignore_ascii_case(DUMMY_UUID)
            && !uuid.eq_ignore_ascii_case(DUMMY_UUID_COMPACT)
        {
            self.add_rule(uuid, "<UUID>", true, false);
            let compact = uuid.replace('-', "");
            if compact.len() >= 16 && compact != uuid {
                self.add_rule(&compact, "<UUID>", true, false);
            }
        }

        let username = account.username.trim();
        if username.len() >= 2 && !username.eq_ignore_ascii_case("Player") {
            self.add_rule(username, "<USERNAME>", false, true);
        }
    }

    fn add_secret(&mut self, value: &str, replacement: &'static str, case_insensitive: bool) {
        let trimmed = value.trim();
        // Avoid replacing tiny placeholders like "0" in offline mode.
        if trimmed.len() >= 4 {
            self.add_rule(trimmed, replacement, case_insensitive, false);
        }
    }

    fn add_home_dir(&mut self, home: &str) {
        let trimmed = home.trim_end_matches('/');
        if trimmed.len() > 1 {
            self.add_rule(trimmed, "~", false, false);
        }
    }

    fn add_rule(
        &mut self,
        needle: &str,
        replacement: &'static str,
        case_insensitive: bool,
        word_boundary: bool,
    ) {
        if self.exact_replacements.iter().any(|r| {
            r.needle == needle
                && r.replacement == replacement
                && r.case_insensitive == case_insensitive
                && r.word_boundary == word_boundary
        }) {
            return;
        }
        self.exact_replacements.push(ExactRule {
            needle: needle.to_string(),
            replacement,
            case_insensitive,
            word_boundary,
        });
    }

    fn finalize(&mut self) {
        // Longest needles first so e.g. `/home/alice` is replaced before `alice`.
        self.exact_replacements
            .sort_by(|a, b| b.needle.len().cmp(&a.needle.len()));
    }

    /// Sanitize a log chunk (one or more lines).
    pub fn sanitize(&self, input: &str) -> String {
        let mut text = input.to_string();

        // 1. Exact value replacements (known tokens, client IDs, UUIDs, home dir, usernames)
        for rule in &self.exact_replacements {
            text = apply_exact_rule(&text, rule);
        }

        // 2. Pattern-based redaction for anything not covered by exact values
        text = redact_jwts(&text);
        text = redact_session_id(&text);
        text = redact_token_prefix(&text);
        text = redact_setting_user(&text);
        text = redact_cli_flags(&text);
        text = redact_bearer_tokens(&text);
        text = redact_key_value_secrets(&text);
        text = redact_socket_ips(&text);

        text
    }
}

fn detect_home_dir() -> Option<String> {
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return Some(home);
        }
    }
    directories::BaseDirs::new().map(|d| d.home_dir().to_string_lossy().to_string())
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn apply_exact_rule(input: &str, rule: &ExactRule) -> String {
    if rule.needle.is_empty() || input.len() < rule.needle.len() {
        return input.to_string();
    }

    if !rule.case_insensitive && !rule.word_boundary {
        return input.replace(&rule.needle, rule.replacement);
    }

    let bytes = input.as_bytes();
    let needle_bytes = rule.needle.as_bytes();
    let needle_len = needle_bytes.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i + needle_len <= bytes.len() {
        // Ensure we only match on valid UTF-8 char boundaries
        if !input.is_char_boundary(i) || !input.is_char_boundary(i + needle_len) {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        let matched = if rule.case_insensitive {
            bytes[i..i + needle_len].eq_ignore_ascii_case(needle_bytes)
        } else {
            &bytes[i..i + needle_len] == needle_bytes
        };

        if matched {
            let boundary_ok = if rule.word_boundary {
                let left_ok = i == 0 || !is_word_byte(bytes[i - 1]);
                let right_ok =
                    i + needle_len == bytes.len() || !is_word_byte(bytes[i + needle_len]);
                left_ok && right_ok
            } else {
                true
            };

            if boundary_ok {
                out.push_str(rule.replacement);
                i += needle_len;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    if i < bytes.len() {
        out.push_str(&input[i..]);
    }
    out
}

fn is_base64url_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Redacts 3-part JWT tokens (e.g. `eyJ... . ... . ...`).
fn redact_jwts(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + 3 <= bytes.len() && &bytes[i..i + 3] == b"eyJ" {
            let mut j = i;
            let mut dots = 0usize;
            let mut seg_len = 0usize;
            let mut valid = true;

            while j < bytes.len() {
                let b = bytes[j];
                if is_base64url_byte(b) {
                    seg_len += 1;
                    j += 1;
                } else if b == b'.' && dots < 2 {
                    if seg_len == 0 {
                        valid = false;
                        break;
                    }
                    dots += 1;
                    seg_len = 0;
                    j += 1;
                } else {
                    break;
                }
            }

            if valid && dots == 2 && seg_len > 0 && (j - i) >= 30 {
                out.push_str("<ACCESS_TOKEN>");
                i = j;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_value_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b')' | b']' | b'}' | b',' | b'"' | b'\'' | b';' | b'&')
}

/// Redacts `(Session ID is ...)` lines from Minecraft.
fn redact_session_id(input: &str) -> String {
    const PREFIX: &[u8] = b"session id is ";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + PREFIX.len() <= bytes.len()
            && bytes[i..i + PREFIX.len()].eq_ignore_ascii_case(PREFIX)
        {
            out.push_str(&input[i..i + PREFIX.len()]);
            i += PREFIX.len();
            let start = i;
            while i < bytes.len() && !is_value_delim(bytes[i]) {
                i += 1;
            }
            if i > start {
                out.push_str("<SESSION_ID>");
            }
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts `token:<value>` strings (e.g. legacy Minecraft session tokens).
fn redact_token_prefix(input: &str) -> String {
    const PREFIX: &[u8] = b"token:";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + PREFIX.len() <= bytes.len()
            && bytes[i..i + PREFIX.len()].eq_ignore_ascii_case(PREFIX)
            && (i == 0 || !is_word_byte(bytes[i - 1]))
        {
            let val_start = i + PREFIX.len();
            let mut j = val_start;
            while j < bytes.len() && !is_value_delim(bytes[j]) {
                j += 1;
            }
            let val = &input[val_start..j];
            if !val.is_empty() && !val.starts_with('<') {
                out.push_str(&input[i..val_start]);
                out.push_str("<ACCESS_TOKEN>");
                i = j;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts `Setting user: <username>` lines logged by Minecraft at startup.
fn redact_setting_user(input: &str) -> String {
    const PREFIX: &[u8] = b"setting user:";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + PREFIX.len() <= bytes.len()
            && bytes[i..i + PREFIX.len()].eq_ignore_ascii_case(PREFIX)
        {
            out.push_str(&input[i..i + PREFIX.len()]);
            i += PREFIX.len();
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                out.push(bytes[i] as char);
                i += 1;
            }
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            let val = input[start..i].trim_end();
            if !val.is_empty() {
                out.push_str("<USERNAME>");
            }
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts sensitive CLI flags like `--accessToken`, `--uuid`, `--username`,
/// `--clientId`, `--xuid`, `--refreshToken`, `--session` in both space/equals
/// format and Java `Arrays.toString()` comma-separated format.
fn redact_cli_flags(input: &str) -> String {
    const FLAGS: &[(&[u8], &str)] = &[
        (b"--accesstoken", "<ACCESS_TOKEN>"),
        (b"--refreshtoken", "<REFRESH_TOKEN>"),
        (b"--clientid", "<CLIENT_ID>"),
        (b"--username", "<USERNAME>"),
        (b"--uuid", "<UUID>"),
        (b"--xuid", "<XUID>"),
        (b"--session", "<SESSION_ID>"),
    ];

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'-' && (i == 0 || !is_word_byte(bytes[i - 1])) {
            let mut matched_flag: Option<(&[u8], &str)> = None;
            for &(flag, placeholder) in FLAGS {
                if i + flag.len() <= bytes.len()
                    && bytes[i..i + flag.len()].eq_ignore_ascii_case(flag)
                {
                    let after = i + flag.len();
                    if after == bytes.len() || !is_word_byte(bytes[after]) {
                        matched_flag = Some((flag, placeholder));
                        break;
                    }
                }
            }

            if let Some((flag, placeholder)) = matched_flag {
                let flag_end = i + flag.len();
                let mut sep_end = flag_end;

                // Accept `=`, `, ` (Java list formatting), or horizontal whitespace
                if sep_end < bytes.len() && bytes[sep_end] == b'=' {
                    sep_end += 1;
                } else if sep_end < bytes.len() && bytes[sep_end] == b',' {
                    sep_end += 1;
                    while sep_end < bytes.len()
                        && (bytes[sep_end] == b' ' || bytes[sep_end] == b'\t')
                    {
                        sep_end += 1;
                    }
                } else if sep_end < bytes.len()
                    && (bytes[sep_end] == b' ' || bytes[sep_end] == b'\t')
                {
                    while sep_end < bytes.len()
                        && (bytes[sep_end] == b' ' || bytes[sep_end] == b'\t')
                    {
                        sep_end += 1;
                    }
                } else {
                    out.push_str(&input[i..flag_end]);
                    i = flag_end;
                    continue;
                }

                // Consume optional quote around the value
                let (val_start, val_end, has_quote, quote_char) = if sep_end < bytes.len()
                    && (bytes[sep_end] == b'"' || bytes[sep_end] == b'\'')
                {
                    let q = bytes[sep_end];
                    let mut j = sep_end + 1;
                    while j < bytes.len() && bytes[j] != q && bytes[j] != b'\n' {
                        j += 1;
                    }
                    (sep_end + 1, j, true, q)
                } else {
                    let mut j = sep_end;
                    while j < bytes.len() && !is_value_delim(bytes[j]) {
                        j += 1;
                    }
                    (sep_end, j, false, 0)
                };

                let val = &input[val_start..val_end];
                if !val.is_empty() && !val.starts_with("--") {
                    out.push_str(&input[i..sep_end]);
                    if has_quote {
                        out.push(quote_char as char);
                        out.push_str(placeholder);
                        if val_end < bytes.len() && bytes[val_end] == quote_char {
                            out.push(quote_char as char);
                            i = val_end + 1;
                        } else {
                            i = val_end;
                        }
                    } else {
                        out.push_str(placeholder);
                        i = val_end;
                    }
                    continue;
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts `Bearer <token>` authorization headers/strings.
fn redact_bearer_tokens(input: &str) -> String {
    const PREFIX: &[u8] = b"bearer ";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + PREFIX.len() <= bytes.len()
            && bytes[i..i + PREFIX.len()].eq_ignore_ascii_case(PREFIX)
            && (i == 0 || !is_word_byte(bytes[i - 1]))
        {
            let val_start = i + PREFIX.len();
            let mut j = val_start;
            while j < bytes.len() && !is_value_delim(bytes[j]) {
                j += 1;
            }
            if j > val_start {
                out.push_str(&input[i..val_start]);
                out.push_str("<ACCESS_TOKEN>");
                i = j;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts key=value and JSON "key": "value" pairs for sensitive fields.
fn redact_key_value_secrets(input: &str) -> String {
    const KEYS: &[(&[u8], &str)] = &[
        (b"access_token", "<ACCESS_TOKEN>"),
        (b"accesstoken", "<ACCESS_TOKEN>"),
        (b"refresh_token", "<REFRESH_TOKEN>"),
        (b"refreshtoken", "<REFRESH_TOKEN>"),
        (b"client_secret", "<CLIENT_SECRET>"),
        (b"clientsecret", "<CLIENT_SECRET>"),
        (b"client_id", "<CLIENT_ID>"),
        (b"clientid", "<CLIENT_ID>"),
        (b"identitytoken", "<ACCESS_TOKEN>"),
        (b"rps_ticket", "<ACCESS_TOKEN>"),
        (b"rpsticket", "<ACCESS_TOKEN>"),
        (b"auth_xuid", "<XUID>"),
        (b"xuid", "<XUID>"),
    ];

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let mut matched_key: Option<(&[u8], &str)> = None;
        if i == 0 || !is_word_byte(bytes[i - 1]) {
            for &(key, placeholder) in KEYS {
                if i + key.len() <= bytes.len()
                    && bytes[i..i + key.len()].eq_ignore_ascii_case(key)
                {
                    let after = i + key.len();
                    if after < bytes.len() && !is_word_byte(bytes[after]) {
                        matched_key = Some((key, placeholder));
                        break;
                    }
                }
            }
        }

        if let Some((key, placeholder)) = matched_key {
            let mut j = i + key.len();
            // Optional closing quote after JSON key
            if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                j += 1;
            }
            // Optional horizontal whitespace before separator
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            // Must have `=` or `:`
            if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                j += 1;
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    j += 1;
                }
                let sep_end = j;
                let (val_start, val_end, has_quote, quote_char) = if sep_end < bytes.len()
                    && (bytes[sep_end] == b'"' || bytes[sep_end] == b'\'')
                {
                    let q = bytes[sep_end];
                    let mut k = sep_end + 1;
                    while k < bytes.len() && bytes[k] != q && bytes[k] != b'\n' {
                        k += 1;
                    }
                    (sep_end + 1, k, true, q)
                } else {
                    let mut k = sep_end;
                    while k < bytes.len() && !is_value_delim(bytes[k]) {
                        k += 1;
                    }
                    (sep_end, k, false, 0)
                };

                let val = &input[val_start..val_end];
                if !val.is_empty()
                    && !val.eq_ignore_ascii_case("null")
                    && !val.eq_ignore_ascii_case("none")
                {
                    out.push_str(&input[i..sep_end]);
                    if has_quote {
                        out.push(quote_char as char);
                        out.push_str(placeholder);
                        if val_end < bytes.len() && bytes[val_end] == quote_char {
                            out.push(quote_char as char);
                            i = val_end + 1;
                        } else {
                            i = val_end;
                        }
                    } else {
                        out.push_str(placeholder);
                        i = val_end;
                    }
                    continue;
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Redacts Minecraft socket IP patterns like `[/192.168.1.10:54321]` -> `[/<IP>]`.
fn redact_socket_ips(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + 2 < bytes.len() && bytes[i] == b'[' && bytes[i + 1] == b'/' {
            let mut j = i + 2;
            let mut has_colon = false;
            let mut has_digit = false;
            while j < bytes.len()
                && (bytes[j].is_ascii_hexdigit() || bytes[j] == b'.' || bytes[j] == b':')
            {
                if bytes[j] == b':' {
                    has_colon = true;
                }
                if bytes[j].is_ascii_digit() {
                    has_digit = true;
                }
                j += 1;
            }
            if has_colon && has_digit && j < bytes.len() && bytes[j] == b']' && (j - (i + 2)) >= 5 {
                out.push_str("[/<IP>]");
                i = j + 1;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::auth::microsoft::AccountType;

    fn sample_config() -> Config {
        let mut cfg = Config::default();
        cfg.microsoft_client_id = Some("12345678-aaaa-bbbb-cccc-000011112222".to_string());
        cfg.accounts.push(Account {
            username: "TestPlayer".to_string(),
            uuid: "550e8400-e29b-41d4-a716-446655440000".to_string(),
            access_token: "super_secret_access_token_xyz".to_string(),
            refresh_token: "super_secret_refresh_token_abc".to_string(),
            token_expiry: 9999999999,
            account_type: AccountType::Microsoft,
        });
        cfg
    }

    #[test]
    fn redacts_account_and_client_id_exact_matches() {
        let mut sanitizer = LogSanitizer::from_config(&sample_config(), None);
        sanitizer.add_home_dir("/home/alice");
        sanitizer.finalize();

        let raw = "Launching for TestPlayer (550e8400-e29b-41d4-a716-446655440000 / 550E8400E29B41D4A716446655440000)\n\
                   client=12345678-aaaa-bbbb-cccc-000011112222 token=super_secret_access_token_xyz\n\
                   refresh=super_secret_refresh_token_abc\n\
                   dir=/home/alice/.local/share/obelisk/instances/Test\n";
        let clean = sanitizer.sanitize(raw);

        assert!(!clean.contains("TestPlayer"));
        assert!(!clean.contains("550e8400"));
        assert!(!clean.contains("550E8400"));
        assert!(!clean.contains("12345678-aaaa-bbbb-cccc-000011112222"));
        assert!(!clean.contains("super_secret_access_token_xyz"));
        assert!(!clean.contains("super_secret_refresh_token_abc"));
        assert!(!clean.contains("/home/alice"));
        assert!(clean.contains("~/.local/share/obelisk/instances/Test"));
    }

    #[test]
    fn redacts_minecraft_and_loader_log_patterns() {
        let sanitizer = LogSanitizer::default();

        let raw = "[12:00:00] [main/INFO]: Setting user: Notch\n\
                   [12:00:00] [main/INFO]: (Session ID is token:abc123def:99887766)\n\
                   Args: [--username, Notch, --version, 1.21.4, --uuid, aaaa-bbbb, --accessToken, secret_tok, --clientId, cid_999, --xuid, 2535412345]\n\
                   Header: Bearer my.secret.token\n\
                   JSON: {\"client_id\": \"my-cid\", \"refresh_token\": \"my-rt\", \"access_token\": \"my-at\"}\n\
                   JWT: eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U\n\
                   [12:00:05] [Server thread/INFO]: Notch[/192.168.1.42:54321] logged in\n";

        let clean = sanitizer.sanitize(raw);

        assert!(clean.contains("Setting user: <USERNAME>"));
        assert!(clean.contains("(Session ID is <SESSION_ID>)"));
        assert!(clean.contains("--username, <USERNAME>"));
        assert!(clean.contains("--version, 1.21.4"));
        assert!(clean.contains("--uuid, <UUID>"));
        assert!(clean.contains("--accessToken, <ACCESS_TOKEN>"));
        assert!(clean.contains("--clientId, <CLIENT_ID>"));
        assert!(clean.contains("--xuid, <XUID>"));
        assert!(clean.contains("Bearer <ACCESS_TOKEN>"));
        assert!(clean.contains("\"client_id\": \"<CLIENT_ID>\""));
        assert!(clean.contains("\"refresh_token\": \"<REFRESH_TOKEN>\""));
        assert!(clean.contains("\"access_token\": \"<ACCESS_TOKEN>\""));
        assert!(clean.contains("JWT: <ACCESS_TOKEN>"));
        assert!(clean.contains("[/<IP>] logged in"));
        assert!(!clean.contains("abc123def"));
        assert!(!clean.contains("secret_tok"));
        assert!(!clean.contains("cid_999"));
        assert!(!clean.contains("2535412345"));
        assert!(!clean.contains("192.168.1.42"));
    }

    #[test]
    fn preserves_normal_minecraft_logs_and_versions() {
        let sanitizer = LogSanitizer::default();
        let raw = "[19:36:00] [main/INFO]: Loading Minecraft 1.21.4 with Fabric Loader 0.16.10\n\
                   [19:36:01] [main/INFO]: Java version 21.0.5.11\n";
        assert_eq!(sanitizer.sanitize(raw), raw);
    }

    #[test]
    fn username_respects_word_boundaries() {
        let mut cfg = Config::default();
        cfg.accounts.push(Account {
            username: "mod".to_string(),
            uuid: DUMMY_UUID.to_string(),
            access_token: "0".to_string(),
            refresh_token: String::new(),
            token_expiry: 0,
            account_type: AccountType::Offline,
        });
        let sanitizer = LogSanitizer::from_config(&cfg, None);
        let raw = "Loading modloader with 0 errors for player mod!";
        let clean = sanitizer.sanitize(raw);
        assert_eq!(clean, "Loading modloader with 0 errors for player <USERNAME>!");
    }
}
