#![allow(clippy::needless_borrow)]

pub mod backend;
pub mod config;
pub mod frontend;

use crate::config::Config;
use crate::frontend::app::AppModel;
use relm4::prelude::*;

struct SandboxGuard(Option<std::path::PathBuf>);

impl Drop for SandboxGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            match std::fs::remove_dir_all(&dir) {
                Ok(_) => println!("[Obelisk] Cleaned up sandbox directory: {}", dir.display()),
                Err(e) => eprintln!(
                    "[Obelisk] Failed to clean up sandbox directory {}: {}",
                    dir.display(),
                    e
                ),
            }
        }
    }
}

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();
    let is_demo = raw_args.iter().any(|arg| arg == "--demo" || arg == "-d");
    let is_sandbox = raw_args
        .iter()
        .any(|arg| arg == "--sandbox" || arg == "-s" || arg == "--fresh");
    let gtk_args: Vec<String> = raw_args
        .into_iter()
        .filter(|arg| {
            arg != "--demo"
                && arg != "-d"
                && arg != "--sandbox"
                && arg != "-s"
                && arg != "--fresh"
        })
        .collect();

    let _sandbox_guard = if is_sandbox {
        let sandbox_root = std::env::temp_dir().join(format!(
            "obelisk-sandbox-{}",
            uuid::Uuid::new_v4().simple()
        ));
        for sub in ["config/obelisk", "data/obelisk", "cache/obelisk"] {
            let _ = std::fs::create_dir_all(sandbox_root.join(sub));
        }
        println!(
            "[Obelisk] Running in SANDBOX mode (fresh profile). Temporary data at: {}",
            sandbox_root.display()
        );
        Config::enable_sandbox(sandbox_root.clone());
        SandboxGuard(Some(sandbox_root))
    } else {
        SandboxGuard(None)
    };

    // ── Register custom icon GResource bundle ────────────────────────────
    // The binary blob is compiled into the executable at build time so no
    // external file access is needed at runtime.
    let resources = gtk::gio::Resource::from_data(&gtk::glib::Bytes::from_static(include_bytes!(
        concat!(env!("CARGO_MANIFEST_DIR"), "/data/resources.gresource")
    )))
    .expect("Failed to load GResource bundle");
    gtk::gio::resources_register(&resources);

    let mut config = if is_demo {
        println!("[Obelisk] Running in DEMO / SCREENSHOT mode with mock data.");
        crate::backend::core::demo::create_demo_config()
    } else {
        Config::load()
    };
    config.is_demo = is_demo;

    let app = if is_sandbox {
        RelmApp::new("io.github.irelandqlan.Obelisk.Sandbox")
    } else {
        RelmApp::new("io.github.irelandqlan.Obelisk")
    };

    // ── Register icon search path so GTK finds our bundled SVGs ──────────
    // GTK must be initialised (i.e. RelmApp created) before touching the
    // default display / icon theme.
    if let Some(display) = gtk::gdk::Display::default() {
        let icon_theme = gtk::IconTheme::for_display(&display);
        icon_theme.add_resource_path("/io/github/irelandqlan/Obelisk/icons");
    }

    relm4::set_global_css(
        "
        .console-view {
            background-color: #1e1e1e;
            color: #d4d4d4;
            border-radius: 12px;
            border: 1px solid rgba(255, 255, 255, 0.1);
        }
        .console-text {
            background-color: transparent;
            color: inherit;
            font-family: 'JetBrains Mono', 'Fira Code', monospace;
            font-size: 13px;
        }
        .menu-box {
            padding: 0px;
        }
        .menu-btn {
            border-radius: 8px;
            padding: 4px 10px;
            margin: 0px 0px;
            font-weight: normal;
            transition: none;
        }
        .menu-btn:hover {
            background-color: color-mix(in srgb, currentColor 8%, transparent);
        }
        checkbutton.menu-btn {
            border-radius: 8px;
            padding: 5px 10px;
            margin: 0px 0px;
            font-weight: normal;
            transition: none;
        }
        checkbutton.menu-btn:hover {
            background-color: color-mix(in srgb, currentColor 8%, transparent);
        }
        .menu-subtitle {
            font-weight: bold;
            opacity: 0.55;
            margin-top: 6px;
            margin-bottom: 4px;
        }
        .shortcut-badge {
            background-color: color-mix(in srgb, currentColor 8%, transparent);
            border-radius: 6px;
            padding: 2px 8px;
        }
        .pill-badge {
            background-color: color-mix(in srgb, currentColor 8%, transparent);
            border-radius: 999px;
            padding: 2px 8px;
            font-size: 13px;
            font-weight: 500;
        }

        .button-more-description {
            padding: 0px 16px;
        }

        .desc-image-link {
            background-color: color-mix(in srgb, currentColor 8%, transparent);
            border: none;
            border-radius: 6px;
            box-shadow: none;
            padding: 4px 10px;
            min-height: 0;
            min-width: 0;
            font-size: 13px;
            font-weight: 500;
            transition: background-color 150ms ease;
        }

        .desc-image-link:hover {
            background-color: color-mix(in srgb, currentColor 14%, transparent);
        }

        .desc-image-link:active {
            background-color: color-mix(in srgb, currentColor 20%, transparent);
        }

        .desc-image-link:focus:not(:focus-visible) {
            outline: none;
            box-shadow: none;
        }

        .desc-image-btn {
            background: transparent;
            background-color: transparent;
            border: none;
            border-radius: 6px;
            box-shadow: none;
            padding: 0;
            margin: 0;
            min-height: 0;
            min-width: 0;
            transition: opacity 150ms ease;
        }

        .desc-image-btn:hover {
            background: transparent;
            background-color: transparent;
            box-shadow: none;
            opacity: 0.9;
        }

        .desc-image-btn:active {
            background: transparent;
            background-color: transparent;
            box-shadow: none;
            opacity: 0.8;
        }

        .desc-image-btn:focus:not(:focus-visible) {
            outline: none;
            box-shadow: none;
        }

        .desc-separator {
            margin-top: 6px;
            margin-bottom: 6px;
            opacity: 0.45;
        }

        /* ── Overview Grid ────────────────────────────────────────────── */

        .overview-root {
            background-color: transparent;
        }

        .header-separator {
            opacity: 1;
            background-color: color-mix(in srgb, var(--window-fg-color) 10%, transparent);
        }

        .overview-card-child {
            background: transparent;
            border: none;
            box-shadow: none;
            padding: 0;
            margin: 0;
            transition: none;
        }

        .overview-card {
            background-color: var(--card-bg-color);
            border: none;
            border-radius: 12px;
            box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
            transition: background-color 200ms ease, box-shadow 200ms ease;
        }

        .overview-card:hover {
            background-color: color-mix(in srgb, var(--window-fg-color) 5%, var(--card-bg-color));
            box-shadow: 0 4px 12px rgba(0, 0, 0, 0.22);
        }

        .overview-card:active {
            background-color: color-mix(in srgb, var(--accent-color) 15%, var(--card-bg-color));
        }

        .overview-grid-mode flowboxchild:hover .overview-card {
            background-color: color-mix(in srgb, var(--window-fg-color) 5%, var(--card-bg-color));
            box-shadow: 0 4px 12px rgba(0, 0, 0, 0.22);
        }

        .overview-grid-mode flowboxchild:selected .overview-card {
            background-color: color-mix(in srgb, var(--accent-color) 15%, var(--card-bg-color));
        }

        /* Prevent double backgrounds on Discover flowbox items */
        .overview-grid flowboxchild {
            background: transparent;
            border: none;
            box-shadow: none;
            padding: 0;
            margin: 0;
        }
        .overview-grid flowboxchild:hover {
            background: transparent;
            border: none;
            box-shadow: none;
        }
        .overview-grid flowboxchild:selected {
            background: transparent;
            border: none;
            box-shadow: none;
        }

        /* Featured Carousel Container & Items */
        .featured-carousel-container {
            background-color: var(--card-bg-color);
            border-radius: 12px;
            border: none;
            box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
            transition: background-color 300ms ease, box-shadow 200ms ease;
        }

        .featured-carousel-item {
            background-color: transparent;
            background-image: none;
            border: none;
            box-shadow: none;
            border-radius: 12px;
            transition: background-color 200ms ease;
        }
        .featured-carousel-item:hover {
            background-color: rgba(255, 255, 255, 0.05);
            background-image: none;
            border: none;
            box-shadow: none;
        }
        .featured-carousel-item:active {
            background-color: rgba(255, 255, 255, 0.08);
            background-image: none;
            border: none;
            box-shadow: none;
        }

        /* Carousel Navigation Overlay Buttons */
        .carousel-nav-btn {
            background-color: transparent;
            color: var(--window-fg-color);
            border-radius: 999px;
            padding: 4px;
            margin: 0 12px;
            min-width: 28px;
            min-height: 28px;
            transition: background-color 200ms, opacity 200ms;
            opacity: 0.7;
        }
        .carousel-nav-btn:hover {
            background-color: color-mix(in srgb, var(--window-fg-color) 15%, transparent);
            color: var(--window-fg-color);
            opacity: 1.0;
        }
        .carousel-nav-btn:active {
            background-color: color-mix(in srgb, var(--window-fg-color) 25%, transparent);
            color: var(--window-fg-color);
            opacity: 1.0;
        }

        .overview-card-title {
            font-weight: 600;
            font-size: 14px;
            color: var(--window-fg-color);
        }

        .overview-card-subtitle {
            font-size: 12px;
            opacity: 0.55;
        }

        .overview-card-icon {
            border-radius: 8px;
        }

        .screenshot-img {
            border-radius: 8px;
        }

        .overview-card-stats {
            font-size: 11px;
            opacity: 0.45;
            margin-top: 2px;
        }

        /* ── Badges ───────────────────────────────────────────────────── */

        .overview-badge {
            font-size: 11px;
            font-weight: 600;
            padding: 2px 8px;
            border-radius: 999px;
            min-height: 18px;
        }

        .overview-version-badge {
            background-color: color-mix(in srgb, var(--accent-color) 15%, transparent);
            color: var(--accent-color);
        }

        .overview-loader-fabric {
            background-color: color-mix(in srgb, #5CB3A5 18%, transparent);
            color: #5CB3A5;
        }

        .overview-loader-forge {
            background-color: color-mix(in srgb, #DBA154 18%, transparent);
            color: #DBA154;
        }

        .overview-loader-quilt {
            background-color: color-mix(in srgb, #A477C8 18%, transparent);
            color: #A477C8;
        }

        .overview-loader-neoforge {
            background-color: color-mix(in srgb, #E05A50 18%, transparent);
            color: #E05A50;
        }

        .overview-loader-generic {
            background-color: color-mix(in srgb, currentColor 10%, transparent);
        }

        /* ── List Mode Refinements ─────────────────────────────────────── */
        .overview-list-mode flowboxchild {
            padding: 0;
            margin: 0;
            border-radius: 12px;
        }

        .overview-list-card {
            background-color: var(--card-bg-color);
            border: none;
            border-radius: 12px;
            padding: 12px 16px;
            box-shadow: 0 2px 6px rgba(0, 0, 0, 0.12);
            transition: background-color 200ms ease, box-shadow 200ms ease;
        }

        .overview-list-mode flowboxchild:hover .overview-list-card {
            background-color: color-mix(in srgb, var(--window-fg-color) 5%, var(--card-bg-color));
            box-shadow: 0 4px 10px rgba(0, 0, 0, 0.18);
        }

        .overview-list-mode flowboxchild:selected .overview-list-card {
            background-color: color-mix(in srgb, var(--accent-color) 15%, var(--card-bg-color));
        }

        .overview-list-mode flowboxchild.menu-open .overview-list-card {
            background-color: color-mix(in srgb, var(--window-fg-color) 5%, var(--card-bg-color));
        }

        /* ── Monospace Terminal Log View ───────────────────────────────── */
        .terminal-log-view {
            font-family: 'JetBrains Mono', 'Fira Code', monospace;
            font-size: 11px;
            background-color: #121212;
            color: #d4d4d4;
            padding: 8px;
            border-radius: 6px;
        }

        /* ── Nautilus-style Floating OSD bubble ─────────────────────── */
        .floating-bar {
            background-color: var(--popover-bg-color);
            border-radius: 12px;
            padding: 4px 12px;
            margin: 2px;
        }
        .floating-bar label {
            font-size: 13px;
        }

        /* ── Instance Editor List (Nautilus-style neutral hover/select) ─ */
        .editor-list {
            background-color: transparent;
        }
        .editor-list row {
            border-radius: 6px;
            margin: 1px 0;
        }
        .editor-list row:hover {
            background-color: color-mix(in srgb, currentColor 6%, transparent);
        }
        .editor-list row:selected {
            background-color: color-mix(in srgb, currentColor 12%, transparent);
            color: var(--window-fg-color);
        }
        .editor-list row:selected:hover {
            background-color: color-mix(in srgb, currentColor 16%, transparent);
        }
        .download-progress-circle {
            color: var(--accent-color);
            transform: scale(1.25);
        }

        .single-carousel-dot {
            background-color: var(--window-fg-color);
            border-radius: 999px;
            min-width: 6px;
            min-height: 6px;
            margin: 6px 0;
            opacity: 0.85;
        }
    ",
    );

    app.with_args(gtk_args).run::<AppModel>(config);
}
