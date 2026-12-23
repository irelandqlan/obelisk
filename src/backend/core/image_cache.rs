use crate::backend::core::http::external_image_client;
use crate::backend::core::tasks::spawn_io;
use crate::config::Config;
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, ImageFormat, ImageReader, Limits};
use reqwest::Url;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, RwLock};

/// Maximum raw bytes allowed when downloading or reading a cached image.
const MAX_IMAGE_DOWNLOAD_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB
/// Maximum decoded image width or height before downscaling.
const MAX_IMAGE_DIMENSION: u32 = 4096;
/// Maximum allocation allowed inside the image decoder.
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB
/// Maximum redirect hops followed for external image URLs.
const MAX_REDIRECTS: usize = 5;
/// Maximum total decoded RGBA bytes kept in memory.
const MAX_MEMORY_CACHE_BYTES: usize = 64 * 1024 * 1024; // 64 MiB
/// Maximum number of decoded image entries kept in memory.
const MAX_MEMORY_CACHE_ENTRIES: usize = 128;
/// Maximum animation frames decoded from a GIF.
const MAX_GIF_FRAMES: usize = 120;
/// Maximum total decoded RGBA bytes allowed for a single animated GIF.
const MAX_GIF_TOTAL_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
/// Minimum delay between GIF animation frames in milliseconds (matches browser clamping).
const MIN_GIF_FRAME_DELAY_MS: u32 = 20;

#[derive(Clone, Debug)]
pub struct AnimationFrame {
    pub rgba: Vec<u8>,
    pub delay_ms: u32,
}

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
    pub average_color: Option<(u8, u8, u8)>,
    /// Populated for multi-frame animated GIFs; `None` for static images.
    pub frames: Option<Vec<AnimationFrame>>,
}

impl DecodedImage {
    /// Converts the primary (or first) frame RGBA buffer into a GDK texture on the current thread.
    pub fn to_texture(&self) -> gtk::gdk::Texture {
        rgba_to_texture(self.width, self.height, &self.rgba)
    }

    /// Converts all animation frames (if any) into `(Texture, delay_ms)` pairs on the current thread.
    pub fn to_animation_textures(&self) -> Option<Vec<(gtk::gdk::Texture, u32)>> {
        let frames = self.frames.as_ref()?;
        if frames.len() <= 1 {
            return None;
        }
        Some(
            frames
                .iter()
                .map(|f| (rgba_to_texture(self.width, self.height, &f.rgba), f.delay_ms))
                .collect(),
        )
    }

    fn memory_bytes(&self) -> usize {
        let anim_bytes = self
            .frames
            .as_ref()
            .map(|fs| fs.iter().map(|f| f.rgba.len()).sum::<usize>())
            .unwrap_or(0);
        self.rgba.len().saturating_add(anim_bytes)
    }
}

fn rgba_to_texture(width: i32, height: i32, rgba: &[u8]) -> gtk::gdk::Texture {
    let gbytes = gtk::glib::Bytes::from(rgba);
    let mem_tex = gtk::gdk::MemoryTexture::new(
        width,
        height,
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &gbytes,
        (width * 4) as usize,
    );
    use adw::prelude::Cast;
    mem_tex.upcast()
}

struct CachedEntry {
    image: DecodedImage,
    last_used: u64,
}

#[derive(Default)]
struct MemoryCache {
    entries: HashMap<String, CachedEntry>,
    total_bytes: usize,
    tick: u64,
}

impl MemoryCache {
    fn get(&mut self, key: &str) -> Option<DecodedImage> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.last_used = self.tick;
        Some(entry.image.clone())
    }

    fn insert(&mut self, key: String, image: DecodedImage) {
        let entry_bytes = image.memory_bytes();
        if entry_bytes > MAX_MEMORY_CACHE_BYTES {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.image.memory_bytes());
        }

        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.entries.insert(
            key,
            CachedEntry {
                image,
                last_used: tick,
            },
        );
        self.total_bytes = self.total_bytes.saturating_add(entry_bytes);

        while self.entries.len() > MAX_MEMORY_CACHE_ENTRIES
            || self.total_bytes > MAX_MEMORY_CACHE_BYTES
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.image.memory_bytes());
            }
        }
    }
}

type Listener = Box<dyn FnOnce(Option<DecodedImage>) + Send + 'static>;

