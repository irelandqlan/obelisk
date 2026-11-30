use crate::backend::auth::account::get_active_account;
use crate::backend::instance::launcher::{check_instance_assets, launch_instance, LaunchOptions};
use crate::backend::instance::manager::scan_single_instance;
use crate::backend::playtime::PlaySession;
use crate::backend::runtime::versions::find_version_by_id;
use crate::frontend::app::msg::{AppMsg, InstanceStatus};
use crate::frontend::app::state::AppModel;
use crate::frontend::views::instance::{ConsoleInput, SummaryInput};
use chrono::Utc;
use gtk::prelude::*;
use relm4::prelude::*;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::thread;

impl AppModel {
    pub(crate) fn handle_set_instance_feral_game_mode(&mut self, enabled: bool) {
        if let Some(path) = self.get_active_instance_path() {
            let _ = crate::backend::instance::manager::set_instance_performance_tweak(
                &path,
                "FeralGameMode",
                enabled,
            );
            if let Some(idx) = self.selected_instance {
                if let Some(inst) = self.instances.get_mut(idx) {
                    inst.feral_gamemode = enabled;
                }
            }
        }
    }

    pub(crate) fn handle_set_instance_discrete_gpu(&mut self, enabled: bool) {
        if let Some(path) = self.get_active_instance_path() {
            let _ = crate::backend::instance::manager::set_instance_performance_tweak(
                &path,
                "DiscreteGpu",
                enabled,
            );
            if let Some(idx) = self.selected_instance {
                if let Some(inst) = self.instances.get_mut(idx) {
                    inst.discrete_gpu = enabled;
                }
            }
        }
    }

    pub(crate) fn handle_set_instance_zink_vulkan(&mut self, enabled: bool) {
        if let Some(path) = self.get_active_instance_path() {
            let _ = crate::backend::instance::manager::set_instance_performance_tweak(
                &path,
                "ZinkVulkan",
                enabled,
            );
            if let Some(idx) = self.selected_instance {
                if let Some(inst) = self.instances.get_mut(idx) {
                    inst.zink_vulkan = enabled;
                }
            }
        }
    }

    pub(crate) fn handle_set_instance_use_wayland(&mut self, enabled: bool) {
        if let Some(path) = self.get_active_instance_path() {
            let _ = crate::backend::instance::manager::set_instance_performance_tweak(
                &path,
                "UseWayland",
                enabled,
            );
            if let Some(idx) = self.selected_instance {
                if let Some(inst) = self.instances.get_mut(idx) {
                    inst.use_wayland = enabled;
                }
            }
        }
    }

    pub(crate) fn handle_kill_instance(&mut self, sender: &ComponentSender<AppModel>) {
        if let Some(idx) = self.selected_instance {
            sender.input(AppMsg::KillInstanceFromIndex(idx));
        }
    }

