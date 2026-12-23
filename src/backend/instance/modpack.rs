use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::fs;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use serde::{Deserialize, Serialize};
use crate::backend::instance::manager::{ModLoader, create_instance, CreateInstanceOptions, get_minecraft_dir};

const MODRINTH_API_BASE: &str = "https://api.modrinth.com/v2";
const CACHE_TTL: Duration = Duration::from_secs(300);
pub(crate) use crate::backend::core::http::HTTP_CLIENT;

struct CacheEntry<T> {
    data: T,
    fetched_at: Instant,
}

impl<T> CacheEntry<T> {
    fn is_fresh(&self) -> bool {
        self.fetched_at.elapsed() < CACHE_TTL
    }
}

static MODPACK_SEARCH_CACHE: LazyLock<Mutex<HashMap<String, CacheEntry<ModpackSearchPage>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static MODPACK_DETAILS_CACHE: LazyLock<Mutex<HashMap<String, CacheEntry<ModpackDetails>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static MODPACK_VERSIONS_CACHE: LazyLock<Mutex<HashMap<String, CacheEntry<Vec<ModpackVersionInfo>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static MODPACK_GAME_VERSIONS_CACHE: LazyLock<Mutex<Option<CacheEntry<Vec<String>>>>> =
    LazyLock::new(|| Mutex::new(None));

pub fn clear_caches() {
    MODPACK_SEARCH_CACHE.lock().unwrap().clear();
    MODPACK_DETAILS_CACHE.lock().unwrap().clear();
    MODPACK_VERSIONS_CACHE.lock().unwrap().clear();
    *MODPACK_GAME_VERSIONS_CACHE.lock().unwrap() = None;
}

#[derive(Deserialize, Debug)]
struct ModrinthGameVersionTag {
    version: String,
    version_type: String,
}

/// Fetches the list of Minecraft release versions known to Modrinth (newest first), cached for 5 minutes.
pub fn get_game_versions() -> Result<Vec<String>, String> {
    {
        let cache = MODPACK_GAME_VERSIONS_CACHE.lock().unwrap();
        if let Some(ref entry) = *cache {
            if entry.is_fresh() {
                return Ok(entry.data.clone());
            }
        }
    }

    let url = format!("{}/tag/game_version", MODRINTH_API_BASE);
    let res = HTTP_CLIENT.get(&url).send().map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Modrinth API error: Status {}", res.status()));
    }
    let tags: Vec<ModrinthGameVersionTag> = res.json().map_err(|e| e.to_string())?;
    let releases: Vec<String> = tags
        .into_iter()
        .filter(|t| t.version_type == "release")
        .map(|t| t.version)
        .collect();

    if !releases.is_empty() {
        let mut cache = MODPACK_GAME_VERSIONS_CACHE.lock().unwrap();
        *cache = Some(CacheEntry {
            data: releases.clone(),
            fetched_at: Instant::now(),
        });
    }

    Ok(releases)
}

/// Curated Modrinth modpack genre categories shown as quick filters in Discover.
pub const MODPACK_CATEGORIES: &[(&str, &str)] = &[
    ("optimization", "Optimization"),
    ("technology", "Technology"),
    ("magic", "Magic"),
    ("adventure", "Adventure"),
    ("quests", "Quests"),
    ("multiplayer", "Multiplayer"),
    ("lightweight", "Lightweight"),
    ("kitchen-sink", "Kitchen Sink"),
    ("combat", "Combat"),
    ("challenging", "Challenging"),
];

