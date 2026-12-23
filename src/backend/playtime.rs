use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;

const MAX_DAILY_ACTIVITY_DAYS: i64 = 365;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PlaySession {
    pub instance_id: String,
    pub start_time: DateTime<Utc>,
    pub end_time: DateTime<Utc>,
    pub duration_seconds: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct InstancePlaytimeData {
    pub name: String,
    pub playtime: u64,
    pub session_count: usize,
    #[serde(default)]
    pub last_played: Option<DateTime<Utc>>,
    #[serde(default)]
    pub first_played: Option<DateTime<Utc>>,
    #[serde(default)]
    pub longest_session: u64,
    #[serde(default)]
    pub last_session_duration: u64,
    /// Map of local calendar date (`YYYY-MM-DD`) to seconds played, pruned to the last 365 days.
    #[serde(default)]
    pub daily_activity: BTreeMap<String, u64>,
}

fn prune_daily_activity(map: &mut BTreeMap<String, u64>, today: NaiveDate) {
    let cutoff = (today - Duration::days(MAX_DAILY_ACTIVITY_DAYS - 1))
        .format("%Y-%m-%d")
        .to_string();
    map.retain(|date, _| date.as_str() >= cutoff.as_str());
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PlaytimeManager {
    #[serde(default = "default_version")]
    pub version: String,
    pub instances: HashMap<String, InstancePlaytimeData>,
    #[serde(default)]
    pub sessions: Vec<PlaySession>,
}

fn default_version() -> String {
    "2.0".to_string()
}

impl Default for PlaytimeManager {
    fn default() -> Self {
        Self {
            version: default_version(),
            instances: HashMap::new(),
            sessions: Vec::new(),
        }
    }
}

impl PlaytimeManager {
    fn file_path() -> PathBuf {
        crate::config::Config::get_config_dir().join("playtime.json")
    }

    fn legacy_launcher_file_path() -> PathBuf {
        if let Some(base) = directories::BaseDirs::new() {
            return base
                .config_dir()
                .join("obelisk-launcher")
                .join("playtime.json");
        }
        let mut path = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
        path.push(".config");
        path.push("obelisk-launcher");
        path.push("playtime.json");
        path
    }

    fn legacy_file_path() -> PathBuf {
        if let Some(base) = directories::BaseDirs::new() {
            return base
                .config_dir()
                .join("minecraft-manager")
                .join("playtime.json");
        }
        let mut path = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()));
        path.push(".config");
        path.push("minecraft-manager");
        path.push("playtime.json");
        path
    }

    fn migrate_from_value(value: serde_json::Value) -> Self {
        let mut instances = HashMap::new();
        
        let legacy_playtime = value.get("instance_playtime").and_then(|v| v.as_object());
        let legacy_names = value.get("instance_names").and_then(|v| v.as_object());
        let legacy_sessions_val = value.get("sessions").and_then(|v| v.as_array());

        let mut sessions = Vec::new();
        if let Some(arr) = legacy_sessions_val {
            for item in arr {
                if let Ok(sess) = serde_json::from_value::<PlaySession>(item.clone()) {
                    sessions.push(sess);
                }
            }
        }

        if let Some(playtimes) = legacy_playtime {
            for (id, playtime_val) in playtimes {
                if let Some(playtime) = playtime_val.as_u64() {
                    let name = legacy_names
                        .and_then(|names| names.get(id))
                        .and_then(|n| n.as_str())
                        .unwrap_or_else(|| {
                            if id.len() >= 8 {
                                &id[0..8]
                            } else {
                                id
                            }
                        })
                        .to_string();

                    // If it is a UUID or prefix, name it "Unknown Instance (id)" so it is clear
                    let display_name = if name == *id || (id.len() >= 8 && name == id[0..8]) {
                        format!("Unknown Instance ({})", &id[0..8])
                    } else {
                        name
                    };

                    let instance_sessions: Vec<&PlaySession> = sessions
                        .iter()
                        .filter(|s| &s.instance_id == id)
                        .collect();

                    let last_played = instance_sessions.iter().map(|s| s.end_time).max();
                    let first_played = instance_sessions.iter().map(|s| s.start_time).min();
                    let session_count = instance_sessions.len();
                    let longest_session = instance_sessions
                        .iter()
                        .map(|s| s.duration_seconds)
                        .max()
                        .unwrap_or(0);
                    let last_session_duration = instance_sessions
                        .iter()
                        .max_by_key(|s| s.end_time)
                        .map(|s| s.duration_seconds)
                        .unwrap_or(0);
                    let mut daily_activity = BTreeMap::new();
                    let today = Local::now().date_naive();
                    for s in &instance_sessions {
                        let date_key = s
                            .end_time
                            .with_timezone(&Local)
                            .format("%Y-%m-%d")
                            .to_string();
                        *daily_activity.entry(date_key).or_insert(0) += s.duration_seconds;
                    }
                    prune_daily_activity(&mut daily_activity, today);

                    instances.insert(
                        id.clone(),
                        InstancePlaytimeData {
                            name: display_name,
                            playtime,
                            session_count,
                            last_played,
                            first_played,
                            longest_session,
                            last_session_duration,
                            daily_activity,
                        },
                    );
                }
            }
        }

        // Cap global sessions to previous 5
        sessions.sort_by_key(|b| std::cmp::Reverse(b.end_time));
        sessions.truncate(5);

        PlaytimeManager {
            version: "2.0".to_string(),
            instances,
            sessions,
        }
    }

    pub fn load() -> Self {
        let path = Self::file_path();
        
        // 1. Try to load the Obelisk playtime file if it exists
        if path.exists() {
            match fs::read_to_string(&path) {
                Ok(content) => {
                    match serde_json::from_str::<serde_json::Value>(&content) {
                        Ok(value) => {
                            let version = value.get("version").and_then(|v| v.as_str());
                            if version == Some("2.0") {
                                match serde_json::from_value::<PlaytimeManager>(value) {
                                    Ok(manager) => return manager,
                                    Err(e) => {
                                        eprintln!("Failed to deserialize PlaytimeManager: {}", e);
                                        // Backup corrupted file to prevent silent overwrite and data loss
                                        let mut corrupt_path = path.clone();
                                        corrupt_path.set_extension("json.corrupt");
                                        let _ = fs::copy(&path, &corrupt_path);
                                    }
                                }
                            } else {
                                // Migrate legacy format
                                let manager = Self::migrate_from_value(value);
                                let _ = manager.save();
                                return manager;
                            }
                        }
                        Err(e) => {
                            eprintln!("Failed to parse playtime.json as JSON: {}", e);
                            // Backup corrupted file to prevent silent overwrite and data loss
                            let mut corrupt_path = path.clone();
                            corrupt_path.set_extension("json.corrupt");
                            let _ = fs::copy(&path, &corrupt_path);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Failed to read playtime.json: {}", e);
                }
            }
        } else if !crate::config::Config::is_sandbox() {
            // 2. If new file doesn't exist, check legacy launcher / minecraft-manager paths
            for legacy_path in [Self::legacy_launcher_file_path(), Self::legacy_file_path()] {
                if legacy_path.exists() {
                    if let Ok(content) = fs::read_to_string(&legacy_path) {
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&content) {
                            let manager = if value.get("version").and_then(|v| v.as_str()) == Some("2.0") {
                                serde_json::from_value::<PlaytimeManager>(value)
                                    .unwrap_or_default()
                            } else {
                                Self::migrate_from_value(value)
                            };
                            if let Err(e) = manager.save() {
                                eprintln!("Failed to migrate playtime.json: {}", e);
                            }
                            return manager;
                        }
                    }
                }
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let path = Self::file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string_pretty(self)?;

        // Backup the existing file to json.bak if it exists
        if path.exists() {
            let mut backup_path = path.clone();
            backup_path.set_extension("json.bak");
            let _ = fs::copy(&path, &backup_path);
        }

        // Write atomically using a temporary file
        let mut temp_path = path.clone();
        temp_path.set_extension("json.tmp");
        fs::write(&temp_path, content)?;
        fs::rename(temp_path, &path)?;

        Ok(())
    }

    pub fn add_session(&mut self, session: PlaySession) {
        let entry = self
            .instances
            .entry(session.instance_id.clone())
            .or_insert_with(|| InstancePlaytimeData {
                name: "Unknown Instance".to_string(),
                playtime: 0,
                session_count: 0,
                last_played: None,
                first_played: None,
                longest_session: 0,
                last_session_duration: 0,
                daily_activity: BTreeMap::new(),
            });

        entry.playtime += session.duration_seconds;
        entry.session_count += 1;
        let is_newest = entry
            .last_played
            .map(|lp| session.end_time >= lp)
            .unwrap_or(true);
        entry.last_played = Some(
            entry
                .last_played
                .map(|lp| lp.max(session.end_time))
                .unwrap_or(session.end_time),
        );
        if entry.first_played.is_none() {
            entry.first_played = Some(session.start_time);
        }
        entry.longest_session = entry.longest_session.max(session.duration_seconds);
        if is_newest {
            entry.last_session_duration = session.duration_seconds;
        }
        let session_date = session.end_time.with_timezone(&Local).date_naive();
        let date_key = session_date.format("%Y-%m-%d").to_string();
        *entry.daily_activity.entry(date_key).or_insert(0) += session.duration_seconds;
        let today = Local::now().date_naive().max(session_date);
        prune_daily_activity(&mut entry.daily_activity, today);

        self.sessions.push(session);
        // Cap global sessions to previous 5
        self.sessions.sort_by_key(|b| std::cmp::Reverse(b.end_time));
        self.sessions.truncate(5);

        if let Err(e) = self.save() {
            eprintln!("Failed to save playtime.json: {}", e);
        }
    }

    pub fn get_total_playtime(&self) -> u64 {
        self.instances.values().map(|i| i.playtime).sum()
    }

    pub fn get_instance_playtime(&self, instance_id: &str) -> u64 {
        self.instances
            .get(instance_id)
            .map(|i| i.playtime)
            .unwrap_or(0)
    }

    pub fn ensure_initialized(
        &mut self,
        instances: &[crate::backend::instance::manager::Instance],
    ) {
        let mut changed = false;

        for inst in instances {
            let entry = self.instances.entry(inst.id.clone()).or_insert_with(|| {
                changed = true;
                InstancePlaytimeData {
                    name: inst.name.clone(),
                    playtime: inst.total_time_played,
                    session_count: 0,
                    last_played: None,
                    first_played: None,
                    longest_session: 0,
                    last_session_duration: 0,
                    daily_activity: BTreeMap::new(),
                }
            });

            if entry.name != inst.name {
                entry.name = inst.name.clone();
                changed = true;
            }

            if entry.playtime == 0 && inst.total_time_played > 0 {
                entry.playtime = inst.total_time_played;
                changed = true;
            }

            if entry.last_played.is_none() {
                if let Some(ts) = inst.last_launched {
                    if let Some(dt) = DateTime::from_timestamp(ts as i64, 0) {
                        entry.last_played = Some(dt);
                        changed = true;
                    }
                }
            }
        }

        if changed {
            if let Err(e) = self.save() {
                eprintln!("Failed to save initialized playtime.json: {}", e);
            }
        }
    }
}