    pub(crate) fn handle_kill_instance_from_index(&mut self, idx: usize) {
        if let Some(inst) = self.instances.get(idx) {
            let path = inst.path.clone();
            let game_process = self.get_game_process(&path);
            let mut guard = game_process.lock().unwrap();
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                self.instance_statuses
                    .insert(path.clone(), InstanceStatus::NotRunning);
                self.rebuild_overview();

                if Some(&path) == self.get_active_instance_path().as_ref() {
                    let inst = self.instances.get(self.selected_instance.unwrap()).cloned();
                    self.instance_summary
                        .emit(SummaryInput::Update(Box::new(inst), InstanceStatus::NotRunning));
                }

                let buf = self.get_console_buffer(&path);
                let mut iter = buf.end_iter();
                buf.insert(&mut iter, "\nProcess killed by user.\n");
            }
        }
    }

    pub(crate) fn handle_verify_instance(&mut self, sender: &ComponentSender<AppModel>) {
        if let Some(inst) = self.selected_instance.and_then(|i| self.instances.get(i)) {
            let instance = inst.clone();
            self.launch_after_download = None;
            self.verifying_loading = true;
            self.instance_summary
                .emit(SummaryInput::SetVerifyingLoading(true));
            let sender_clone = sender.input_sender().clone();
            crate::backend::core::tasks::spawn_io(move || {
                if let Some(mc_version) = &instance.minecraft_version {
                    match find_version_by_id(mc_version) {
                        Ok(Some(v)) => {
                            let (loader, loader_ver) = instance.get_loader_info();
                            let _ = sender_clone
                                .send(AppMsg::DownloadStart(v.raw, loader, loader_ver));
                        }
                        _ => {
                            let _ = sender_clone.send(AppMsg::ConsoleLog(
                                instance.path.clone(),
                                format!(
                                    "Could not resolve Minecraft version {} for verify.\n",
                                    mc_version
                                ),
                            ));
                            let _ = sender_clone
                                .send(AppMsg::DownloadError("Version resolution failed".into()));
                        }
                    }
                }
            });
        }
    }

    pub(crate) fn handle_launch_instance(&mut self, sender: &ComponentSender<AppModel>) {
        if let Some(idx) = self.selected_instance {
            sender.input(AppMsg::LaunchInstanceFromIndex(idx));
        }
    }

    pub(crate) fn handle_launch_instance_from_index(
        &mut self,
        sender: &ComponentSender<AppModel>,
        idx: usize,
    ) {
        if let Some(inst) = self.instances.get(idx) {
            if self.config.is_demo {
                crate::frontend::toast::show_toast(&self.window, "Demo Mode: Game launching is disabled for mock instances.");
                return;
            }

            if inst.edition != crate::backend::instance::manager::InstanceEdition::Bedrock {
                if !self.config.has_microsoft_account() {
                    crate::frontend::toast::show_toast(
                        &self.window,
                        "Please sign in with a Microsoft account in Accounts before launching.",
                    );
                    return;
                }

                if get_active_account(&self.config).is_none() {
                    crate::frontend::toast::show_toast(
                        &self.window,
                        "Please select an active account in Accounts before launching.",
                    );
                    return;
                }
            }

            let instance = inst.clone();
            let status = self.get_instance_status(&instance.path);
            if status != InstanceStatus::NotRunning {
                return;
            }

            let mut options = LaunchOptions::default();
            if let Some(shared_path) = self.config.shared_data_path.clone() {
                options.shared_data_path = shared_path;
            }
            options.mc_data_path = self.config.minecraft_data_path.clone();

            let is_java_automatic = inst.java_path.is_none();
            let java_path = inst
                .java_path
                .clone()
                .unwrap_or_else(|| std::path::PathBuf::from("java"));

            options.java_path = java_path;
            options.is_java_automatic = is_java_automatic;
            options.max_memory = self.config.max_memory;
            options.min_memory = self.config.min_memory;

            self.launch_after_download = Some(instance.path.clone());
            self.instance_statuses
                .insert(instance.path.clone(), InstanceStatus::Loading);
            self.rebuild_overview();

            if Some(idx) == self.selected_instance {
                self.instance_summary.emit(SummaryInput::Update(
                    Box::new(Some(instance.clone())),
                    InstanceStatus::Loading,
                ));
            }

            let buf = self.get_console_buffer(&instance.path);
            buf.set_text(&format!("Starting launch for {}...\n", instance.name));

            let sender_clone = sender.input_sender().clone();
            let game_process = self.get_game_process(&instance.path);
            let instance_path = instance.path.clone();
            let config_clone = self.config.clone();
            let initial_account = get_active_account(&self.config).cloned();

            thread::spawn(move || {
                let start_time_chrono = Utc::now();
                let start_time = std::time::Instant::now();
                let mut options = options;

                // 0. Bedrock Edition (Windows GDK via GDK-Proton / WineGDK) launch path
                if instance.edition == crate::backend::instance::manager::InstanceEdition::Bedrock {
                    let bedrock_data_dir = config_clone.bedrock_data_dir();

                    let has_runtime = crate::backend::runtime::bedrock::resolve_bedrock_runtime(
                        instance.bedrock_runtime_override.as_deref(),
                        config_clone.bedrock_runtime_path.as_deref(),
                        &bedrock_data_dir,
                    )
                    .is_some();
                    let has_game =
                        crate::backend::instance::bedrock_launcher::resolve_instance_game_executable(
                            &instance,
                            &bedrock_data_dir,
                        )
                        .is_some();

                    if !has_runtime || !has_game {
                        let _ = sender_clone.send(AppMsg::ConsoleLog(
                            instance_path.clone(),
                            "Missing Bedrock GDK runtime or game files. Queuing download in Download Manager...\n".to_string(),
                        ));
                        let _ = sender_clone.send(AppMsg::ProcessFinished(
                            instance_path.clone(),
                            0,
                            start_time_chrono,
                            Utc::now(),
                        ));
                        let channel = instance
                            .bedrock_channel
                            .unwrap_or(crate::backend::instance::manager::BedrockChannel::Stable);
                        let version = instance
                            .minecraft_version
                            .clone()
                            .unwrap_or_else(|| "latest".to_string());
                        let _ = sender_clone.send(AppMsg::BedrockDownloadStart {
                            channel,
                            version,
                            instance_runtime_override: instance.bedrock_runtime_override.clone(),
                            custom_game_dir: instance.bedrock_game_dir.clone(),
                        });
                        return;
                    }

                    let (preauth_device_path, msa_refresh_token) = if let Some(acct) =
                        crate::backend::auth::bedrock::get_active_bedrock_account(&config_clone)
                    {
                        let _ = sender_clone.send(AppMsg::ConsoleLog(
                            instance_path.clone(),
                            format!("Preparing Xbox Live session for {}...\n", acct.gamertag),
                        ));
                        match crate::backend::auth::bedrock::prepare_bedrock_session(
                            &bedrock_data_dir,
                            acct,
                        ) {
                            Ok((updated_acct, preauth_path)) => {
                                if updated_acct.refresh_token != acct.refresh_token
                                    || updated_acct.gamertag != acct.gamertag
                                {
                                    let _ = sender_clone.send(AppMsg::BedrockAccountUpdated(
                                        updated_acct.clone(),
                                    ));
                                }
                                (Some(preauth_path), Some(updated_acct.refresh_token))
                            }
                            Err(e) => {
                                let _ = sender_clone.send(AppMsg::ConsoleLog(
                                    instance_path.clone(),
                                    format!(
                                        "Xbox Live pre-auth failed ({}). Launching in offline mode...\n",
                                        e
                                    ),
                                ));
                                (None, None)
                            }
                        }
                    } else {
                        let _ = sender_clone.send(AppMsg::ConsoleLog(
                            instance_path.clone(),
                            "No Bedrock Xbox Live account signed in — launching in offline mode. Sign in under Accounts for Friends, Servers & Realms.\n".to_string(),
                        ));
                        (None, None)
                    };

                    let bedrock_opts = crate::backend::instance::bedrock_launcher::BedrockLaunchOptions {
                        bedrock_data_dir: bedrock_data_dir.clone(),
                        global_runtime_override: config_clone.bedrock_runtime_path.clone(),
                        preauth_device_path,
                        msa_refresh_token,
                    };

                    let _ = sender_clone.send(AppMsg::ConsoleLog(
                        instance_path.clone(),
                        format!("Launching Bedrock instance '{}' via GDK-Proton/WineGDK...\n", instance.name),
                    ));

                    match crate::backend::instance::bedrock_launcher::launch_bedrock_instance(
                        &instance,
                        &bedrock_opts,
                    ) {
                        Ok(mut child) => {
                            let stdout = child.stdout.take();
                            let stderr = child.stderr.take();
                            {
                                let mut guard = game_process.lock().unwrap();
                                *guard = Some(child);
                            }

                            let _ = sender_clone.send(AppMsg::InstanceLaunched(
                                instance_path.clone(),
                                start_time_chrono.timestamp() as u64,
                            ));

                            let s_out = sender_clone.clone();
                            let ip_out = instance_path.clone();
                            if let Some(out) = stdout {
                                thread::spawn(move || {
                                    let mut reader = BufReader::new(out);
                                    let mut line = String::new();
                                    let mut batch = String::new();
                                    let mut last_send = std::time::Instant::now();
                                    while let Ok(n) = reader.read_line(&mut line) {
                                        if n == 0 {
                                            break;
                                        }
                                        batch.push_str(&line);
                                        line.clear();
                                        if batch.len() >= 8192
                                            || last_send.elapsed()
                                                >= std::time::Duration::from_millis(100)
                                        {
                                            let _ = s_out.send(AppMsg::ConsoleLog(
                                                ip_out.clone(),
                                                std::mem::take(&mut batch),
                                            ));
                                            last_send = std::time::Instant::now();
                                        }
                                    }
                                    if !batch.is_empty() {
                                        let _ = s_out.send(AppMsg::ConsoleLog(ip_out, batch));
                                    }
                                });
                            }

                            let s_err = sender_clone.clone();
                            let ip_err = instance_path.clone();
                            if let Some(err) = stderr {
                                thread::spawn(move || {
                                    let mut reader = BufReader::new(err);
                                    let mut line = String::new();
                                    let mut batch = String::new();
                                    let mut last_send = std::time::Instant::now();
                                    while let Ok(n) = reader.read_line(&mut line) {
                                        if n == 0 {
                                            break;
                                        }
                                        batch.push_str(&line);
                                        line.clear();
                                        if batch.len() >= 8192
                                            || last_send.elapsed()
                                                >= std::time::Duration::from_millis(100)
                                        {
                                            let _ = s_err.send(AppMsg::ConsoleLog(
                                                ip_err.clone(),
                                                std::mem::take(&mut batch),
                                            ));
                                            last_send = std::time::Instant::now();
                                        }
                                    }
                                    if !batch.is_empty() {
                                        let _ = s_err.send(AppMsg::ConsoleLog(ip_err, batch));
                                    }
                                });
                            }

                            loop {
                                let is_done = {
                                    let mut guard = game_process.lock().unwrap();
                                    if let Some(ref mut c) = *guard {
                                        match c.try_wait() {
                                            Ok(Some(status)) => Some(status),
                                            Ok(None) => None,
                                            Err(_) => Some(std::process::ExitStatus::default()),
                                        }
                                    } else {
                                        Some(std::process::ExitStatus::default())
                                    }
                                };

                                if let Some(exit_status) = is_done {
                                    let duration = start_time.elapsed().as_secs();
                                    let mut guard = game_process.lock().unwrap();
                                    *guard = None;

                                    let _ = sender_clone.send(AppMsg::ConsoleLog(
                                        instance_path.clone(),
                                        format!("\nBedrock process exited with status: {}\n", exit_status),
                                    ));
                                    let _ = sender_clone.send(AppMsg::ProcessFinished(
                                        instance_path.clone(),
                                        duration,
                                        start_time_chrono,
                                        Utc::now(),
                                    ));
                                    break;
                                }
                                thread::sleep(std::time::Duration::from_millis(250));
                            }
                        }
                        Err(e) => {
                            let _ = sender_clone.send(AppMsg::ConsoleLog(
                                instance_path.clone(),
                                format!("Bedrock launch failed: {}\n", e),
                            ));
                            let _ = sender_clone.send(AppMsg::ShowToast(format!(
                                "Bedrock launch failed: {}",
                                e
                            )));
                            let _ = sender_clone.send(AppMsg::ProcessFinished(
                                instance_path.clone(),
                                0,
                                start_time_chrono,
                                Utc::now(),
                            ));
                        }
                    }
                    return;
                }

                // 1. Auto-refresh active Microsoft account token in background if expired or expiring soon (< 1 hour)
                let mut active_account = initial_account;
                if let Some(ref account) = active_account {
                    if account.account_type == crate::backend::auth::microsoft::AccountType::Microsoft {
                        let status = crate::backend::auth::account::verify_account_status(account);
                        if matches!(status, crate::backend::auth::account::AccountStatus::Expired | crate::backend::auth::account::AccountStatus::ExpiringSoon) {
                            let client_id = config_clone.microsoft_client_id.clone().unwrap_or_else(|| "00000000402b5328".to_string());
                            if let Ok(refreshed) = crate::backend::auth::account::refresh_single_account(account, &client_id) {
                                let _ = sender_clone.send(AppMsg::RefreshAccountResult(Ok(refreshed.clone())));
                                active_account = Some(refreshed);
                            }
                        }
                    }
                }
                options.account = active_account;

                // 2. Pre-launch asset & component check in background
                if !check_instance_assets(&instance, &options) {
                    let _ = sender_clone.send(AppMsg::ConsoleLog(
                        instance_path.clone(),
                        "Missing game components or libraries. Starting download...\n".to_string(),
                    ));
                    let _ = sender_clone.send(AppMsg::ProcessFinished(
                        instance_path.clone(),
                        0,
                        start_time_chrono,
                        Utc::now(),
                    ));

                    if let Some(mc_version) = &instance.minecraft_version {
                        match find_version_by_id(mc_version) {
                            Ok(Some(v)) => {
                                let (loader, loader_ver) = instance.get_loader_info();
                                let _ = sender_clone
                                    .send(AppMsg::DownloadStart(v.raw, loader, loader_ver));
                            }
                            _ => {
                                let _ = sender_clone.send(AppMsg::ConsoleLog(
                                    instance_path.clone(),
                                    format!(
                                        "Could not resolve Minecraft version {} for download.\n",
                                        mc_version
                                    ),
                                ));
                                let _ = sender_clone.send(AppMsg::ShowToast(format!("Failed to resolve Minecraft version {}", mc_version)));
                                let _ = sender_clone
                                    .send(AppMsg::DownloadError("Version resolution failed".into()));
                            }
                        }
                    }
                    return;
                }

                let max_mem = options.max_memory;
                let min_mem = options.min_memory;

                let is_flatpak = std::path::Path::new("/.flatpak-info").exists()
                    || std::env::var("FLATPAK_ID").is_ok();

                let mc_ver = instance.minecraft_version.as_deref().unwrap_or("1.20.1");
                let required_ver = crate::backend::runtime::java::get_required_java_version(mc_ver);

                let selected_probed = if options.is_java_automatic {
                    let launcher_dir = options.mc_data_path.join("java");
                    let available = crate::backend::runtime::java::find_java_versions(Some(&launcher_dir));
                    let matching = available.into_iter().find(|j| {
                        crate::backend::runtime::java::get_java_major_version(&j.version) == Some(required_ver)
                    });
                    match matching {
                        Some(j) => {
                            options.java_path = j.path.clone();
                            Some(j)
                        }
                        None => {
                            let _ = sender_clone.send(AppMsg::ConsoleLog(
                                instance_path.clone(),
                                format!("No suitable Java {} found automatically. Please install it or set a custom Java path in instance settings.\n", required_ver),
                            ));
                            let _ = sender_clone.send(AppMsg::ShowToast(format!("Java {} not found for '{}'. Please install Java in Settings.", required_ver, instance.name)));
                            let _ = sender_clone.send(AppMsg::ProcessFinished(
                                instance_path.clone(),
                                0,
                                start_time_chrono,
                                Utc::now(),
                            ));
                            return;
                        }
                    }
                } else {
                    crate::backend::runtime::java::probe_java(&options.java_path)
                };

                let _ = sender_clone.send(AppMsg::ConsoleLog(
                    instance_path.clone(),
                    format!("Launching instance '{}'...\n", instance.name),
                ));

                match launch_instance(&instance, options.clone()) {
                    Ok(mut child) => {
                        let stdout = child.stdout.take();
                        let stderr = child.stderr.take();

                        {
                            let mut guard = game_process.lock().unwrap();
                            *guard = Some(child);
                        }

                        let _ = sender_clone.send(AppMsg::InstanceLaunched(
                            instance_path.clone(),
                            start_time_chrono.timestamp() as u64,
                        ));

                        let s_clone = sender_clone.clone();
                        let ip_clone = instance_path.clone();
                        if let Some(out) = stdout {
                            thread::spawn(move || {
                                let mut reader = BufReader::new(out);
                                let mut line = String::new();
                                let mut batch = String::new();
                                let mut last_send = std::time::Instant::now();

                                while let Ok(n) = reader.read_line(&mut line) {
                                    if n == 0 {
                                        break;
                                    }
                                    batch.push_str(&line);
                                    line.clear();

                                    if batch.len() > 4096 || last_send.elapsed() >= std::time::Duration::from_millis(50) {
                                        let _ = s_clone.send(AppMsg::ConsoleLog(ip_clone.clone(), std::mem::take(&mut batch)));
                                        last_send = std::time::Instant::now();
                                    }
                                }
                                if !batch.is_empty() {
                                    let _ = s_clone.send(AppMsg::ConsoleLog(ip_clone, batch));
                                }
                            });
                        }

                        let s_clone_err = sender_clone.clone();
                        let ip_clone_err = instance_path.clone();
                        if let Some(err) = stderr {
                            thread::spawn(move || {
                                let mut reader = BufReader::new(err);
                                let mut line = String::new();
                                let mut batch = String::new();
                                let mut last_send = std::time::Instant::now();

                                while let Ok(n) = reader.read_line(&mut line) {
                                    if n == 0 {
                                        break;
                                    }
                                    batch.push_str(&line);
                                    line.clear();

                                    if batch.len() > 4096 || last_send.elapsed() >= std::time::Duration::from_millis(50) {
                                        let _ = s_clone_err.send(AppMsg::ConsoleLog(ip_clone_err.clone(), std::mem::take(&mut batch)));
                                        last_send = std::time::Instant::now();
                                    }
                                }
                                if !batch.is_empty() {
                                    let _ = s_clone_err.send(AppMsg::ConsoleLog(ip_clone_err, batch));
                                }
                            });
                        }

                        loop {
                            let is_done = {
                                let mut guard = game_process.lock().unwrap();
                                if let Some(ref mut c) = *guard {
                                    match c.try_wait() {
                                        Ok(Some(status)) => Some(status),
                                        Ok(None) => None,
                                        Err(_) => Some(std::process::ExitStatus::default()),
                                    }
                                } else {
                                    Some(std::process::ExitStatus::default())
                                }
                            };

                            if let Some(exit_status) = is_done {
                                let duration = start_time.elapsed().as_secs();
                                let mut guard = game_process.lock().unwrap();
                                *guard = None;

                                let _ = sender_clone.send(AppMsg::ConsoleLog(
                                    instance_path.clone(),
                                    format!("\nProcess exited with status: {}\n", exit_status),
                                ));

                                if !exit_status.success() {
                                    let flatpak_tip = if crate::config::is_portal_path(&instance_path) {
                                        "\n⚠️ Portal Path Detected: This instance is stored in a virtual document portal path (/run/user/.../doc/).\nJava cannot initialize its working directory inside virtual FUSE mounts ('Could not determine current working directory').\nSolution: Use Flatseal (or 'flatpak override --user --filesystem=/path') to grant direct access to your real drive, then update the path in Settings."
                                    } else if is_flatpak {
                                        "\nNote: You are running Obelisk in Flatpak. Ensure Java paths are accessible to the sandbox (e.g. within ~/.var/app/ or system runtime)."
                                    } else {
                                        ""
                                    };

                                    let diagnosis = format!(
                                        "== Crash / Launch Failure Diagnosis ==\n• Required Java Version: Java {}\n• Selected Java Path: {}\n• Detected Java Version: {}\n• Compatibility Check: {}\n• Memory Allocation: Max {}MB, Min {}MB{}\n======================================\n",
                                        required_ver,
                                        options.java_path.display(),
                                        selected_probed.as_ref().map(|j| j.version.as_str()).unwrap_or("Unknown"),
                                        if selected_probed.is_some() && crate::backend::runtime::java::get_java_major_version(&selected_probed.as_ref().unwrap().version).unwrap_or(0) == required_ver {
                                            "Java version seems correct."
                                        } else {
                                            "Java version seems incorrect! Try installing and using another java version."
                                        },
                                        max_mem,
                                        min_mem,
                                        flatpak_tip
                                    );

                                    let _ = sender_clone
                                        .send(AppMsg::ConsoleLog(instance_path.clone(), diagnosis));
                                }

                                let _ = sender_clone.send(AppMsg::ProcessFinished(
                                    instance_path.clone(),
                                    duration,
                                    start_time_chrono,
                                    Utc::now(),
                                ));
                                break;
                            }
                            thread::sleep(std::time::Duration::from_millis(500));
                        }
                    }
                    Err(e) => {
                        let _ = sender_clone.send(AppMsg::ConsoleLog(
                            instance_path.clone(),
                            format!("Launch failed: {}\n", e),
                        ));
                        let _ = sender_clone.send(AppMsg::ShowToast(format!("Failed to launch '{}': {}", instance.name, e)));
                        let _ = sender_clone.send(AppMsg::ProcessFinished(
                            instance_path.clone(),
                            0,
                            start_time_chrono,
                            Utc::now(),
                        ));
                    }
                }
            });
        }
    }

    pub(crate) fn handle_console_log(&mut self, path: PathBuf, msg: String) {
        let is_active = Some(&path) == self.get_active_instance_path().as_ref();
        let had_logs = self.get_active_instance_has_logs();

        self.instance_logs
            .entry(path.clone())
            .or_default()
            .push(msg.clone());

        let query = self.console_search_query.to_lowercase();
        if query.is_empty() || msg.to_lowercase().contains(&query) {
            let buf = self.get_console_buffer(&path);
            let mut iter = buf.end_iter();
            buf.insert(&mut iter, &msg);

            // Only notify console if it transitions from empty to having logs.
            // Do NOT re-render summary or re-bind TextBuffer on every log line!
            if is_active && !had_logs {
                self.instance_console.emit(ConsoleInput::Update {
                    buffer: buf,
                    status: self.get_instance_status(&path),
                    has_any_logs: true,
                });
            }
        }
    }

    pub(crate) fn handle_process_finished(
        &mut self,
        sender: &ComponentSender<AppModel>,
        path: PathBuf,
        duration: u64,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
    ) {
        let is_active = Some(&path) == self.get_active_instance_path().as_ref();
        self.instance_statuses.remove(&path);

        if duration > 0 {
            let _ = crate::backend::instance::manager::update_instance_playtime(&path, duration);
        }

        let mut found = false;
        let mut instance_id = String::new();
        for inst in &mut self.instances {
            if inst.path == path {
                inst.total_time_played += duration;
                instance_id = inst.id.clone();
                found = true;
                break;
            }
        }

        if found && duration > 0 {
            if !instance_id.is_empty() {
                self.playtime_manager.add_session(PlaySession {
                    instance_id: instance_id.clone(),
                    start_time: start,
                    end_time: end,
                    duration_seconds: duration,
                });
            }

            self.config.total_playtime += duration;
            let _ = self.config.save();
        }
        self.rebuild_overview();

        if is_active {
            let inst = self.instances.get(self.selected_instance.unwrap()).cloned();
            self.instance_summary
                .emit(SummaryInput::Update(Box::new(inst), InstanceStatus::NotRunning));
            self.instance_console.emit(ConsoleInput::Update {
                buffer: self.get_active_console_buffer(),
                status: InstanceStatus::NotRunning,
                has_any_logs: self.get_active_instance_has_logs(),
            });

            let sender_clone = sender.input_sender().clone();
            let path_clone = path.clone();
            crate::backend::core::tasks::spawn_io(move || {
                if let Some(inst) = scan_single_instance(&path_clone, true) {
                    let _ = sender_clone.send(AppMsg::SelectedInstanceUpdated(inst));
                }
            });
        }
    }

    pub(crate) fn handle_clear_console(&mut self, path: PathBuf) {
        if let Some(logs) = self.instance_logs.get_mut(&path) {
            logs.clear();
        }
        self.rebuild_console_buffer(&path);
        if Some(&path) == self.get_active_instance_path().as_ref() {
            self.instance_console.emit(ConsoleInput::Update {
                buffer: self.get_active_console_buffer(),
                status: self.get_active_instance_status(),
                has_any_logs: self.get_active_instance_has_logs(),
            });
        }
    }

    pub(crate) fn handle_set_console_search_query(&mut self, query: String) {
        self.console_search_query = query;
        if let Some(path) = self.get_active_instance_path() {
            self.rebuild_console_buffer(&path);
            self.instance_console.emit(ConsoleInput::Update {
                buffer: self.get_active_console_buffer(),
                status: self.get_active_instance_status(),
                has_any_logs: self.get_active_instance_has_logs(),
            });
        }
    }

    pub(crate) fn handle_instance_launched(&mut self, path: PathBuf, timestamp: u64) {
        self.instance_statuses
            .insert(path.clone(), InstanceStatus::Running);
        for inst in &mut self.instances {
            if inst.path == path {
                inst.last_launched = Some(timestamp);
                break;
            }
        }
        self.rebuild_overview();
        if Some(&path) == self.get_active_instance_path().as_ref() {
            let inst = self.instances.get(self.selected_instance.unwrap()).cloned();
            self.instance_summary
                .emit(SummaryInput::Update(Box::new(inst), InstanceStatus::Running));
            self.instance_console.emit(ConsoleInput::Update {
                buffer: self.get_active_console_buffer(),
                status: InstanceStatus::Running,
                has_any_logs: self.get_active_instance_has_logs(),
            });
        }
    }
}
