use crate::backend::instance::modpack::ModpackInfo;
use crate::frontend::utils::format::{
    escape_pango as escape, format_downloads, format_relative_iso,
};
use adw::prelude::*;
use gtk::gdk;
use relm4::factory::FactoryVecDeque;
use relm4::prelude::*;
use std::collections::HashSet;

/// Normalize a modpack title/slug or instance name for loose installed matching.
pub fn normalize_pack_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Returns true if the given modpack appears to match an installed instance name.
pub fn is_pack_installed(info: &ModpackInfo, installed_keys: &HashSet<String>) -> bool {
    if installed_keys.is_empty() {
        return false;
    }
    let title_key = normalize_pack_key(&info.title);
    let slug_key = normalize_pack_key(&info.slug);
    (!title_key.is_empty() && installed_keys.contains(&title_key))
        || (!slug_key.is_empty() && installed_keys.contains(&slug_key))
}

/// Maps a loader display label to the existing launcher badge CSS class.
pub fn loader_badge_class(loader: &str) -> &'static str {
    match loader.to_ascii_lowercase().as_str() {
        "fabric" => "overview-loader-fabric",
        "forge" => "overview-loader-forge",
        "quilt" => "overview-loader-quilt",
        "neoforge" => "overview-loader-neoforge",
        _ => "overview-loader-generic",
    }
}

/// Builds a concise plain-text tooltip for a modpack card.
fn build_card_tooltip(info: &ModpackInfo, installed: bool) -> String {
    let mut lines = Vec::new();
    if let Some(ref author) = info.author {
        lines.push(format!("{} — by {}", info.title, author));
    } else {
        lines.push(info.title.clone());
    }
    if !info.description.is_empty() {
        lines.push(info.description.clone());
    }
    let mut meta = vec![format!("{} downloads", format_downloads(info.downloads))];
    if let Some(updated) = info.date_modified.as_deref().and_then(format_relative_iso) {
        meta.push(format!("Updated {}", updated));
    }
    if installed {
        meta.push("Installed".to_string());
    }
    lines.push(meta.join(" · "));
    lines.join("\n")
}

/// Normalizes whitespace/newlines so card descriptions never trigger extra line height.
fn clean_card_description(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Formats compact card footer metadata (downloads or relative update age).
fn format_card_compact_stat(info: &ModpackInfo) -> String {
    match info.date_modified.as_deref().and_then(format_relative_iso) {
        Some(updated) => format!("{} · {}", format_downloads(info.downloads), updated),
        None => format_downloads(info.downloads),
    }
}

/// Formats carousel footer stats (downloads + optional updated age).
fn format_carousel_stats(info: &ModpackInfo) -> String {
    let dl = format!("{} downloads", format_downloads(info.downloads));
    match info.date_modified.as_deref().and_then(format_relative_iso) {
        Some(updated) => format!("{} · {}", dl, updated),
        None => dl,
    }
}

/// Appends metadata badges (latest MC version, primary loader, and up to `max_genres` genre tags).
fn populate_badges_box(container: &gtk::Box, info: &ModpackInfo, max_genres: usize) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    if let Some(version) = info.latest_game_version() {
        let lbl = gtk::Label::new(Some(version));
        lbl.set_css_classes(&["overview-badge", "overview-version-badge"]);
        lbl.set_valign(gtk::Align::Center);
        container.append(&lbl);
    }

    if let Some(loader) = info.loaders().first() {
        let lbl = gtk::Label::new(Some(loader));
        lbl.set_css_classes(&["overview-badge", loader_badge_class(loader)]);
        lbl.set_valign(gtk::Align::Center);
        container.append(&lbl);
    }

    for genre in info.genre_labels(max_genres) {
        let lbl = gtk::Label::new(Some(&genre));
        lbl.set_css_classes(&["overview-badge", "overview-loader-generic", "dim-label"]);
        lbl.set_valign(gtk::Align::Center);
        container.append(&lbl);
    }
}

// ---------------------------------------------------------------------------
// Modpack Card Factory Component (for feeds and search/filter grids)
// ---------------------------------------------------------------------------
pub struct ModpackCard {
    pub info: ModpackInfo,
    pub icon: Option<gdk::Texture>,
    pub is_installed: bool,
}

#[derive(Debug)]
pub enum ModpackCardOutput {
    Clicked(String),
}

#[relm4::factory(pub)]
impl FactoryComponent for ModpackCard {
    type Init = (ModpackInfo, Option<gdk::Texture>, bool);
    type Input = ();
    type Output = ModpackCardOutput;
    type CommandOutput = ();
    type ParentWidget = gtk::FlowBox;