/// Returns true if a Modrinth category tag represents a mod loader rather than a genre.
pub fn is_loader_category(cat: &str) -> bool {
    matches!(
        cat.to_ascii_lowercase().as_str(),
        "fabric" | "forge" | "neoforge" | "quilt" | "liteloader" | "rift" | "babric" | "bta-babric"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ModpackSort {
    #[default]
    Relevance,
    Downloads,
    Follows,
    Updated,
    Newest,
}

impl ModpackSort {
    pub fn as_index(self) -> &'static str {
        match self {
            ModpackSort::Relevance => "relevance",
            ModpackSort::Downloads => "downloads",
            ModpackSort::Follows => "follows",
            ModpackSort::Updated => "updated",
            ModpackSort::Newest => "newest",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ModpackSort::Relevance => "Relevance",
            ModpackSort::Downloads => "Downloads",
            ModpackSort::Follows => "Followers",
            ModpackSort::Updated => "Updated",
            ModpackSort::Newest => "Newest",
        }
    }

    pub const ALL: &'static [ModpackSort] = &[
        ModpackSort::Relevance,
        ModpackSort::Downloads,
        ModpackSort::Follows,
        ModpackSort::Updated,
        ModpackSort::Newest,
    ];
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModpackQuery {
    pub text: String,
    pub sort: ModpackSort,
    pub game_version: Option<String>,
    pub loader: Option<ModLoader>,
    pub categories: Vec<String>,
    pub limit: u32,
    pub offset: u32,
}

impl ModpackQuery {
    pub fn new(sort: ModpackSort, limit: u32) -> Self {
        Self {
            sort,
            limit,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackSearchPage {
    pub items: Vec<ModpackInfo>,
    pub offset: u32,
    pub limit: u32,
    pub total_hits: u32,
}

impl ModpackSearchPage {
    pub fn has_more(&self) -> bool {
        self.offset.saturating_add(self.items.len() as u32) < self.total_hits
    }
}

fn build_search_cache_key(query: &ModpackQuery) -> String {
    let loader_str = match query.loader.as_ref() {
        Some(l) if *l != ModLoader::None => l.as_str().to_lowercase(),
        _ => String::new(),
    };
    let mut cats = query.categories.clone();
    cats.sort();
    format!(
        "q={}|s={}|l={}|o={}|v={}|ld={}|c={}",
        query.text,
        query.sort.as_index(),
        query.limit,
        query.offset,
        query.game_version.as_deref().unwrap_or(""),
        loader_str,
        cats.join(","),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackInfo {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub author: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    #[serde(default)]
    pub display_categories: Vec<String>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub date_modified: Option<String>,
    #[serde(default)]
    pub date_created: Option<String>,
    #[serde(default)]
    pub color: Option<u32>,
    pub latest_version_name: Option<String>,
    pub latest_version_id: Option<String>,
}

impl ModpackInfo {
    /// Extract supported mod loaders present in this pack's categories.
    pub fn loaders(&self) -> Vec<String> {
        let mut out = Vec::new();
        for cat in self.categories.iter().chain(self.display_categories.iter()) {
            let lower = cat.to_ascii_lowercase();
            let label = match lower.as_str() {
                "fabric" => Some("Fabric"),
                "neoforge" => Some("NeoForge"),
                "forge" => Some("Forge"),
                "quilt" => Some("Quilt"),
                _ => None,
            };
            if let Some(l) = label {
                if !out.iter().any(|existing: &String| existing == l) {
                    out.push(l.to_string());
                }
            }
        }
        out
    }

    /// Extract up to `max` genre (non-loader) category labels for display.
    pub fn genre_labels(&self, max: usize) -> Vec<String> {
        let source = if self.display_categories.is_empty() {
            &self.categories
        } else {
            &self.display_categories
        };
        source
            .iter()
            .filter(|c| !is_loader_category(c))
            .take(max)
            .map(|c| format_category_label(c))
            .collect()
    }

    /// Return the newest stable-looking Minecraft version listed for this pack.
    pub fn latest_game_version(&self) -> Option<&str> {
        self.versions
            .iter()
            .rev()
            .find(|v| !v.contains('w') && !v.contains("pre") && !v.contains("rc"))
            .or_else(|| self.versions.last())
            .map(|s| s.as_str())
    }
}

pub fn format_category_label(slug: &str) -> String {
    if let Some((_, label)) = MODPACK_CATEGORIES.iter().find(|(s, _)| *s == slug) {
        return (*label).to_string();
    }
    slug.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackDetails {
    pub info: ModpackInfo,
    pub body: Option<String>,
    pub screenshots: Vec<String>,
    pub wiki_url: Option<String>,
    pub discord_url: Option<String>,
    pub source_url: Option<String>,
    pub client_side: String,
    pub server_side: String,
    pub license_name: Option<String>,
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackVersionInfo {
    pub id: String,
    pub name: String,
    pub version_number: String,
    pub download_url: String,
    pub filename: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_published: String,
}

pub trait ModpackSource: Send + Sync {
    fn name(&self) -> &'static str;
    fn get_popular(&self, limit: u32, offset: u32) -> Result<Vec<ModpackInfo>, String>;
    fn search(&self, query: &str, limit: u32, offset: u32, game_version: Option<&str>, loader: Option<ModLoader>) -> Result<Vec<ModpackInfo>, String>;
    fn search_page(&self, query: &ModpackQuery) -> Result<ModpackSearchPage, String>;
    fn get_details(&self, id_or_slug: &str) -> Result<ModpackDetails, String>;
    fn get_versions(&self, id_or_slug: &str) -> Result<Vec<ModpackVersionInfo>, String>;
    fn install(&self, name: &str, version: &ModpackVersionInfo, instances_path: &Path, progress_callback: Box<dyn Fn(String, f32) + Send + Sync + 'static>) -> Result<PathBuf, String>;
}

pub struct ModrinthSource;

impl ModpackSource for ModrinthSource {
    fn name(&self) -> &'static str {
        "Modrinth"
    }

    fn get_popular(&self, limit: u32, offset: u32) -> Result<Vec<ModpackInfo>, String> {
        let query = ModpackQuery {
            sort: ModpackSort::Downloads,
            limit,
            offset,
            ..Default::default()
        };
        self.search_page(&query).map(|page| page.items)
    }

    fn search(&self, query: &str, limit: u32, offset: u32, game_version: Option<&str>, loader: Option<ModLoader>) -> Result<Vec<ModpackInfo>, String> {
        let q = ModpackQuery {
            text: query.to_string(),
            sort: if query.is_empty() {
                ModpackSort::Downloads
            } else {
                ModpackSort::Relevance
            },
            game_version: game_version.map(|s| s.to_string()),
            loader,
            categories: Vec::new(),
            limit,
            offset,
        };
        self.search_page(&q).map(|page| page.items)
    }

    fn search_page(&self, query: &ModpackQuery) -> Result<ModpackSearchPage, String> {
        let cache_key = build_search_cache_key(query);
        {
            let cache = MODPACK_SEARCH_CACHE.lock().unwrap();
            if let Some(entry) = cache.get(&cache_key) {
                if entry.is_fresh() {
                    return Ok(entry.data.clone());
                }
            }
        }

        let mut facets_list = vec!["[\"project_type:modpack\"]".to_string()];
        if let Some(ref v) = query.game_version {
            if !v.is_empty() {
                facets_list.push(format!("[\"versions:{}\"]", v));
            }
        }
        if let Some(ref l) = query.loader {
            if *l != ModLoader::None {
                facets_list.push(format!("[\"categories:{}\"]", l.as_str().to_lowercase()));
            }
        }
        for cat in &query.categories {
            if !cat.is_empty() {
                facets_list.push(format!("[\"categories:{}\"]", cat.to_ascii_lowercase()));
            }
        }
        let facets_str = format!("[{}]", facets_list.join(","));
        let effective_sort = if query.text.trim().is_empty() && query.sort == ModpackSort::Relevance {
            ModpackSort::Downloads
        } else {
            query.sort
        };

        let url = format!(
            "{}/search?query={}&facets={}&index={}&limit={}&offset={}",
            MODRINTH_API_BASE,
            urlencoding::encode(query.text.trim()),
            urlencoding::encode(&facets_str),
            effective_sort.as_index(),
            query.limit,
            query.offset
        );
        let res = HTTP_CLIENT.get(&url).send().map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("Modrinth API error: Status {}", res.status()));
        }
        let search_res: ModrinthSearchResult = res.json().map_err(|e| e.to_string())?;

        let items: Vec<ModpackInfo> = search_res
            .hits
            .into_iter()
            .map(|hit| ModpackInfo {
                id: hit.id,
                slug: hit.slug,
                title: hit.title,
                description: hit.description,
                icon_url: hit.icon_url,
                author: hit.author,
                downloads: hit.downloads,
                follows: hit.follows.or(hit.followers).unwrap_or(0),
                categories: hit.categories.unwrap_or_default(),
                display_categories: hit.display_categories.unwrap_or_default(),
                versions: hit.versions.unwrap_or_default(),
                date_modified: hit.date_modified,
                date_created: hit.date_created,
                color: hit.color,
                latest_version_name: None,
                latest_version_id: hit.latest_version,
            })
            .collect();

        let page = ModpackSearchPage {
            items,
            offset: search_res.offset.unwrap_or(query.offset),
            limit: search_res.limit.unwrap_or(query.limit),
            total_hits: search_res.total_hits.unwrap_or(0),
        };

        {
            let mut cache = MODPACK_SEARCH_CACHE.lock().unwrap();
            cache.insert(
                cache_key,
                CacheEntry {
                    data: page.clone(),
                    fetched_at: Instant::now(),
                },
            );
        }

        Ok(page)
    }

    fn get_details(&self, id_or_slug: &str) -> Result<ModpackDetails, String> {
        {
            let cache = MODPACK_DETAILS_CACHE.lock().unwrap();
            if let Some(entry) = cache.get(id_or_slug) {
                if entry.is_fresh() {
                    return Ok(entry.data.clone());
                }
            }
        }

        let url = format!(
            "{}/project/{}",
            MODRINTH_API_BASE,
            urlencoding::encode(id_or_slug)
        );
        let res = HTTP_CLIENT.get(&url).send().map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("Modrinth API error: Status {}", res.status()));
        }
        let raw: ModrinthProjectDetails = res.json().map_err(|e| e.to_string())?;

        let screenshots = raw.gallery.unwrap_or_default().into_iter().map(|img| img.url).collect();

        let info = ModpackInfo {
            id: raw.id,
            slug: raw.slug,
            title: raw.title,
            description: raw.description,
            icon_url: raw.icon_url,
            author: None,
            downloads: raw.downloads,
            follows: raw.follows.or(raw.followers).unwrap_or(0),
            categories: raw.categories.unwrap_or_default(),
            display_categories: raw.display_categories.unwrap_or_default(),
            versions: raw.game_versions.clone().unwrap_or_default(),
            date_modified: raw.updated,
            date_created: raw.published,
            color: raw.color,
            latest_version_name: None,
            latest_version_id: None,
        };

        let license_name = match &raw.license {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Object(obj)) => obj
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            _ => None,
        };

        let details = ModpackDetails {
            info,
            body: raw.body,
            screenshots,
            wiki_url: raw.wiki_url,
            discord_url: raw.discord_url,
            source_url: raw.source_url,
            client_side: raw.client_side,
            server_side: raw.server_side,
            license_name,
            loaders: raw.loaders.unwrap_or_default(),
            game_versions: raw.game_versions.unwrap_or_default(),
        };

        {
            let mut cache = MODPACK_DETAILS_CACHE.lock().unwrap();
            cache.insert(
                id_or_slug.to_string(),
                CacheEntry {
                    data: details.clone(),
                    fetched_at: Instant::now(),
                },
            );
        }

        Ok(details)
    }

    fn get_versions(&self, id_or_slug: &str) -> Result<Vec<ModpackVersionInfo>, String> {
        {
            let cache = MODPACK_VERSIONS_CACHE.lock().unwrap();
            if let Some(entry) = cache.get(id_or_slug) {
                if entry.is_fresh() {
                    return Ok(entry.data.clone());
                }
            }
        }

        let url = format!(
            "{}/project/{}/version",
            MODRINTH_API_BASE,
            urlencoding::encode(id_or_slug)
        );
        let res = HTTP_CLIENT.get(&url).send().map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("Modrinth API error: Status {}", res.status()));
        }
        let raw_versions: Vec<ModrinthRawVersion> = res.json().map_err(|e| e.to_string())?;

        let versions: Vec<ModpackVersionInfo> = raw_versions.into_iter().filter_map(|v| {
            let primary_file = v.files.first()?;
            Some(ModpackVersionInfo {
                id: v.id,
                name: v.name,
                version_number: v.version_number,
                download_url: primary_file.url.clone(),
                filename: primary_file.filename.clone(),
                game_versions: v.game_versions,
                loaders: v.loaders,
                date_published: v.date_published,
            })
        }).collect();

        {
            let mut cache = MODPACK_VERSIONS_CACHE.lock().unwrap();
            cache.insert(
                id_or_slug.to_string(),
                CacheEntry {
                    data: versions.clone(),
                    fetched_at: Instant::now(),
                },
            );
        }

        Ok(versions)
    }

    fn install(&self, name: &str, version: &ModpackVersionInfo, instances_path: &Path, progress_callback: Box<dyn Fn(String, f32) + Send + Sync + 'static>) -> Result<PathBuf, String> {
        install_mrpack(name, &version.download_url, instances_path, &*progress_callback, &|_, _, _| {})
    }
}

// Internal JSON structures
#[derive(Deserialize, Debug)]
struct ModrinthSearchHit {
    #[serde(alias = "project_id")]
    id: String,
    slug: String,
    title: String,
    description: String,
    icon_url: Option<String>,
    author: Option<String>,
    downloads: u64,
    follows: Option<u64>,
    followers: Option<u64>,
    categories: Option<Vec<String>>,
    #[serde(default)]
    display_categories: Option<Vec<String>>,
    #[serde(default)]
    versions: Option<Vec<String>>,
    #[serde(default)]
    date_modified: Option<String>,
    #[serde(default)]
    date_created: Option<String>,
    #[serde(default)]
    color: Option<u32>,
    latest_version: Option<String>,
}

#[derive(Deserialize, Debug)]
struct ModrinthSearchResult {
    hits: Vec<ModrinthSearchHit>,
    #[serde(default)]
    offset: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    total_hits: Option<u32>,
}

#[derive(Deserialize, Debug)]
struct ModrinthGalleryImage {
    url: String,
}

#[derive(Deserialize, Debug)]
struct ModrinthProjectDetails {
    id: String,
    slug: String,
    title: String,
    description: String,
    icon_url: Option<String>,
    body: Option<String>,
    gallery: Option<Vec<ModrinthGalleryImage>>,
    wiki_url: Option<String>,
    discord_url: Option<String>,
    source_url: Option<String>,
    client_side: String,
    server_side: String,
    downloads: u64,
    followers: Option<u64>,
    follows: Option<u64>,
    categories: Option<Vec<String>>,
    #[serde(default)]
    display_categories: Option<Vec<String>>,
    #[serde(default)]
    published: Option<String>,
    #[serde(default)]
    updated: Option<String>,
    #[serde(default)]
    color: Option<u32>,
    #[serde(default)]
    license: Option<serde_json::Value>,
    #[serde(default)]
    loaders: Option<Vec<String>>,
    #[serde(default)]
    game_versions: Option<Vec<String>>,
}

#[derive(Deserialize, Debug)]
struct ModrinthRawVersionFile {
    url: String,
    filename: String,
}

#[derive(Deserialize, Debug)]
struct ModrinthRawVersion {
    id: String,
    name: String,
    version_number: String,
    files: Vec<ModrinthRawVersionFile>,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    date_published: String,
}

#[derive(Deserialize, Debug)]
struct MrpackIndex {
    #[serde(rename = "formatVersion")]
    format_version: u32,
    game: String,
    dependencies: HashMap<String, String>,
    files: Vec<MrpackFile>,
}

#[derive(Deserialize, Debug)]
struct MrpackFile {
    path: String,
    downloads: Vec<String>,
    #[serde(default)]
    hashes: Option<HashMap<String, String>>,
    env: Option<MrpackEnv>,
    #[serde(rename = "fileSize")]
    file_size: Option<u64>,
}

#[derive(Deserialize, Debug)]
struct MrpackEnv {
    client: String,
}

pub(crate) fn install_mrpack(
    name: &str,
    download_url: &str,
    instances_path: &Path,
    progress_callback: &(dyn Fn(String, f32) + Send + Sync),
    item_callback: &(dyn Fn(String, crate::backend::download::manager::TaskItemStatus, crate::backend::download::manager::DownloadedItemType) + Send + Sync),
) -> Result<PathBuf, String> {
    item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Pending, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
    progress_callback("Connecting to download modpack archive...".to_string(), 0.05);

    // Create a unique temporary directory in instances_path
    let temp_dir = instances_path.join(format!(
        ".tmp_modpack_install_{}",
        uuid::Uuid::new_v4().simple()
    ));
    fs::create_dir_all(&temp_dir).map_err(|e| {
        let err_msg = format!("Failed to create temporary directory: {}", e);
        item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
        err_msg
    })?;
    let temp_file_path = temp_dir.join("pack.mrpack");

    validate_mrpack_download_url(download_url).map_err(|e| {
        let _ = fs::remove_dir_all(&temp_dir);
        item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(e.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
        e
    })?;

    // Download the mrpack zip to the temporary file
    let mut response = match HTTP_CLIENT.get(download_url).send() {
        Ok(res) => {
            if !res.status().is_success() {
                let _ = fs::remove_dir_all(&temp_dir);
                let err_msg = format!("Failed to download modpack archive: Status {}", res.status());
                item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
                return Err(err_msg);
            }
            res
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&temp_dir);
            let err_msg = format!("Failed to download modpack archive: {}", e);
            item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
            return Err(err_msg);
        }
    };

    let mut dest_file = match fs::File::create(&temp_file_path) {
        Ok(f) => f,
        Err(e) => {
            let _ = fs::remove_dir_all(&temp_dir);
            let err_msg = format!("Failed to create temporary file: {}", e);
            item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
            return Err(err_msg);
        }
    };
    if let Err(e) = std::io::copy(&mut response, &mut dest_file) {
        let _ = fs::remove_dir_all(&temp_dir);
        let err_msg = format!("Failed to write to temporary file: {}", e);
        item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
        return Err(err_msg);
    }

    item_callback("Modpack Archive".to_string(), crate::backend::download::manager::TaskItemStatus::Success, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);

    let result = install_mrpack_archive_internal(
        &temp_file_path,
        name,
        instances_path,
        progress_callback,
        item_callback,
    );

    let _ = fs::remove_dir_all(&temp_dir);
    result
}

/// Directly install an mrpack archive from a local file path (e.g. via drag-and-drop or local file selector).
pub fn install_mrpack_from_file(
    archive_path: &Path,
    name: &str,
    instances_path: &Path,
    progress_callback: &(dyn Fn(String, f32) + Send + Sync),
    item_callback: &(dyn Fn(String, crate::backend::download::manager::TaskItemStatus, crate::backend::download::manager::DownloadedItemType) + Send + Sync),
) -> Result<PathBuf, String> {
    install_mrpack_archive_internal(
        archive_path,
        name,
        instances_path,
        progress_callback,
        item_callback,
    )
}

fn install_mrpack_archive_internal(
    archive_path: &Path,
    name: &str,
    instances_path: &Path,
    progress_callback: &(dyn Fn(String, f32) + Send + Sync),
    item_callback: &(dyn Fn(String, crate::backend::download::manager::TaskItemStatus, crate::backend::download::manager::DownloadedItemType) + Send + Sync),
) -> Result<PathBuf, String> {
    use rayon::prelude::*;

    progress_callback("Parsing modpack archive...".to_string(), 0.15);

    // Open ZIP and parse modrinth.index.json
    let file = fs::File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;

    let index: MrpackIndex = {
        use std::io::Read;
        let index_file = archive.by_name("modrinth.index.json").map_err(|_| "Could not find modrinth.index.json in modpack".to_string())?;
        let limited = index_file.take(10 * 1024 * 1024);
        serde_json::from_reader(limited).map_err(|e| format!("Failed to parse modrinth.index.json: {}", e))?
    };

    if index.format_version != 1 {
        return Err(format!("Unsupported modpack format version: {}", index.format_version));
    }
    if index.game != "minecraft" {
        return Err(format!("Unsupported game: {}", index.game));
    }

    // Determine Minecraft version and loader
    let mc_version = index.dependencies.get("minecraft").ok_or_else(|| "No minecraft version specified in modpack".to_string())?.clone();
    
    let mut loader = ModLoader::None;
    let mut loader_version = None;
    if let Some(v) = index.dependencies.get("fabric-loader") {
        loader = ModLoader::Fabric;
        loader_version = Some(v.clone());
    } else if let Some(v) = index.dependencies.get("quilt-loader") {
        loader = ModLoader::Quilt;
        loader_version = Some(v.clone());
    } else if let Some(v) = index.dependencies.get("forge") {
        loader = ModLoader::Forge;
        loader_version = Some(v.clone());
    } else if let Some(v) = index.dependencies.get("neoforge") {
        loader = ModLoader::NeoForge;
        loader_version = Some(v.clone());
    }

    item_callback("Create Instance".to_string(), crate::backend::download::manager::TaskItemStatus::Pending, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
    progress_callback("Creating instance folders...".to_string(), 0.20);

    // Call create_instance
    let options = CreateInstanceOptions {
        name: name.to_string(),
        minecraft_version: mc_version,
        mod_loader: loader,
        loader_version,
    };

    let instance_dir = match create_instance(instances_path, options) {
        Ok(dir) => {
            item_callback("Create Instance".to_string(), crate::backend::download::manager::TaskItemStatus::Success, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
            dir
        }
        Err(e) => {
            item_callback("Create Instance".to_string(), crate::backend::download::manager::TaskItemStatus::Failed(e.clone()), crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
            return Err(e);
        }
    };
    let minecraft_dir = get_minecraft_dir(&instance_dir);

    item_callback("Extract Overrides".to_string(), crate::backend::download::manager::TaskItemStatus::Pending, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);
    progress_callback("Extracting overrides...".to_string(), 0.25);

    // Extract overrides/ and client-overrides/ safely (no Zip Slip, no symlinks, bounded size)
    const MAX_OVERRIDE_FILE_BYTES: u64 = 256 * 1024 * 1024;
    const MAX_OVERRIDE_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    let mut total_extracted: u64 = 0;

    let zip_len = archive.len();
    for prefix in ["overrides", "client-overrides"] {
        for i in 0..zip_len {
            let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
            if file.is_dir() || file.is_symlink() {
                continue;
            }
            let Some(enclosed) = file.enclosed_name() else {
                return Err(format!("Unsafe archive entry path: {:?}", file.name()));
            };
            let Ok(stripped) = enclosed.strip_prefix(prefix) else {
                continue;
            };
            let rel_str = stripped
                .to_str()
                .ok_or_else(|| format!("Non-UTF-8 override path: {:?}", stripped))?;
            let dest_path =
                crate::backend::core::fs_utils::safe_join_relative(&minecraft_dir, rel_str)?;

            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let remaining = MAX_OVERRIDE_TOTAL_BYTES.saturating_sub(total_extracted);
            let limit = MAX_OVERRIDE_FILE_BYTES.min(remaining);
            let mut dest_file = fs::File::create(&dest_path).map_err(|e| e.to_string())?;
            let written =
                crate::backend::core::fs_utils::copy_bounded(&mut file, &mut dest_file, limit)
                    .map_err(|e| format!("Failed to extract override '{}': {}", rel_str, e))?;
            total_extracted = total_extracted.saturating_add(written);
        }
    }

    item_callback("Extract Overrides".to_string(), crate::backend::download::manager::TaskItemStatus::Success, crate::backend::download::manager::DownloadedItemType::MinecraftComponent);

    // Download external files in parallel
    let client_files: Vec<_> = index.files.into_iter().filter(|f| {
        if let Some(env) = &f.env {
            env.client != "unsupported"
        } else {
            true
        }
    }).collect();

    let total_files = client_files.len();
    let completed_count = std::sync::atomic::AtomicUsize::new(0);
    let download_errors = std::sync::Mutex::new(Vec::new());

    client_files.into_par_iter().for_each(|file_entry| {
        let file_url = match file_entry.downloads.first() {
            Some(url) => url,
            None => {
                let err_msg = format!("No download URL for file {}", file_entry.path);
                download_errors.lock().unwrap().push(err_msg);
                return;
            }
        };

        let dest_path = match crate::backend::core::fs_utils::safe_join_relative(
            &minecraft_dir,
            &file_entry.path,
        ) {
            Ok(p) => p,
            Err(err_msg) => {
                download_errors.lock().unwrap().push(err_msg);
                return;
            }
        };
        let filename = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();

        if let Err(err_msg) = validate_mrpack_download_url(file_url) {
            item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
            download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
            return;
        }

        let expected_sha512 = file_entry
            .hashes
            .as_ref()
            .and_then(|h| h.get("sha512"))
            .cloned();
        let expected_sha1 = file_entry
            .hashes
            .as_ref()
            .and_then(|h| h.get("sha1"))
            .cloned();
        if expected_sha512.is_none() && expected_sha1.is_none() {
            let err_msg = format!("Missing cryptographic hash for {}", filename);
            item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
            download_errors.lock().unwrap().push(err_msg);
            return;
        }

        // Skip already-downloaded files only if size AND hash match
        let mut needs_download = !dest_path.exists();
        if !needs_download {
            let size_ok = match (file_entry.file_size, dest_path.metadata()) {
                (Some(expected), Ok(meta)) => meta.len() == expected,
                (None, Ok(meta)) => meta.len() > 0,
                _ => false,
            };
            let hash_ok = if !size_ok {
                false
            } else if let Some(ref sha512) = expected_sha512 {
                crate::backend::core::fs_utils::verify_sha512_file(&dest_path, sha512)
                    .unwrap_or(false)
            } else if let Some(ref sha1) = expected_sha1 {
                crate::backend::core::fs_utils::verify_sha1_file(&dest_path, sha1)
                    .unwrap_or(false)
            } else {
                false
            };
            if !hash_ok {
                needs_download = true;
            }
        }

        if !needs_download {
            item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Success, crate::backend::download::manager::DownloadedItemType::Mod);
            let current = completed_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let progress = 0.3 + (current as f32 / total_files as f32) * 0.7;
            progress_callback(format!("Downloaded mod {}/{} ({})", current, total_files, filename), progress);
            return;
        }

        item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Pending, crate::backend::download::manager::DownloadedItemType::Mod);

        if let Some(parent) = dest_path.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                let err_msg = format!("Failed to create parent directory: {}", e);
                item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                return;
            }
        }

        let part_path = dest_path.with_extension(format!(
            "part.{}",
            uuid::Uuid::new_v4().simple()
        ));

        match HTTP_CLIENT.get(file_url).send() {
            Ok(mut res) => {
                if res.status().is_success() {
                    match fs::File::create(&part_path) {
                        Ok(mut out) => {
                            if let Err(e) = std::io::copy(&mut res, &mut out) {
                                let _ = fs::remove_file(&part_path);
                                let err_msg = format!("Failed to write file: {}", e);
                                item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                                download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                                return;
                            }
                            drop(out);

                            let hash_ok = if let Some(ref sha512) = expected_sha512 {
                                crate::backend::core::fs_utils::verify_sha512_file(&part_path, sha512)
                                    .unwrap_or(false)
                            } else if let Some(ref sha1) = expected_sha1 {
                                crate::backend::core::fs_utils::verify_sha1_file(&part_path, sha1)
                                    .unwrap_or(false)
                            } else {
                                false
                            };

                            if !hash_ok {
                                let _ = fs::remove_file(&part_path);
                                let err_msg = format!("Checksum mismatch for {}", filename);
                                item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                                download_errors.lock().unwrap().push(err_msg);
                                return;
                            }

                            if let Err(e) = fs::rename(&part_path, &dest_path) {
                                let _ = fs::remove_file(&part_path);
                                let err_msg = format!("Failed to finalize file: {}", e);
                                item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                                download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                                return;
                            }

                            item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Success, crate::backend::download::manager::DownloadedItemType::Mod);
                        }
                        Err(e) => {
                            let err_msg = format!("Failed to create file: {}", e);
                            item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                            download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                            return;
                        }
                    }
                } else {
                    let err_msg = format!("HTTP Status {}", res.status());
                    item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                    download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                    return;
                }
            }
            Err(e) => {
                let err_msg = e.to_string();
                item_callback(filename.clone(), crate::backend::download::manager::TaskItemStatus::Failed(err_msg.clone()), crate::backend::download::manager::DownloadedItemType::Mod);
                download_errors.lock().unwrap().push(format!("{}: {}", filename, err_msg));
                return;
            }
        }

        let current = completed_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let progress = 0.3 + (current as f32 / total_files as f32) * 0.7;
        progress_callback(format!("Downloaded mod {}/{} ({})", current, total_files, filename), progress);
    });

    let errors = download_errors.into_inner().unwrap();
    if !errors.is_empty() {
        return Err(format!("Failed to download some modpack files: {}", errors.join("; ")));
    }

    progress_callback("Installation complete!".to_string(), 1.0);

    Ok(instance_dir)
}