struct ImageCacheState {
    memory_cache: RwLock<MemoryCache>,
    in_flight: Mutex<HashSet<String>>,
    listeners: Mutex<HashMap<String, Vec<Listener>>>,
}

static CACHE_STATE: LazyLock<ImageCacheState> = LazyLock::new(|| ImageCacheState {
    memory_cache: RwLock::new(MemoryCache::default()),
    in_flight: Mutex::new(HashSet::new()),
    listeners: Mutex::new(HashMap::new()),
});

/// Returns the on-disk cache directory for downloaded textures and images.
pub fn get_texture_cache_dir() -> PathBuf {
    let dir = Config::get_cache_dir().join("textures");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Generates a deterministic filename for a given URL based on its SHA-256 hash.
fn cache_key(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    hex::encode(hasher.finalize())
}

fn memory_cache_key(url: &str, max_dim: Option<u32>) -> String {
    match max_dim {
        Some(dim) => format!("{}#max={}", url, dim),
        None => url.to_string(),
    }
}

/// Computes the average RGB color of non-transparent pixels (useful for backdrop tinting).
fn calculate_average_color(rgba: &image::RgbaImage) -> Option<(u8, u8, u8)> {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count = 0u64;

    for pixel in rgba.pixels() {
        if pixel[3] > 30 {
            r_sum += pixel[0] as u64;
            g_sum += pixel[1] as u64;
            b_sum += pixel[2] as u64;
            count += 1;
        }
    }

    if count > 0 {
        Some((
            (r_sum / count) as u8,
            (g_sum / count) as u8,
            (b_sum / count) as u8,
        ))
    } else {
        None
    }
}

/// Returns `true` if `ip` is loopback, private, link-local, multicast, unspecified,
/// or otherwise non-routable on the public internet.
fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_ipv4(v4),
        IpAddr::V6(v6) => is_non_public_ipv6(v6),
    }
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Current network (0.0.0.0/8)
        || a == 0
        // Carrier-grade NAT (100.64.0.0/10)
        || (a == 100 && (64..=127).contains(&b))
        // Benchmarking (198.18.0.0/15)
        || (a == 198 && (b == 18 || b == 19))
        // Reserved (240.0.0.0/4)
        || a >= 240
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(mapped);
    }
    let segs = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique local (fc00::/7)
        || (segs[0] & 0xfe00) == 0xfc00
        // Link-local (fe80::/10)
        || (segs[0] & 0xffc0) == 0xfe80
        // Documentation (2001:db8::/32)
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
}

/// Validates that an image URL is HTTPS with a public host (blocking literal private/local IPs).
fn validate_image_url_syntax(raw_url: &str) -> Result<Url, String> {
    let url = Url::parse(raw_url).map_err(|e| format!("Invalid image URL: {}", e))?;
    if url.scheme() != "https" {
        return Err("Only HTTPS image URLs are allowed".to_string());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "Image URL is missing a host".to_string())?;
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".localhost") {
        return Err("Localhost image URLs are blocked".to_string());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err("Non-public IP image URLs are blocked".to_string());
        }
    }
    Ok(url)
}

/// Resolves the URL's host and rejects it if any resolved address is non-public.
fn validate_image_url_with_dns(raw_url: &str) -> Result<Url, String> {
    let url = validate_image_url_syntax(raw_url)?;
    let host = url.host_str().unwrap_or_default();
    let port = url.port_or_known_default().unwrap_or(443);

    // If host is already a literal IP, syntax validation already checked it.
    if host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok() {
        return Ok(url);
    }

    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed: {}", e))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if is_non_public_ip(addr.ip()) {
            return Err("Image host resolved to a non-public IP address".to_string());
        }
    }
    if !saw_any {
        return Err("Image host did not resolve to any address".to_string());
    }
    Ok(url)
}

fn is_allowed_content_type(content_type: Option<&str>) -> bool {
    let Some(ct) = content_type else {
        return true;
    };
    let mime = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "" | "image/png"
            | "image/jpeg"
            | "image/jpg"
            | "image/webp"
            | "image/gif"
            | "application/octet-stream"
    )
}

