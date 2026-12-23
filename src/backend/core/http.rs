use std::sync::LazyLock;
use std::time::Duration;

pub const USER_AGENT: &str = "obelisk-rs (github.com/irelandqlan/obelisk)";

/// Global reusable HTTP client with HTTPS enforcement, connection pooling, and timeouts.
pub static HTTP_CLIENT: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(10)
        .pool_idle_timeout(Duration::from_secs(90))
        .build()
        .expect("Failed to initialize HTTP client")
});

/// Dedicated HTTP client for authentication endpoints (HTTPS-only, no redirects).
pub static AUTH_HTTP_CLIENT: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("Failed to initialize auth HTTP client")
});

/// Dedicated HTTP client for external untrusted images (HTTPS-only, manual redirect validation, shorter timeouts).
pub static EXTERNAL_IMAGE_HTTP_CLIENT: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("Failed to initialize external image HTTP client")
});

/// Returns a reference to the shared blocking HTTP client.
pub fn client() -> &'static reqwest::blocking::Client {
    &HTTP_CLIENT
}

/// Returns a reference to the auth-specific blocking HTTP client (no redirects).
pub fn auth_client() -> &'static reqwest::blocking::Client {
    &AUTH_HTTP_CLIENT
}

/// Returns a reference to the external image HTTP client (HTTPS-only, no auto redirects).
pub fn external_image_client() -> &'static reqwest::blocking::Client {
    &EXTERNAL_IMAGE_HTTP_CLIENT
}