const ALLOWED_MRPACK_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "gitlab.com",
    "mediafilez.forgecdn.net",
    "edge.forgecdn.net",
];

fn validate_mrpack_download_url(raw: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(raw)
        .map_err(|e| format!("Invalid modpack download URL '{}': {}", raw, e))?;
    if parsed.scheme() != "https" {
        return Err(format!(
            "Disallowed URL scheme '{}' in modpack download URL (HTTPS required)",
            parsed.scheme()
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Modpack download URL missing host".to_string())?
        .to_ascii_lowercase();
    if !ALLOWED_MRPACK_HOSTS.iter().any(|allowed| host == *allowed) {
        return Err(format!(
            "Disallowed host '{}' in modpack download URL",
            host
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_mrpack_download_url() {
        assert!(validate_mrpack_download_url("https://cdn.modrinth.com/data/abc/mod.jar").is_ok());
        assert!(validate_mrpack_download_url("http://cdn.modrinth.com/data/abc/mod.jar").is_err());
        assert!(validate_mrpack_download_url("https://127.0.0.1/evil.jar").is_err());
        assert!(validate_mrpack_download_url("file:///etc/passwd").is_err());
        assert!(validate_mrpack_download_url("https://evil.example.com/mod.jar").is_err());
    }

    #[test]
    fn test_mrpack_index_deserialization() {
        let json = r#"{
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0.0",
            "name": "Test Pack",
            "dependencies": {
                "minecraft": "1.20.4",
                "fabric-loader": "0.15.7"
            },
            "files": [
                {
                    "path": "mods/test-mod.jar",
                    "hashes": {
                        "sha1": "da39a3ee5e6b4b0d3255bfef95601890afd80709"
                    },
                    "downloads": [
                        "https://example.com/test-mod.jar"
                    ],
                    "fileSize": 1024
                }
            ]
        }"#;

        let index: MrpackIndex = serde_json::from_str(json).expect("Failed to parse MrpackIndex");
        assert_eq!(index.format_version, 1);
        assert_eq!(index.game, "minecraft");
        assert_eq!(index.dependencies.get("minecraft").unwrap(), "1.20.4");
        assert_eq!(index.dependencies.get("fabric-loader").unwrap(), "0.15.7");
        assert_eq!(index.files.len(), 1);
        assert_eq!(index.files[0].path, "mods/test-mod.jar");
        assert_eq!(index.files[0].file_size, Some(1024));
    }

    #[test]
    fn test_modpack_info_metadata_helpers() {
        let info = ModpackInfo {
            id: "abc".to_string(),
            slug: "test-pack".to_string(),
            title: "Test Pack".to_string(),
            description: "Desc".to_string(),
            icon_url: None,
            author: Some("Author".to_string()),
            downloads: 1000,
            follows: 50,
            categories: vec!["fabric".to_string(), "optimization".to_string()],
            display_categories: vec![
                "fabric".to_string(),
                "optimization".to_string(),
                "kitchen-sink".to_string(),
                "adventure".to_string(),
            ],
            versions: vec![
                "1.20.1".to_string(),
                "1.21.4".to_string(),
                "25w02a".to_string(),
            ],
            date_modified: None,
            date_created: None,
            color: None,
            latest_version_name: None,
            latest_version_id: None,
        };

        assert_eq!(info.loaders(), vec!["Fabric"]);
        assert_eq!(info.genre_labels(2), vec!["Optimization", "Kitchen Sink"]);
        assert_eq!(info.latest_game_version(), Some("1.21.4"));
    }

    #[test]
    fn test_search_cache_key_normalizes_categories() {
        let q1 = ModpackQuery {
            text: "create".to_string(),
            sort: ModpackSort::Updated,
            game_version: Some("1.20.1".to_string()),
            loader: Some(ModLoader::Forge),
            categories: vec!["technology".to_string(), "adventure".to_string()],
            limit: 24,
            offset: 0,
        };
        let mut q2 = q1.clone();
        q2.categories.reverse();
        assert_eq!(build_search_cache_key(&q1), build_search_cache_key(&q2));
    }

    #[test]
    fn test_search_page_has_more() {
        let page = ModpackSearchPage {
            items: Vec::new(),
            offset: 0,
            limit: 12,
            total_hits: 100,
        };
        assert!(page.has_more());

        let last_page = ModpackSearchPage {
            items: Vec::new(),
            offset: 100,
            limit: 12,
            total_hits: 100,
        };
        assert!(!last_page.has_more());
    }
}