/// Fetches an image over HTTPS with manual per-hop redirect & SSRF validation and bounded body read.
fn fetch_validated_image_bytes(initial_url: &str) -> Option<Vec<u8>> {
    let client = external_image_client();
    let mut current_url = validate_image_url_with_dns(initial_url).ok()?;

    for _ in 0..=MAX_REDIRECTS {
        let resp = client.get(current_url.clone()).send().ok()?;

        if resp.status().is_redirection() {
            let location = resp.headers().get(reqwest::header::LOCATION)?.to_str().ok()?;
            let next_url = current_url.join(location).ok()?;
            current_url = validate_image_url_with_dns(next_url.as_str()).ok()?;
            continue;
        }

        if !resp.status().is_success() {
            return None;
        }

        if let Some(len) = resp.content_length() {
            if len > MAX_IMAGE_DOWNLOAD_BYTES {
                return None;
            }
        }

        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok());
        if !is_allowed_content_type(ct) {
            return None;
        }

        let mut data = Vec::new();
        let mut reader = resp.take(MAX_IMAGE_DOWNLOAD_BYTES + 1);
        reader.read_to_end(&mut data).ok()?;
        if data.len() as u64 > MAX_IMAGE_DOWNLOAD_BYTES || data.is_empty() {
            return None;
        }

        // Verify magic bytes match an allowed raster image format (no SVG/HTML/etc.)
        let format = image::guess_format(&data).ok()?;
        if !matches!(
            format,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
        ) {
            return None;
        }

        return Some(data);
    }

    None
}

fn decode_bounded_image(bytes: &[u8], max_dim: Option<u32>) -> Option<DecodedImage> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
    ) {
        return None;
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);

    if format == ImageFormat::Gif {
        return decode_bounded_gif(bytes, max_dim, limits);
    }

    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);

    let mut img = reader.decode().ok()?;
    if let Some(dim) = max_dim {
        if img.width() > dim || img.height() > dim {
            img = img.thumbnail(dim, dim);
        }
    }

    let width = img.width() as i32;
    let height = img.height() as i32;
    let rgba_img = img.to_rgba8();
    let average_color = calculate_average_color(&rgba_img);
    Some(DecodedImage {
        width,
        height,
        rgba: rgba_img.into_raw(),
        average_color,
        frames: None,
    })
}

fn decode_bounded_gif(bytes: &[u8], max_dim: Option<u32>, limits: Limits) -> Option<DecodedImage> {
    use image::ImageDecoder;

    let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    decoder.set_limits(limits).ok()?;

    let (orig_w, orig_h) = decoder.dimensions();
    if orig_w == 0 || orig_h == 0 || orig_w > MAX_IMAGE_DIMENSION || orig_h > MAX_IMAGE_DIMENSION {
        return None;
    }

    let mut frames_out: Vec<AnimationFrame> = Vec::new();
    let mut total_bytes: usize = 0;
    let mut out_w: i32 = 0;
    let mut out_h: i32 = 0;
    let mut first_avg = None;

    for frame_res in decoder.into_frames() {
        let Ok(frame) = frame_res else {
            break;
        };
        let (numer, denom) = frame.delay().numer_denom_ms();
        let raw_delay = if denom == 0 { 100 } else { numer / denom };
        let delay_ms = raw_delay.max(MIN_GIF_FRAME_DELAY_MS);

        let mut img = DynamicImage::ImageRgba8(frame.into_buffer());
        if let Some(dim) = max_dim {
            if img.width() > dim || img.height() > dim {
                img = img.thumbnail(dim, dim);
            }
        }
        let rgba_img = img.to_rgba8();
        if frames_out.is_empty() {
            out_w = rgba_img.width() as i32;
            out_h = rgba_img.height() as i32;
            first_avg = calculate_average_color(&rgba_img);
        } else if rgba_img.width() as i32 != out_w || rgba_img.height() as i32 != out_h {
            continue;
        }

        let raw = rgba_img.into_raw();
        let next_total = total_bytes.saturating_add(raw.len());
        if !frames_out.is_empty() && (frames_out.len() >= MAX_GIF_FRAMES || next_total > MAX_GIF_TOTAL_BYTES) {
            break;
        }
        total_bytes = next_total;
        frames_out.push(AnimationFrame { rgba: raw, delay_ms });
    }

    let first = frames_out.first()?.clone();
    let frames = if frames_out.len() > 1 {
        Some(frames_out)
    } else {
        None
    };

    Some(DecodedImage {
        width: out_w,
        height: out_h,
        rgba: first.rgba,
        average_color: first_avg,
        frames,
    })
}