    view! {
        #[root]
        gtk::Button {
            set_has_frame: false,
            set_css_classes: &["overview-card"],
            set_width_request: 220,
            set_height_request: 100,
            set_hexpand: false,
            set_vexpand: false,
            set_valign: gtk::Align::Start,
            #[watch]
            set_tooltip_text: Some(&build_card_tooltip(&self.info, self.is_installed)),
            connect_clicked[sender, slug = self.info.slug.clone()] => move |_| {
                sender.output(ModpackCardOutput::Clicked(slug.clone())).ok();
            },

            gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 12,
                set_margin_all: 10,
                set_vexpand: false,

                gtk::Stack {
                    set_hhomogeneous: true,
                    set_vhomogeneous: true,
                    set_width_request: 56,
                    set_height_request: 56,
                    set_valign: gtk::Align::Center,
                    set_vexpand: false,
                    add_css_class: "overview-card-icon",

                    add_named[Some("icon")] = &gtk::Image {
                        #[watch]
                        set_paintable: self.icon.as_ref().map(|t| t as &gdk::Texture),
                        set_pixel_size: 56,
                        set_valign: gtk::Align::Center,
                    },
                    add_named[Some("fallback")] = &gtk::Image {
                        set_icon_name: Some("package-x-generic-symbolic"),
                        set_pixel_size: 40,
                        set_width_request: 56,
                        set_height_request: 56,
                        set_valign: gtk::Align::Center,
                        add_css_class: "dim-label",
                    },

                    #[watch]
                    set_visible_child_name: if self.icon.is_some() { "icon" } else { "fallback" },
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 4,
                    set_valign: gtk::Align::Center,
                    set_vexpand: false,
                    set_hexpand: true,

                    // Title + subtle installed checkmark
                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 4,

                        gtk::Label {
                            set_label: &self.info.title,
                            set_css_classes: &["overview-card-title"],
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            set_halign: gtk::Align::Start,
                            set_hexpand: true,
                            set_xalign: 0.0,
                            set_width_chars: 12,
                            set_max_width_chars: 20,
                            set_lines: 1,
                        },

                        gtk::Image {
                            set_icon_name: Some("object-select-symbolic"),
                            set_pixel_size: 13,
                            set_tooltip_text: Some("Installed in Library"),
                            add_css_class: "accent",
                            #[watch]
                            set_visible: self.is_installed,
                        },
                    },

                    // 2-line description (min 12 chars avoids tall height-for-width inflation;
                    // max 24 chars keeps FlowBox flowing cleanly 1/2/3 columns)
                    gtk::Label {
                        set_label: &clean_card_description(&self.info.description),
                        set_css_classes: &["overview-card-subtitle"],
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_halign: gtk::Align::Start,
                        set_valign: gtk::Align::Start,
                        set_vexpand: false,
                        set_xalign: 0.0,
                        set_yalign: 0.0,
                        set_wrap: true,
                        set_wrap_mode: gtk::pango::WrapMode::WordChar,
                        set_lines: 2,
                        set_width_chars: 12,
                        set_max_width_chars: 24,
                    },

                    // Compact bottom metadata row: version + loader pills, downloads/age
                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 4,
                        set_vexpand: false,
                        set_margin_top: 2,

                        #[name = "badges_box"]
                        gtk::Box {
                            set_orientation: gtk::Orientation::Horizontal,
                            set_spacing: 4,
                            set_valign: gtk::Align::Center,
                        },

                        gtk::Label {
                            set_label: &format_card_compact_stat(&self.info),
                            set_css_classes: &["caption", "dim-label"],
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            set_halign: gtk::Align::End,
                            set_hexpand: true,
                            set_xalign: 1.0,
                            set_width_chars: 1,
                            set_max_width_chars: 14,
                            set_lines: 1,
                        },
                    },
                },
            }
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            info: init.0,
            icon: init.1,
            is_installed: init.2,
        }
    }

    fn init_widgets(
        &mut self,
        _index: &DynamicIndex,
        root: Self::Root,
        _returned_widget: &gtk::FlowBoxChild,
        sender: FactorySender<Self>,
    ) -> Self::Widgets {
        let widgets = view_output!();
        populate_badges_box(&widgets.badges_box, &self.info, 0);
        widgets
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// Carousel Card Factory Component (for featured carousel)
// ---------------------------------------------------------------------------
pub struct CarouselCard {
    pub info: ModpackInfo,
    pub icon: Option<gdk::Texture>,
    pub is_installed: bool,
}

#[derive(Debug)]
pub enum CarouselCardOutput {
    Clicked(String),
}

#[relm4::factory(pub)]
impl FactoryComponent for CarouselCard {
    type Init = (ModpackInfo, Option<gdk::Texture>, bool);
    type Input = ();
    type Output = CarouselCardOutput;
    type CommandOutput = ();
    type ParentWidget = adw::Carousel;

    view! {
        #[root]
        gtk::Button {
            set_has_frame: false,
            set_css_classes: &["featured-carousel-item"],
            set_height_request: 156,
            set_hexpand: true,
            connect_clicked[sender, slug = self.info.slug.clone()] => move |_| {
                sender.output(CarouselCardOutput::Clicked(slug.clone())).ok();
            },

            gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 16,
                set_margin_start: 60,
                set_margin_end: 60,
                set_margin_top: 16,
                set_margin_bottom: 16,

                gtk::Stack {
                    set_hhomogeneous: true,
                    set_vhomogeneous: true,
                    set_width_request: 64,
                    set_height_request: 64,
                    set_valign: gtk::Align::Center,
                    add_css_class: "overview-card-icon",

                    add_named[Some("icon")] = &gtk::Image {
                        #[watch]
                        set_paintable: self.icon.as_ref().map(|t| t as &gdk::Texture),
                        set_pixel_size: 64,
                    },
                    add_named[Some("fallback")] = &gtk::Image {
                        set_icon_name: Some("package-x-generic-symbolic"),
                        set_pixel_size: 44,
                        set_width_request: 64,
                        set_height_request: 64,
                        add_css_class: "dim-label",
                    },
                    #[watch]
                    set_visible_child_name: if self.icon.is_some() { "icon" } else { "fallback" },
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 4,
                    set_valign: gtk::Align::Center,
                    set_hexpand: true,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 6,

                        gtk::Label {
                            set_label: &self.info.title,
                            set_css_classes: &["title-3"],
                            set_halign: gtk::Align::Start,
                            set_hexpand: true,
                            set_xalign: 0.0,
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            set_width_chars: 1,
                            set_max_width_chars: 22,
                            set_lines: 1,
                        },

                        gtk::Image {
                            set_icon_name: Some("object-select-symbolic"),
                            set_pixel_size: 14,
                            set_tooltip_text: Some("Installed in Library"),
                            add_css_class: "accent",
                            #[watch]
                            set_visible: self.is_installed,
                        },
                    },

                    gtk::Label {
                        set_label: &format!(
                            "by {}",
                            escape(self.info.author.as_deref().unwrap_or("Unknown author"))
                        ),
                        set_use_markup: true,
                        set_visible: self.info.author.is_some(),
                        set_css_classes: &["caption", "dim-label"],
                        set_halign: gtk::Align::Start,
                        set_xalign: 0.0,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_width_chars: 1,
                        set_max_width_chars: 20,
                        set_lines: 1,
                    },

                    gtk::Label {
                        set_label: &clean_card_description(&self.info.description),
                        set_css_classes: &["body"],
                        set_halign: gtk::Align::Start,
                        set_xalign: 0.0,
                        set_wrap: true,
                        set_wrap_mode: gtk::pango::WrapMode::WordChar,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_width_chars: 1,
                        set_max_width_chars: 28,
                        set_lines: 2,
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 4,
                        set_margin_top: 2,

                        #[name = "carousel_badges_box"]
                        gtk::Box {
                            set_orientation: gtk::Orientation::Horizontal,
                            set_spacing: 4,
                            set_halign: gtk::Align::Start,
                        },

                        gtk::Label {
                            set_label: &format_carousel_stats(&self.info),
                            set_css_classes: &["dim-label", "caption"],
                            set_halign: gtk::Align::Start,
                            set_xalign: 0.0,
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            set_width_chars: 1,
                            set_max_width_chars: 24,
                            set_lines: 1,
                        },
                    },
                }
            }
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            info: init.0,
            icon: init.1,
            is_installed: init.2,
        }
    }

    fn init_widgets(
        &mut self,
        _index: &DynamicIndex,
        root: Self::Root,
        _returned_widget: &gtk::Widget,
        sender: FactorySender<Self>,
    ) -> Self::Widgets {
        let widgets = view_output!();
        populate_badges_box(&widgets.carousel_badges_box, &self.info, 0);
        widgets
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// Screenshot Card Factory Component (for details screenshot gallery)
// ---------------------------------------------------------------------------
pub struct ScreenshotCard {
    pub texture: gdk::Texture,
}

#[relm4::factory(pub)]
impl FactoryComponent for ScreenshotCard {
    type Init = gdk::Texture;
    type Input = ();
    type Output = ();
    type CommandOutput = ();
    type ParentWidget = adw::Carousel;

    view! {
        #[root]
        gtk::Picture {
            set_paintable: Some(&self.texture),
            set_can_shrink: true,
            set_valign: gtk::Align::Center,
            set_halign: gtk::Align::Center,
            set_hexpand: true,
            set_vexpand: true,
            add_css_class: "screenshot-img",
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self { texture: init }
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// Shared factory helpers
// ---------------------------------------------------------------------------
pub fn update_grid_icons(
    grid: &mut FactoryVecDeque<ModpackCard>,
    url: &str,
    texture: &gdk::Texture,
) {
    let mut guard = grid.guard();
    for i in 0..guard.len() {
        if let Some(card) = guard.get_mut(i) {
            if card.info.icon_url.as_deref() == Some(url) {
                card.icon = Some(texture.clone());
                guard.send(i, ());
            }
        }
    }
}

pub fn update_grid_installed(
    grid: &mut FactoryVecDeque<ModpackCard>,
    installed_keys: &HashSet<String>,
) {
    let mut guard = grid.guard();
    for i in 0..guard.len() {
        if let Some(card) = guard.get_mut(i) {
            let installed = is_pack_installed(&card.info, installed_keys);
            if card.is_installed != installed {
                card.is_installed = installed;
                guard.send(i, ());
            }
        }
    }
}
