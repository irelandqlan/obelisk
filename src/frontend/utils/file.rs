use relm4::gtk;

/// Returns true only for safe `http://` or `https://` URLs.
pub fn is_safe_http_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .map(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .unwrap_or(false)
}

pub fn open_instance_subfolder(base_dir: &std::path::Path, subfolder: &str) {
    let target_dir = if subfolder.is_empty() {
        base_dir.to_path_buf()
    } else {
        match crate::backend::core::fs_utils::safe_join_relative(base_dir, subfolder) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Refusing to open unsafe subfolder '{}': {}", subfolder, e);
                return;
            }
        }
    };
    if !target_dir.exists() {
        let _ = std::fs::create_dir_all(&target_dir);
    }

    let file = gtk::gio::File::for_path(&target_dir);
    let launcher = gtk::FileLauncher::new(Some(&file));
    launcher.launch(None::<&gtk::Window>, None::<&gtk::gio::Cancellable>, move |res| {
        if let Err(e) = res {
            eprintln!("FileLauncher failed to open {:?}: {}. Falling back to xdg-open.", target_dir, e);
            let _ = std::process::Command::new("xdg-open")
                .arg("--")
                .arg(&target_dir)
                .spawn();
        }
    });
}

pub fn open_url(url: &str) {
    let trimmed = url.trim();
    if !is_safe_http_url(trimmed) {
        eprintln!("Refusing to open URL with disallowed scheme: {:?}", trimmed);
        return;
    }
    if !gtk::is_initialized_main_thread() {
        let url_owned = trimmed.to_string();
        gtk::glib::idle_add_once(move || open_url(&url_owned));
        return;
    }
    let launcher = gtk::UriLauncher::new(trimmed);
    launcher.launch(None::<&gtk::Window>, None::<&gtk::gio::Cancellable>, {
        let url_clone = trimmed.to_string();
        move |res| {
            if let Err(e) = res {
                eprintln!("UriLauncher failed to open '{}': {}. Falling back to launch_default_for_uri.", url_clone, e);
                // Fallback to GIO AppInfo
                let launched = gtk::gio::AppInfo::launch_default_for_uri(&url_clone, None::<&gtk::gio::AppLaunchContext>).is_ok();
                if !launched {
                    eprintln!("launch_default_for_uri failed. Falling back to xdg-open.");
                    let _ = std::process::Command::new("xdg-open")
                        .arg("--")
                        .arg(&url_clone)
                        .spawn();
                }
            }
        }
    });
}