/// Synchronously loads or downloads and decodes an image, caching it in bounded memory and on disk.
pub fn load_or_fetch_sync(url: &str) -> Option<DecodedImage> {
    load_or_fetch_with_limit_sync(url, None)
}

/// Synchronously loads/fetches a validated raster image, optionally downscaling to fit `max_dim`.
pub fn load_or_fetch_with_limit_sync(url: &str, max_dim: Option<u32>) -> Option<DecodedImage> {
    let mem_key = memory_cache_key(url, max_dim);

    // 1. Check bounded in-memory cache
    if let Ok(mut guard) = CACHE_STATE.memory_cache.write() {
        if let Some(cached) = guard.get(&mem_key) {
            return Some(cached);
        }
    }

    let cache_dir = get_texture_cache_dir();
    let file_path = cache_dir.join(format!("{}.cache", cache_key(url)));

    // 2. Check disk cache (with size bound) or download with validation
    let mut from_disk = false;
    let bytes = if file_path.exists() {
        let meta = fs::metadata(&file_path).ok()?;
        if meta.len() > MAX_IMAGE_DOWNLOAD_BYTES {
            let _ = fs::remove_file(&file_path);
            return None;
        }
        from_disk = true;
        fs::read(&file_path).ok()?
    } else {
        fetch_validated_image_bytes(url)?
    };

    // 3. Decode image with strict pixel/allocation limits
    let decoded = match decode_bounded_image(&bytes, max_dim) {
        Some(img) => img,
        None => {
            if from_disk {
                let _ = fs::remove_file(&file_path);
            }
            return None;
        }
    };

    // Only persist bytes to disk after validation + successful decode.
    if !from_disk {
        let _ = fs::write(&file_path, &bytes);
    }

    // 4. Store in bounded memory cache
    if let Ok(mut guard) = CACHE_STATE.memory_cache.write() {
        guard.insert(mem_key, decoded.clone());
    }

    Some(decoded)
}

/// Asynchronously fetches an image with request coalescing, caching, and bounded background decoding.
pub fn fetch_image_async<F>(url: String, callback: F)
where
    F: FnOnce(Option<DecodedImage>) + Send + 'static,
{
    fetch_image_with_limit_async(url, None, callback);
}

/// Asynchronously fetches a validated raster image, optionally downscaling to fit `max_dim`.
/// Always invokes `callback` (with `None` on failure or rejection).
pub fn fetch_image_with_limit_async<F>(url: String, max_dim: Option<u32>, callback: F)
where
    F: FnOnce(Option<DecodedImage>) + Send + 'static,
{
    let mem_key = memory_cache_key(&url, max_dim);

    // Fast path: memory cache hit
    if let Ok(mut guard) = CACHE_STATE.memory_cache.write() {
        if let Some(cached) = guard.get(&mem_key) {
            drop(guard);
            callback(Some(cached));
            return;
        }
    }

    let mut in_flight_guard = CACHE_STATE.in_flight.lock().unwrap();
    let mut listeners_guard = CACHE_STATE.listeners.lock().unwrap();

    let cb_box: Listener = Box::new(callback);

    if in_flight_guard.contains(&mem_key) {
        listeners_guard
            .entry(mem_key)
            .or_default()
            .push(cb_box);
        return;
    }

    in_flight_guard.insert(mem_key.clone());
    listeners_guard
        .entry(mem_key.clone())
        .or_default()
        .push(cb_box);

    drop(listeners_guard);
    drop(in_flight_guard);

    let key_clone = mem_key;
    spawn_io(move || {
        let result = load_or_fetch_with_limit_sync(&url, max_dim);

        let mut in_flight_guard = CACHE_STATE.in_flight.lock().unwrap();
        let mut listeners_guard = CACHE_STATE.listeners.lock().unwrap();

        in_flight_guard.remove(&key_clone);
        let callbacks = listeners_guard.remove(&key_clone).unwrap_or_default();

        drop(listeners_guard);
        drop(in_flight_guard);

        for cb in callbacks {
            cb(result.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_key_deterministic() {
        let key1 = cache_key("https://example.com/icon.png");
        let key2 = cache_key("https://example.com/icon.png");
        let key3 = cache_key("https://example.com/other.png");

        assert_eq!(key1, key2);
        assert_ne!(key1, key3);
        assert_eq!(key1.len(), 64); // SHA-256 hex string
    }

    #[test]
    fn test_calculate_average_color_opaque() {
        let mut img = image::RgbaImage::new(2, 2);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([100, 150, 200, 255]);
        }
        assert_eq!(calculate_average_color(&img), Some((100, 150, 200)));
    }

    #[test]
    fn test_calculate_average_color_transparent() {
        let mut img = image::RgbaImage::new(2, 2);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([255, 255, 255, 0]); // fully transparent
        }
        assert_eq!(calculate_average_color(&img), None);
    }

    #[test]
    fn test_validate_image_url_blocks_unsafe_targets() {
        assert!(validate_image_url_syntax("https://cdn.modrinth.com/data/icon.png").is_ok());
        assert!(validate_image_url_syntax("http://cdn.modrinth.com/data/icon.png").is_err());
        assert!(validate_image_url_syntax("https://localhost/a.png").is_err());
        assert!(validate_image_url_syntax("https://sub.localhost/a.png").is_err());
        assert!(validate_image_url_syntax("https://127.0.0.1/a.png").is_err());
        assert!(validate_image_url_syntax("https://10.0.0.5/a.png").is_err());
        assert!(validate_image_url_syntax("https://192.168.1.1/a.png").is_err());
        assert!(validate_image_url_syntax("https://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_image_url_syntax("https://100.64.0.1/a.png").is_err());
        assert!(validate_image_url_syntax("https://[::1]/a.png").is_err());
        assert!(validate_image_url_syntax("https://[fe80::1]/a.png").is_err());
        assert!(validate_image_url_syntax("https://[::ffff:127.0.0.1]/a.png").is_err());
    }

    #[test]
    fn test_content_type_rejects_svg_and_html() {
        assert!(is_allowed_content_type(Some("image/png")));
        assert!(is_allowed_content_type(Some("image/jpeg; charset=utf-8")));
        assert!(is_allowed_content_type(Some("image/webp")));
        assert!(is_allowed_content_type(Some("image/gif")));
        assert!(is_allowed_content_type(Some("application/octet-stream")));
        assert!(is_allowed_content_type(None));
        assert!(!is_allowed_content_type(Some("image/svg+xml")));
        assert!(!is_allowed_content_type(Some("text/html")));
    }

    #[test]
    fn test_memory_cache_evicts_lru_entries() {
        let mut cache = MemoryCache::default();
        let make_img = |size: usize| DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![0u8; size],
            average_color: None,
            frames: None,
        };
        for i in 0..(MAX_MEMORY_CACHE_ENTRIES + 10) {
            cache.insert(format!("k{}", i), make_img(4));
        }
        assert!(cache.entries.len() <= MAX_MEMORY_CACHE_ENTRIES);
        assert!(cache.entries.contains_key(&format!("k{}", MAX_MEMORY_CACHE_ENTRIES + 9)));
        assert!(!cache.entries.contains_key("k0"));
    }

    #[test]
    fn test_decode_bounded_image_downscales_and_rejects_svg() {
        assert!(decode_bounded_image(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>", Some(100)).is_none());

        let img = image::RgbaImage::new(200, 100);
        let mut png_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode png");

        let decoded = decode_bounded_image(&png_bytes, Some(50)).expect("decode png");
        assert_eq!(decoded.width, 50);
        assert_eq!(decoded.height, 25);
    }

    #[test]
    fn test_decode_bounded_gif() {
        let mut gif_bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif_bytes);
            encoder.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            let f1 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(20, 10, image::Rgba([255, 0, 0, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(50, 1),
            );
            let f2 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 255, 0, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(80, 1),
            );
            encoder.encode_frames([f1, f2]).expect("encode gif");
        }

        let decoded = decode_bounded_image(&gif_bytes, Some(10)).expect("decode gif");
        assert_eq!(decoded.width, 10);
        assert_eq!(decoded.height, 5);
        let frames = decoded.frames.expect("expected animation frames");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].delay_ms, 50);
        assert_eq!(frames[1].delay_ms, 80);
    }
}
