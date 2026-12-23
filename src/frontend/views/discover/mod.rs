mod cards;
mod dialogs;

use cards::{
    is_pack_installed, normalize_pack_key, update_grid_icons, update_grid_installed, CarouselCard,
    CarouselCardOutput, ModpackCard, ModpackCardOutput, ScreenshotCard,
};
use dialogs::{
    ModpackInstallDialog, ModpackInstallDialogInput, ModpackInstallDialogOutput,
    ModpackVersionDialog, VersionDialogInput, VersionDialogOutput,
};

use crate::backend::instance::manager::ModLoader;
use crate::backend::instance::modpack::{
    clear_caches, ModpackDetails, ModpackInfo, ModpackQuery, ModpackSearchPage, ModpackSort,
    ModpackSource, ModpackVersionInfo, ModrinthSource, MODPACK_CATEGORIES,
};
use crate::frontend::dialogs::description::{DescriptionDialog, DescriptionDialogInput};
use crate::frontend::utils::format::{escape_pango as escape, format_downloads};
use adw::prelude::*;
use gtk::gdk;
use gtk::glib;
use relm4::factory::FactoryVecDeque;
use relm4::prelude::*;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const HOME_CAROUSEL_LIMIT: u32 = 5;
const HOME_SECTION_LIMIT: u32 = 6;
const POPULAR_PAGE_SIZE: u32 = 12;
const RESULTS_PAGE_SIZE: u32 = 24;
const SEARCH_DEBOUNCE_MS: u64 = 250;

const FALLBACK_GAME_VERSIONS: &[&str] = &[
    "26.4.1",
    "26.4",
    "26.3",
    "1.21.11",
    "1.21.8",
    "1.21.5",
    "1.21.4",
    "1.21.1",
    "1.20.4",
    "1.20.1",
    "1.19.2",
    "1.18.2",
    "1.16.5",
    "1.12.2",
];

const LOADER_OPTIONS: &[(&str, Option<ModLoader>)] = &[
    ("Any Loader", None),
    ("Fabric", Some(ModLoader::Fabric)),
    ("NeoForge", Some(ModLoader::NeoForge)),
    ("Forge", Some(ModLoader::Forge)),
    ("Quilt", Some(ModLoader::Quilt)),
];

const SEARCH_SORT_OPTIONS: &[ModpackSort] = &[
    ModpackSort::Downloads,
    ModpackSort::Follows,
    ModpackSort::Updated,
    ModpackSort::Newest,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverPage {
    Browse,
    Section,
    Search,
    Details,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeFeedKind {
    Featured,
    Updated,
    Newest,
    Popular,
}

#[derive(Debug)]
pub enum DiscoverInput {
    LoadHome,
    HomeFeedReady(u64, HomeFeedKind, Result<ModpackSearchPage, String>),
    GameVersionsReady(Result<Vec<String>, String>),
    LoadMorePopular,
    MorePopularReady(u64, Result<ModpackSearchPage, String>),

    Search(String),
    SearchDraftChanged(String),
    ApplyDebouncedSearch,
    SetSort(u32),
    SetGameVersion(u32),
    SetLoader(u32),
    ToggleCategory(String, bool),
    SeeAll(ModpackSort),
    LoadMoreSection,
    SectionReady {
        gen: u64,
        append: bool,
        result: Result<ModpackSearchPage, String>,
    },
    ClearFilters,
    CloseSubpage,
    ResetToHome,
    PoppedSection,
    PoppedDetails,

    LoadMoreResults,
    ResultsReady {
        gen: u64,
        append: bool,
        result: Result<ModpackSearchPage, String>,
    },

    LoadDetails(String),
    DetailsReady(Box<Result<ModpackDetails, String>>),
    VersionsReady(Result<Vec<ModpackVersionInfo>, String>),
    IconLoaded {
        url: String,
        width: i32,
        height: i32,
        rgba: Vec<u8>,
        average_color: Option<(u8, u8, u8)>,
    },
    ScreenshotLoaded {
        url: String,
        width: i32,
        height: i32,
        rgba: Vec<u8>,
    },
    SelectVersion(u32),
    CloseDetails,
    InstallClicked,
    PerformInstallWithNameGroup(String, Box<ModpackVersionInfo>, Option<String>),
    UpdateGroups {
        current_folder: Option<String>,
        available_groups: Vec<String>,
    },
    UpdateInstalledInstances(Vec<String>),
    CarouselScroll(f64),
    ScreenshotScroll(f64),
    Refresh,
    OpenVersionDialog,
    OpenUrl(String),
    ShowFullDescription,
}

#[derive(Debug)]
pub enum DiscoverOutput {
    InstallModpack(String, Box<ModpackVersionInfo>, Option<String>, String),
    SubpageChanged(Option<String>),
    DetailsOpened,
    DetailsClosed,
}

pub struct DiscoverView {
    // Query & filter state
    search_query: String,
    search_draft: String,
    debounce_source: Option<glib::SourceId>,
    sort: ModpackSort,
    game_version: Option<String>,
    loader: Option<ModLoader>,
    selected_categories: HashSet<String>,
    syncing_controls: bool,
    active_page: DiscoverPage,
    page_before_details: DiscoverPage,
    last_emitted_subpage: Option<String>,
    available_game_versions: Vec<String>,

    // Pagination & loading state
    home_generation: u64,
    section_generation: u64,
    results_generation: u64,
    home_loading_count: usize,
    loading_section: bool,
    loading_more_section: bool,
    loading_results: bool,
    loading_more_popular: bool,
    loading_more_results: bool,
    error: Option<String>,
    section_error: Option<String>,

    section_sort: ModpackSort,
    popular_offset: u32,
    popular_total_hits: u32,
    section_offset: u32,
    section_total_hits: u32,
    results_offset: u32,
    results_total_hits: u32,

    // Feed factories
    carousel_packs: FactoryVecDeque<CarouselCard>,
    updated_packs: FactoryVecDeque<ModpackCard>,
    newest_packs: FactoryVecDeque<ModpackCard>,
    popular_packs: FactoryVecDeque<ModpackCard>,
    section_packs: FactoryVecDeque<ModpackCard>,
    results_packs: FactoryVecDeque<ModpackCard>,
    screenshot_cards: FactoryVecDeque<ScreenshotCard>,

    // Installed matching cache
    installed_keys: HashSet<String>,

    // Control widget handles
    nav_view: adw::NavigationView,
    sidebar_toggle: gtk::ToggleButton,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    search_btn: gtk::ToggleButton,
    filter_btn: gtk::MenuButton,
    filter_popover: gtk::Popover,
    clear_filters_btn: gtk::Button,
    sort_dropdown: gtk::DropDown,
    section_sort_dropdown: gtk::DropDown,
    version_dropdown: gtk::DropDown,
    version_model: gtk::StringList,
    loader_dropdown: gtk::DropDown,
    category_checks: HashMap<String, gtk::CheckButton>,

    // Details page state
    show_details: bool,
    pub(crate) selected_details: Option<ModpackDetails>,
    pending_author: Option<String>,
    loading_details: bool,
    available_versions: Vec<ModpackVersionInfo>,
    selected_version_idx: usize,
    current_folder: Option<String>,
    available_groups: Vec<String>,

    // Caches
    icon_cache: HashMap<String, gdk::Texture>,
    requested_icons: HashSet<String>,
    screenshot_cache: HashMap<String, gdk::Texture>,
    color_cache: HashMap<String, (u8, u8, u8)>,
    carousel_css_provider: gtk::CssProvider,

    version_dialog: Controller<ModpackVersionDialog>,
    description_dialog: Controller<DescriptionDialog>,
    install_dialog: Controller<ModpackInstallDialog>,
}

impl DiscoverView {
    /// Returns the sidebar toggle button in the top-level Discover header bar.
    pub fn sidebar_toggle(&self) -> &gtk::ToggleButton {
        &self.sidebar_toggle
    }

    /// Connects the window as the key-capture widget for the Discover search bar.
    pub fn set_search_key_capture_widget(&self, widget: &impl IsA<gtk::Widget>) {
        self.search_bar.set_key_capture_widget(Some(widget));
    }

    /// Closes the Discover search bar when navigating away from Discover.
    pub fn close_search_bar(&self) {
        self.search_bar.set_search_mode(false);
    }

    /// Returns the native Libadwaita filter popover to attach to the header bar MenuButton.
    #[allow(dead_code)]
    pub fn filter_popover(&self) -> &gtk::Popover {
        &self.filter_popover
    }

    /// Returns true when viewing a "See All" section slide-in page.
    #[allow(dead_code)]
    pub fn is_in_section(&self) -> bool {
        self.active_page == DiscoverPage::Section
    }

    fn home_is_search(&self) -> bool {
        self.active_page == DiscoverPage::Search
            || (self.active_page == DiscoverPage::Details
                && self.page_before_details == DiscoverPage::Search)
    }

    fn details_title(&self) -> &str {
        self.selected_details
            .as_ref()
            .map(|d| d.info.title.as_str())
            .unwrap_or("Modpack Details")
    }

    fn has_active_filters(&self) -> bool {
        self.game_version.is_some()
            || self.loader.is_some()
            || !self.selected_categories.is_empty()
    }

    fn section_title(sort: ModpackSort) -> &'static str {
        match sort {
            ModpackSort::Updated => "Recently Updated",
            ModpackSort::Newest => "New Releases",
            ModpackSort::Follows => "Most Followed",
            ModpackSort::Downloads | ModpackSort::Relevance => "Popular Modpacks",
        }
    }

    fn section_count_label(&self) -> String {
        if self.loading_section && self.section_total_hits == 0 {
            "Updating…".to_string()
        } else {
            format!("{} found", format_downloads(self.section_total_hits as u64))
        }
    }

    fn section_has_more(&self) -> bool {
        self.section_offset < self.section_total_hits
    }

    fn search_heading(&self) -> &'static str {
        if !self.search_query.is_empty() {
            "Search Results"
        } else {
            "Filtered Modpacks"
        }
    }

    fn subpage_title_for_page(&self, page: DiscoverPage) -> Option<String> {
        match page {
            DiscoverPage::Browse => None,
            DiscoverPage::Section => Some(Self::section_title(self.section_sort).to_string()),
            DiscoverPage::Search => Some(self.search_heading().to_string()),
            DiscoverPage::Details => self.last_emitted_subpage.clone(),
        }
    }

    fn notify_subpage_for_current(&mut self, sender: &ComponentSender<Self>) {
        let subpage = self.subpage_title_for_page(self.active_page);
        if subpage != self.last_emitted_subpage {
            self.last_emitted_subpage = subpage.clone();
            sender.output(DiscoverOutput::SubpageChanged(subpage)).ok();
        }
    }

    fn is_home_loading(&self) -> bool {
        self.home_loading_count > 0
            && self.carousel_packs.is_empty()
            && self.popular_packs.is_empty()
            && self.updated_packs.is_empty()
            && self.newest_packs.is_empty()
    }

    fn active_filter_summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ref v) = self.game_version {
            parts.push(v.clone());
        }
        if let Some(ref l) = self.loader {
            parts.push(l.as_str().to_string());
        }
        let mut cats: Vec<&str> = MODPACK_CATEGORIES
            .iter()
            .filter(|(slug, _)| self.selected_categories.contains(*slug))
            .map(|(_, label)| *label)
            .collect();
        cats.sort();
        for c in cats {
            parts.push(c.to_string());
        }
        format!("Filtered: {}", parts.join(" · "))
    }

    fn results_count_label(&self) -> String {
        if self.loading_results && self.results_total_hits == 0 {
            "Updating…".to_string()
        } else {
            format!("{} found", format_downloads(self.results_total_hits as u64))
        }
    }

    fn seed_section_from_home(&mut self, sort: ModpackSort) {
        let seeded: Vec<ModpackInfo> = match sort {
            ModpackSort::Follows => self.carousel_packs.iter().map(|c| c.info.clone()).collect(),
            ModpackSort::Updated => self.updated_packs.iter().map(|c| c.info.clone()).collect(),
            ModpackSort::Newest => self.newest_packs.iter().map(|c| c.info.clone()).collect(),
            ModpackSort::Downloads | ModpackSort::Relevance => {
                self.popular_packs.iter().map(|c| c.info.clone()).collect()
            }
        };
        if !seeded.is_empty() {
            self.section_offset = 0;
            self.section_total_hits = 0;
            populate_grid(
                &mut self.section_packs,
                &self.icon_cache,
                &self.installed_keys,
                seeded,
                true,
            );
        }
    }

    fn fetch_section(&mut self, sender: &ComponentSender<Self>, append: bool) {
        self.section_generation = self.section_generation.wrapping_add(1);
        let gen = self.section_generation;
        let offset = if append { self.section_offset } else { 0 };
        if append {
            self.loading_more_section = true;
        } else {
            self.loading_section = true;
            self.section_error = None;
        }

        let mut query = ModpackQuery::new(self.section_sort, RESULTS_PAGE_SIZE);
        query.offset = offset;
        let sender_clone = sender.input_sender().clone();
        crate::backend::core::tasks::spawn_io(move || {
            let source = ModrinthSource;
            let result = source.search_page(&query);
            sender_clone
                .send(DiscoverInput::SectionReady {
                    gen,
                    append,
                    result,
                })
                .ok();
        });
    }

    fn popular_has_more(&self) -> bool {
        self.popular_offset < self.popular_total_hits
    }

    fn results_has_more(&self) -> bool {
        self.results_offset < self.results_total_hits
    }

    fn build_results_query(&self, offset: u32) -> ModpackQuery {
        let mut categories: Vec<String> = self.selected_categories.iter().cloned().collect();
        categories.sort();
        ModpackQuery {
            text: self.search_query.clone(),
            sort: self.sort,
            game_version: self.game_version.clone(),
            loader: self.loader.clone(),
            categories,
            limit: RESULTS_PAGE_SIZE,
            offset,
        }
    }

    fn fetch_home_feeds(&mut self, sender: &ComponentSender<Self>) {
        self.home_generation = self.home_generation.wrapping_add(1);
        let gen = self.home_generation;
        self.home_loading_count = 4;
        self.error = None;
        self.popular_offset = 0;
        self.popular_total_hits = 0;

        let feeds = [
            (
                HomeFeedKind::Featured,
                ModpackQuery::new(ModpackSort::Follows, HOME_CAROUSEL_LIMIT),
            ),
            (
                HomeFeedKind::Updated,
                ModpackQuery::new(ModpackSort::Updated, HOME_SECTION_LIMIT),
            ),
            (
                HomeFeedKind::Newest,
                ModpackQuery::new(ModpackSort::Newest, HOME_SECTION_LIMIT),
            ),
            (
                HomeFeedKind::Popular,
                ModpackQuery::new(ModpackSort::Downloads, POPULAR_PAGE_SIZE),
            ),
        ];

        for (kind, query) in feeds {
            let sender_clone = sender.input_sender().clone();
            crate::backend::core::tasks::spawn_io(move || {
                let source = ModrinthSource;
                let result = source.search_page(&query);
                sender_clone
                    .send(DiscoverInput::HomeFeedReady(gen, kind, result))
                    .ok();
            });
        }
    }

    fn fetch_results(&mut self, sender: &ComponentSender<Self>, append: bool) {
        self.results_generation = self.results_generation.wrapping_add(1);
        let gen = self.results_generation;
        let offset = if append { self.results_offset } else { 0 };
        if append {
            self.loading_more_results = true;
        } else {
            self.loading_results = true;
            self.error = None;
        }

        let query = self.build_results_query(offset);
        let sender_clone = sender.input_sender().clone();
        crate::backend::core::tasks::spawn_io(move || {
            let source = ModrinthSource;
            let result = source.search_page(&query);
            sender_clone
                .send(DiscoverInput::ResultsReady {
                    gen,
                    append,
                    result,
                })
                .ok();
        });
    }

    fn trigger_query_refresh(&mut self, sender: &ComponentSender<Self>) {
        self.clear_filters_btn.set_visible(self.has_active_filters());
        if !self.search_query.is_empty() || self.has_active_filters() {
            self.active_page = DiscoverPage::Search;
            self.notify_subpage_for_current(sender);
            self.fetch_results(sender, false);
        } else if self.active_page == DiscoverPage::Search {
            self.active_page = DiscoverPage::Browse;
            self.notify_subpage_for_current(sender);
            if self.carousel_packs.is_empty() && self.popular_packs.is_empty() {
                self.fetch_home_feeds(sender);
            }
        } else {
            self.notify_subpage_for_current(sender);
            if self.carousel_packs.is_empty() && self.popular_packs.is_empty() {
                self.fetch_home_feeds(sender);
            }
        }
    }

    fn request_icon_if_missing(&mut self, url: &str, sender: &ComponentSender<Self>) {
        if !self.icon_cache.contains_key(url) && self.requested_icons.insert(url.to_string()) {
            fetch_icon(url.to_string(), sender.input_sender().clone());
        }
    }

    fn sync_controls_from_state(&mut self) {
        self.syncing_controls = true;

        let sort_idx = SEARCH_SORT_OPTIONS
            .iter()
            .position(|s| *s == self.sort)
            .unwrap_or(0) as u32;
        if self.sort_dropdown.selected() != sort_idx {
            self.sort_dropdown.set_selected(sort_idx);
        }

        let section_sort_idx = SEARCH_SORT_OPTIONS
            .iter()
            .position(|s| *s == self.section_sort)
            .unwrap_or(0) as u32;
        if self.section_sort_dropdown.selected() != section_sort_idx {
            self.section_sort_dropdown.set_selected(section_sort_idx);
        }

        let version_idx = self
            .game_version
            .as_deref()
            .and_then(|v| self.available_game_versions.iter().position(|entry| entry == v))
            .map(|i| (i + 1) as u32)
            .unwrap_or(0);
        if self.version_dropdown.selected() != version_idx {
            self.version_dropdown.set_selected(version_idx);
        }

        let loader_idx = LOADER_OPTIONS
            .iter()
            .position(|(_, opt)| opt.as_ref() == self.loader.as_ref())
            .unwrap_or(0) as u32;
        if self.loader_dropdown.selected() != loader_idx {
            self.loader_dropdown.set_selected(loader_idx);
        }

        for (slug, check) in &self.category_checks {
            let active = self.selected_categories.contains(slug);
            if check.is_active() != active {
                check.set_active(active);
            }
        }

        self.clear_filters_btn.set_visible(self.has_active_filters());
        self.syncing_controls = false;
    }

    fn find_known_author(&self, slug: &str) -> Option<String> {
        if let Some(ref details) = self.selected_details {
            if details.info.slug == slug {
                if let Some(ref author) = details.info.author {
                    return Some(author.clone());
                }
            }
        }
        self.carousel_packs
            .iter()
            .map(|card| &card.info)
            .chain(self.updated_packs.iter().map(|card| &card.info))
            .chain(self.newest_packs.iter().map(|card| &card.info))
            .chain(self.popular_packs.iter().map(|card| &card.info))
            .chain(self.section_packs.iter().map(|card| &card.info))
            .chain(self.results_packs.iter().map(|card| &card.info))
            .find(|info| info.slug == slug)
            .and_then(|info| info.author.clone())
    }

    fn update_active_carousel_color(&self) {
        let mut color: Option<(u8, u8, u8)> = None;

        let carousel = self.carousel_packs.widget();
        let page = carousel.position().round() as usize;
        if let Some(card) = self.carousel_packs.get(page) {
            if let Some(ref icon_url) = card.info.icon_url {
                color = self.color_cache.get(icon_url).copied();
            }
            if color.is_none() {
                if let Some(hex) = card.info.color {
                    let r = ((hex >> 16) & 0xFF) as u8;
                    let g = ((hex >> 8) & 0xFF) as u8;
                    let b = (hex & 0xFF) as u8;
                    color = Some((r, g, b));
                }
            }
        }

        let css = if let Some((r, g, b)) = color {
            format!(
                ".featured-carousel-container {{ background-color: rgba({}, {}, {}, 0.14); border: none; }}",
                r, g, b
            )
        } else {
            ".featured-carousel-container { background-color: var(--card-bg-color); border: none; }"
                .to_string()
        };
        self.carousel_css_provider.load_from_string(&css);
    }

    fn selected_details_installed(&self) -> bool {
        self.selected_details
            .as_ref()
            .map(|d| is_pack_installed(&d.info, &self.installed_keys))
            .unwrap_or(false)
    }

    fn update_all_installed_states(&mut self) {
        {
            let mut carousel_guard = self.carousel_packs.guard();
            for i in 0..carousel_guard.len() {
                if let Some(card) = carousel_guard.get_mut(i) {
                    let installed = is_pack_installed(&card.info, &self.installed_keys);
                    if card.is_installed != installed {
                        card.is_installed = installed;
                        carousel_guard.send(i, ());
                    }
                }
            }
        }
        update_grid_installed(&mut self.updated_packs, &self.installed_keys);
        update_grid_installed(&mut self.newest_packs, &self.installed_keys);
        update_grid_installed(&mut self.popular_packs, &self.installed_keys);
        update_grid_installed(&mut self.section_packs, &self.installed_keys);
        update_grid_installed(&mut self.results_packs, &self.installed_keys);
    }
}

#[relm4::component(pub)]
impl SimpleComponent for DiscoverView {
    type Init = ();
    type Input = DiscoverInput;
    type Output = DiscoverOutput;

    view! {
        adw::Bin {
            #[local_ref]
            nav_view_ref -> adw::NavigationView {
            // ── Root Page: Home (Browse + sliding Search sharing this HeaderBar) ──
            add = &adw::NavigationPage {
                set_tag: Some("home"),
                set_title: "Discover Modpacks",

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    add_top_bar = &adw::HeaderBar {
                        #[local_ref]
                        pack_start = sidebar_toggle_ref -> gtk::ToggleButton {
                            set_icon_name: "sidebar-show-symbolic",
                            set_tooltip_text: Some("Toggle sidebar"),
                        },

                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            #[watch]
                            set_title: if model.home_is_search() {
                                model.search_heading()
                            } else {
                                "Discover Modpacks"
                            },
                        },

                        pack_end = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some("Refresh Discover modpacks"),
                            connect_clicked => DiscoverInput::Refresh,
                        },

                        #[local_ref]
                        pack_end = filter_btn_ref -> gtk::MenuButton {
                            set_icon_name: "funnel-outline-symbolic",
                            set_tooltip_text: Some("Filter modpacks"),
                        },

                        #[local_ref]
                        pack_end = search_btn_ref -> gtk::ToggleButton {
                            set_icon_name: "edit-find-symbolic",
                            set_tooltip_text: Some("Search modpacks"),
                        },
                    },

                    #[local_ref]
                    add_top_bar = search_bar_ref -> gtk::SearchBar {
                        #[wrap(Some)]
                        set_child = &adw::Clamp {
                            set_maximum_size: 560,
                            set_tightening_threshold: 400,

                            #[local_ref]
                            search_entry_ref -> gtk::SearchEntry {
                                set_placeholder_text: Some("Search Modrinth modpacks..."),
                                set_hexpand: true,
                                set_margin_start: 12,
                                set_margin_end: 12,
                                set_margin_top: 4,
                                set_margin_bottom: 4,
                            },
                        },
                    },

                    #[wrap(Some)]
                    set_content = &gtk::Stack {
                        set_vexpand: true,
                        set_hexpand: true,
                        set_hhomogeneous: false,
                        set_vhomogeneous: false,
                        set_transition_type: gtk::StackTransitionType::SlideLeftRight,
                        set_transition_duration: 250,

                        // ── Page 1: Browse View (pure content; search & filters live in HeaderBar) ──
                        add_named[Some("browse")] = &gtk::ScrolledWindow {
                set_vexpand: true,
                set_hexpand: true,
                set_hscrollbar_policy: gtk::PolicyType::Never,

                adw::Clamp {
                    set_maximum_size: 1024,
                    set_tightening_threshold: 800,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 20,
                        set_margin_all: 16,

                            // Loading spinner for Home
                            gtk::Spinner {
                                #[watch]
                                set_visible: model.is_home_loading(),
                                set_spinning: true,
                                set_halign: gtk::Align::Center,
                                set_valign: gtk::Align::Center,
                                set_width_request: 32,
                                set_height_request: 32,
                                set_margin_all: 32,
                            },

                            // Error page for Home
                            adw::StatusPage {
                                #[watch]
                                set_visible: model.error.is_some() && !model.is_home_loading(),
                                #[watch]
                                set_title: model.error.as_deref().unwrap_or("Error"),
                                set_description: Some("Could not fetch modpacks. Check your internet connection and try again."),
                                set_icon_name: Some("network-offline-symbolic"),

                                #[wrap(Some)]
                                set_child = &gtk::Button {
                                    set_label: "Try Again",
                                    set_halign: gtk::Align::Center,
                                    set_css_classes: &["pill", "suggested-action"],
                                    connect_clicked => DiscoverInput::Refresh,
                                },
                            },

                            // ── Home View (Multi-Section Discovery Feeds) ──
                            gtk::Box {
                                #[watch]
                                set_visible: !model.is_home_loading() && model.error.is_none(),
                                set_orientation: gtk::Orientation::Vertical,
                                set_spacing: 24,
                                set_hexpand: true,

                                // Section: Featured Carousel (Most Followed)
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 10,
                                    #[watch]
                                    set_visible: !model.carousel_packs.is_empty(),

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,

                                        gtk::Label {
                                            set_label: "Featured",
                                            set_css_classes: &["title-3"],
                                            set_halign: gtk::Align::Start,
                                            set_hexpand: true,
                                        },

                                        gtk::Button {
                                            set_label: "See All",
                                            set_css_classes: &["flat"],
                                            connect_clicked => DiscoverInput::SeeAll(ModpackSort::Follows),
                                        },
                                    },

                                    #[name = "carousel_container"]
                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Vertical,
                                        set_css_classes: &["featured-carousel-container"],

                                        gtk::Overlay {
                                            #[local_ref]
                                            featured_carousel -> adw::Carousel {
                                                set_hexpand: true,
                                                set_allow_scroll_wheel: false,
                                                connect_position_notify[sender] => move |carousel| {
                                                    sender.input(DiscoverInput::CarouselScroll(carousel.position()));
                                                }
                                            },

                                            add_overlay = &gtk::Button {
                                                set_css_classes: &["circular", "flat", "carousel-nav-btn"],
                                                set_halign: gtk::Align::Start,
                                                set_valign: gtk::Align::Center,
                                                set_tooltip_text: Some("Previous featured modpack"),

                                                gtk::Image {
                                                    set_icon_name: Some("go-previous-symbolic"),
                                                    set_pixel_size: 16,
                                                },
                                                connect_clicked[featured_carousel] => move |_| {
                                                    let page = featured_carousel.position().round() as u32;
                                                    if page > 0 {
                                                        let widget = featured_carousel.nth_page(page - 1);
                                                        featured_carousel.scroll_to(&widget, true);
                                                    }
                                                },
                                                #[watch]
                                                set_sensitive: {
                                                    let pos = featured_carousel.position();
                                                    let n = featured_carousel.n_pages();
                                                    n > 1 && pos.round() > 0.0
                                                },
                                            },

                                            add_overlay = &gtk::Button {
                                                set_css_classes: &["circular", "flat", "carousel-nav-btn"],
                                                set_halign: gtk::Align::End,
                                                set_valign: gtk::Align::Center,
                                                set_tooltip_text: Some("Next featured modpack"),

                                                gtk::Image {
                                                    set_icon_name: Some("go-next-symbolic"),
                                                    set_pixel_size: 16,
                                                },
                                                connect_clicked[featured_carousel] => move |_| {
                                                    let page = featured_carousel.position().round() as u32;
                                                    let n_pages = featured_carousel.n_pages();
                                                    if page + 1 < n_pages {
                                                        let widget = featured_carousel.nth_page(page + 1);
                                                        featured_carousel.scroll_to(&widget, true);
                                                    }
                                                },
                                                #[watch]
                                                set_sensitive: {
                                                    let pos = featured_carousel.position();
                                                    let n = featured_carousel.n_pages();
                                                    n > 1 && pos.round() < (n as f64 - 1.0)
                                                },
                                            },
                                        },
                                    },

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,
                                        set_halign: gtk::Align::Center,

                                        adw::CarouselIndicatorDots {
                                            set_carousel: Some(featured_carousel),
                                            #[watch]
                                            set_visible: featured_carousel.n_pages() > 1,
                                        },
                                    },
                                },

                                // Section: Recently Updated
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 10,
                                    #[watch]
                                    set_visible: !model.updated_packs.is_empty(),

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,

                                        gtk::Label {
                                            set_label: "Recently Updated",
                                            set_css_classes: &["title-3"],
                                            set_halign: gtk::Align::Start,
                                            set_hexpand: true,
                                        },

                                        gtk::Button {
                                            set_label: "See All",
                                            set_css_classes: &["flat"],
                                            connect_clicked => DiscoverInput::SeeAll(ModpackSort::Updated),
                                        },
                                    },

                                    #[local_ref]
                                    updated_grid -> gtk::FlowBox {
                                        set_valign: gtk::Align::Start,
                                        set_hexpand: true,
                                        set_homogeneous: true,
                                        set_max_children_per_line: 3,
                                        set_min_children_per_line: 1,
                                        set_selection_mode: gtk::SelectionMode::None,
                                        set_column_spacing: 12,
                                        set_row_spacing: 12,
                                        add_css_class: "overview-grid",
                                    },
                                },

                                // Section: New Releases
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 10,
                                    #[watch]
                                    set_visible: !model.newest_packs.is_empty(),

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,

                                        gtk::Label {
                                            set_label: "New Releases",
                                            set_css_classes: &["title-3"],
                                            set_halign: gtk::Align::Start,
                                            set_hexpand: true,
                                        },

                                        gtk::Button {
                                            set_label: "See All",
                                            set_css_classes: &["flat"],
                                            connect_clicked => DiscoverInput::SeeAll(ModpackSort::Newest),
                                        },
                                    },

                                    #[local_ref]
                                    newest_grid -> gtk::FlowBox {
                                        set_valign: gtk::Align::Start,
                                        set_hexpand: true,
                                        set_homogeneous: true,
                                        set_max_children_per_line: 3,
                                        set_min_children_per_line: 1,
                                        set_selection_mode: gtk::SelectionMode::None,
                                        set_column_spacing: 12,
                                        set_row_spacing: 12,
                                        add_css_class: "overview-grid",
                                    },
                                },

                                // Section: Popular All-Time (paginated in place)
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 10,
                                    #[watch]
                                    set_visible: !model.popular_packs.is_empty(),

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,

                                        gtk::Label {
                                            set_label: "Popular Modpacks",
                                            set_css_classes: &["title-3"],
                                            set_halign: gtk::Align::Start,
                                            set_hexpand: true,
                                        },

                                        gtk::Button {
                                            set_label: "See All",
                                            set_css_classes: &["flat"],
                                            connect_clicked => DiscoverInput::SeeAll(ModpackSort::Downloads),
                                        },
                                    },

                                    #[local_ref]
                                    popular_grid -> gtk::FlowBox {
                                        set_valign: gtk::Align::Start,
                                        set_hexpand: true,
                                        set_homogeneous: true,
                                        set_max_children_per_line: 3,
                                        set_min_children_per_line: 1,
                                        set_selection_mode: gtk::SelectionMode::None,
                                        set_column_spacing: 12,
                                        set_row_spacing: 12,
                                        add_css_class: "overview-grid",
                                    },

                                    gtk::Button {
                                        set_halign: gtk::Align::Center,
                                        set_css_classes: &["pill"],
                                        set_margin_top: 8,
                                        set_margin_bottom: 4,
                                        #[watch]
                                        set_visible: model.popular_has_more(),
                                        #[watch]
                                        set_sensitive: !model.loading_more_popular,
                                        connect_clicked => DiscoverInput::LoadMorePopular,

                                        gtk::Box {
                                            set_spacing: 8,
                                            gtk::Spinner {
                                                #[watch]
                                                set_visible: model.loading_more_popular,
                                                set_spinning: true,
                                            },
                                            gtk::Label {
                                                #[watch]
                                                set_label: if model.loading_more_popular {
                                                    "Loading…"
                                                } else {
                                                    "Load More"
                                                },
                                            },
                                        },
                                    },
                                },
                            },
                        }
                    }
                },

            // ── Search & Filter Page (slides in beneath the home HeaderBar) ──
            add_named[Some("search")] = &gtk::ScrolledWindow {
                set_vexpand: true,
                set_hexpand: true,
                set_hscrollbar_policy: gtk::PolicyType::Never,

                adw::Clamp {
                    set_maximum_size: 1024,
                    set_tightening_threshold: 800,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 12,
                        set_margin_all: 16,

                        gtk::Spinner {
                            #[watch]
                            set_visible: model.loading_results && model.results_packs.is_empty(),
                            set_spinning: true,
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_width_request: 32,
                            set_height_request: 32,
                            set_margin_all: 32,
                        },

                        adw::StatusPage {
                            #[watch]
                            set_visible: model.error.is_some()
                                && !(model.loading_results && model.results_packs.is_empty()),
                            #[watch]
                            set_title: model.error.as_deref().unwrap_or("Error"),
                            set_description: Some("Could not fetch modpacks. Check your internet connection and try again."),
                            set_icon_name: Some("network-offline-symbolic"),

                            #[wrap(Some)]
                            set_child = &gtk::Button {
                                set_label: "Try Again",
                                set_halign: gtk::Align::Center,
                                set_css_classes: &["pill", "suggested-action"],
                                connect_clicked => DiscoverInput::Refresh,
                            },
                        },

                        adw::StatusPage {
                            #[watch]
                            set_visible: !model.loading_results
                                && model.error.is_none()
                                && model.results_packs.is_empty(),
                            set_title: "No Modpacks Found",
                            set_description: Some("Try adjusting your search terms or clearing active filters."),
                            set_icon_name: Some("system-search-symbolic"),

                            #[wrap(Some)]
                            set_child = &gtk::Button {
                                set_label: "Reset Filters",
                                set_halign: gtk::Align::Center,
                                set_css_classes: &["pill"],
                                connect_clicked => DiscoverInput::ResetToHome,
                            },
                        },

                        gtk::Box {
                            #[watch]
                            set_visible: model.error.is_none() && !model.results_packs.is_empty(),
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            set_hexpand: true,

                            gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_spacing: 6,

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Horizontal,
                                    set_spacing: 8,

                                    gtk::Label {
                                        #[watch]
                                        set_label: model.search_heading(),
                                        set_css_classes: &["title-3"],
                                        set_valign: gtk::Align::Center,
                                        set_halign: gtk::Align::Start,
                                        set_width_chars: 1,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    },

                                    gtk::Label {
                                        #[watch]
                                        set_label: &model.results_count_label(),
                                        set_css_classes: &["caption", "dim-label"],
                                        set_valign: gtk::Align::Center,
                                        set_halign: gtk::Align::Start,
                                        set_width_chars: 1,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    },

                                    gtk::Spinner {
                                        #[watch]
                                        set_visible: model.loading_results,
                                        #[watch]
                                        set_spinning: model.loading_results,
                                        set_valign: gtk::Align::Center,
                                    },

                                    gtk::Box {
                                        set_hexpand: true,
                                    },

                                    #[local_ref]
                                    sort_dropdown -> gtk::DropDown {
                                        set_tooltip_text: Some("Sort search results"),
                                        set_valign: gtk::Align::Center,
                                        connect_selected_notify[sender] => move |dd| {
                                            sender.input(DiscoverInput::SetSort(dd.selected()));
                                        },
                                    },
                                },

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Horizontal,
                                    set_spacing: 6,
                                    #[watch]
                                    set_visible: model.has_active_filters(),

                                    gtk::Label {
                                        #[watch]
                                        set_label: &model.active_filter_summary(),
                                        set_css_classes: &["caption", "dim-label"],
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                        set_halign: gtk::Align::Start,
                                        set_hexpand: true,
                                        set_width_chars: 1,
                                    },

                                    gtk::Button {
                                        set_label: "Clear",
                                        set_css_classes: &["flat"],
                                        connect_clicked => DiscoverInput::ClearFilters,
                                    },
                                },
                            },

                            #[local_ref]
                            results_grid -> gtk::FlowBox {
                                set_valign: gtk::Align::Start,
                                set_hexpand: true,
                                set_homogeneous: true,
                                set_max_children_per_line: 3,
                                set_min_children_per_line: 1,
                                set_selection_mode: gtk::SelectionMode::None,
                                set_column_spacing: 12,
                                set_row_spacing: 12,
                                add_css_class: "overview-grid",
                            },

                            gtk::Button {
                                set_halign: gtk::Align::Center,
                                set_css_classes: &["pill"],
                                set_margin_top: 8,
                                set_margin_bottom: 4,
                                #[watch]
                                set_visible: model.results_has_more(),
                                #[watch]
                                set_sensitive: !model.loading_more_results && !model.loading_results,
                                connect_clicked => DiscoverInput::LoadMoreResults,

                                gtk::Box {
                                    set_spacing: 8,
                                    gtk::Spinner {
                                        #[watch]
                                        set_visible: model.loading_more_results,
                                        set_spinning: true,
                                    },
                                    gtk::Label {
                                        #[watch]
                                        set_label: if model.loading_more_results {
                                            "Loading…"
                                        } else {
                                            "Load More"
                                        },
                                    },
                                },
                            },
                        },
                    }
                }
            },

                        #[watch]
                        set_visible_child_name: if model.home_is_search() { "search" } else { "browse" },
                    },
                },
            },

            // ── Section Slide-Over Page ("See All" — own HeaderBar) ──
            add = &adw::NavigationPage {
                set_tag: Some("section"),
                #[watch]
                set_title: Self::section_title(model.section_sort),

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    add_top_bar = &adw::HeaderBar {
                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            #[watch]
                            set_title: Self::section_title(model.section_sort),
                        },
                        pack_end = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some("Refresh section"),
                            connect_clicked => DiscoverInput::Refresh,
                        },
                    },

                    #[wrap(Some)]
                    set_content = &gtk::ScrolledWindow {
                        set_vexpand: true,
                        set_hexpand: true,
                        set_hscrollbar_policy: gtk::PolicyType::Never,

                        adw::Clamp {
                            set_maximum_size: 1024,
                            set_tightening_threshold: 800,

                            gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_spacing: 12,
                                set_margin_all: 16,

                                gtk::Spinner {
                                    #[watch]
                                    set_visible: model.loading_section && model.section_packs.is_empty(),
                                    set_spinning: true,
                                    set_halign: gtk::Align::Center,
                                    set_valign: gtk::Align::Center,
                                    set_width_request: 32,
                                    set_height_request: 32,
                                    set_margin_all: 32,
                                },

                                adw::StatusPage {
                                    #[watch]
                                    set_visible: model.section_error.is_some()
                                        && !(model.loading_section && model.section_packs.is_empty()),
                                    #[watch]
                                    set_title: model.section_error.as_deref().unwrap_or("Error"),
                                    set_description: Some("Could not fetch modpacks. Check your internet connection and try again."),
                                    set_icon_name: Some("network-offline-symbolic"),

                                    #[wrap(Some)]
                                    set_child = &gtk::Button {
                                        set_label: "Try Again",
                                        set_halign: gtk::Align::Center,
                                        set_css_classes: &["pill", "suggested-action"],
                                        connect_clicked => DiscoverInput::Refresh,
                                    },
                                },

                                gtk::Box {
                                    #[watch]
                                    set_visible: model.section_error.is_none() && !model.section_packs.is_empty(),
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 12,
                                    set_hexpand: true,

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,
                                        set_spacing: 8,

                                        gtk::Label {
                                            #[watch]
                                            set_label: &model.section_count_label(),
                                            set_css_classes: &["caption", "dim-label"],
                                            set_valign: gtk::Align::Center,
                                            set_halign: gtk::Align::Start,
                                            set_width_chars: 1,
                                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                                        },

                                        gtk::Spinner {
                                            #[watch]
                                            set_visible: model.loading_section,
                                            #[watch]
                                            set_spinning: model.loading_section,
                                            set_valign: gtk::Align::Center,
                                        },

                                        gtk::Box {
                                            set_hexpand: true,
                                        },

                                        #[local_ref]
                                        section_sort_dropdown -> gtk::DropDown {
                                            set_sensitive: false,
                                            set_tooltip_text: Some("Locked to this section's sort order"),
                                            set_valign: gtk::Align::Center,
                                        },
                                    },

                                    #[local_ref]
                                    section_grid -> gtk::FlowBox {
                                        set_valign: gtk::Align::Start,
                                        set_hexpand: true,
                                        set_homogeneous: true,
                                        set_max_children_per_line: 3,
                                        set_min_children_per_line: 1,
                                        set_selection_mode: gtk::SelectionMode::None,
                                        set_column_spacing: 12,
                                        set_row_spacing: 12,
                                        add_css_class: "overview-grid",
                                    },

                                    gtk::Button {
                                        set_halign: gtk::Align::Center,
                                        set_css_classes: &["pill"],
                                        set_margin_top: 8,
                                        set_margin_bottom: 4,
                                        #[watch]
                                        set_visible: model.section_has_more(),
                                        #[watch]
                                        set_sensitive: !model.loading_more_section && !model.loading_section,
                                        connect_clicked => DiscoverInput::LoadMoreSection,

                                        gtk::Box {
                                            set_spacing: 8,
                                            gtk::Spinner {
                                                #[watch]
                                                set_visible: model.loading_more_section,
                                                set_spinning: true,
                                            },
                                            gtk::Label {
                                                #[watch]
                                                set_label: if model.loading_more_section {
                                                    "Loading…"
                                                } else {
                                                    "Load More"
                                                },
                                            },
                                        },
                                    },
                                },
                            }
                        }
                    },
                },
            },

            // ── Details Slide-Over Page (own HeaderBar) ──
            add = &adw::NavigationPage {
                set_tag: Some("details"),
                #[watch]
                set_title: model.details_title(),

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    add_top_bar = &adw::HeaderBar {
                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            #[watch]
                            set_title: model.details_title(),
                            set_subtitle: "Modrinth Modpack",
                        },
                    },

                    #[wrap(Some)]
                    set_content = &gtk::ScrolledWindow {
                set_vexpand: true,
                set_hexpand: true,
                set_hscrollbar_policy: gtk::PolicyType::Never,
                set_css_classes: &["background"],

                adw::Clamp {
                    set_maximum_size: 800,
                    set_tightening_threshold: 600,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 16,
                        set_margin_all: 20,

                        gtk::Spinner {
                            #[watch]
                            set_visible: model.loading_details,
                            set_spinning: true,
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_margin_all: 24,
                        },

                        gtk::Box {
                            #[watch]
                            set_visible: !model.loading_details && model.selected_details.is_some(),
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 16,

                            // Header
                            gtk::Box {
                                set_spacing: 20,

                                gtk::Stack {
                                    set_hhomogeneous: true,
                                    set_vhomogeneous: true,
                                    set_valign: gtk::Align::Center,

                                    add_named[Some("icon")] = &gtk::Image {
                                        #[watch]
                                        set_paintable: model.selected_details.as_ref()
                                            .and_then(|d| d.info.icon_url.as_ref())
                                            .and_then(|url| model.icon_cache.get(url))
                                            .map(|t| t as &gdk::Texture),
                                        set_pixel_size: 96,
                                        set_css_classes: &["icon-dropshadow"],
                                    },
                                    add_named[Some("fallback")] = &gtk::Image {
                                        set_icon_name: Some("package-x-generic-symbolic"),
                                        set_pixel_size: 96,
                                        set_css_classes: &["icon-dropshadow"],
                                    },
                                    #[watch]
                                    set_visible_child_name: if model.selected_details.as_ref()
                                        .and_then(|d| d.info.icon_url.as_ref())
                                        .and_then(|url| model.icon_cache.get(url))
                                        .is_some() { "icon" } else { "fallback" },
                                },

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_valign: gtk::Align::Center,
                                    set_spacing: 4,
                                    set_hexpand: true,

                                    gtk::Label {
                                        #[watch]
                                        set_label: &escape(model.selected_details.as_ref().map(|d| d.info.title.as_str()).unwrap_or("")),
                                        set_css_classes: &["title-1"],
                                        set_halign: gtk::Align::Start,
                                        set_use_markup: true,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    },

                                    gtk::Label {
                                        #[watch]
                                        set_label: &format!("by {}", escape(model.selected_details.as_ref().and_then(|d| d.info.author.as_deref()).unwrap_or("Unknown author"))),
                                        set_css_classes: &["dim-label"],
                                        set_halign: gtk::Align::Start,
                                        set_use_markup: true,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    },
                                },

                                gtk::Button {
                                    set_icon_name: "folder-download-symbolic",
                                    set_tooltip_text: Some("Install Modpack"),
                                    set_valign: gtk::Align::Center,
                                    set_css_classes: &["suggested-action", "pill"],
                                    connect_clicked => DiscoverInput::InstallClicked,
                                }
                            },

                            // Stats badges row
                            gtk::Box {
                                set_spacing: 8,
                                set_halign: gtk::Align::Start,

                                gtk::Label {
                                    #[watch]
                                    set_label: &format!("{} downloads", format_downloads(model.selected_details.as_ref().map(|d| d.info.downloads).unwrap_or(0))),
                                    set_css_classes: &["pill-badge"],
                                },
                                gtk::Label {
                                    #[watch]
                                    set_label: &format!("{} followers", format_downloads(model.selected_details.as_ref().map(|d| d.info.follows).unwrap_or(0))),
                                    set_css_classes: &["pill-badge"],
                                },
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Horizontal,
                                    set_spacing: 4,
                                    add_css_class: "overview-badge",
                                    add_css_class: "overview-version-badge",
                                    #[watch]
                                    set_visible: model.selected_details_installed(),

                                    gtk::Image {
                                        set_icon_name: Some("object-select-symbolic"),
                                        set_pixel_size: 12,
                                    },
                                    gtk::Label {
                                        set_label: "Installed in Library",
                                    },
                                },
                            },

                            // Screenshot Gallery Carousel
                            adw::Clamp {
                                set_maximum_size: 480,
                                set_tightening_threshold: 400,

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 6,
                                    #[watch]
                                    set_visible: !model.screenshot_cards.is_empty(),

                                    gtk::Overlay {
                                        #[local_ref]
                                        screenshot_carousel -> adw::Carousel {
                                            set_height_request: 240,
                                            set_hexpand: true,
                                            set_allow_scroll_wheel: false,
                                            connect_position_notify[sender] => move |carousel| {
                                                sender.input(DiscoverInput::ScreenshotScroll(carousel.position()));
                                            }
                                        },

                                        add_overlay = &gtk::Button {
                                            set_css_classes: &["circular", "flat", "carousel-nav-btn"],
                                            set_halign: gtk::Align::Start,
                                            set_valign: gtk::Align::Center,
                                            set_margin_start: 8,

                                            gtk::Image {
                                                set_icon_name: Some("go-previous-symbolic"),
                                                set_pixel_size: 16,
                                            },
                                            connect_clicked[screenshot_carousel] => move |_| {
                                                let page = screenshot_carousel.position().round() as u32;
                                                if page > 0 {
                                                    let widget = screenshot_carousel.nth_page(page - 1);
                                                    screenshot_carousel.scroll_to(&widget, true);
                                                }
                                            },
                                            #[watch]
                                            set_sensitive: {
                                                let pos = screenshot_carousel.position();
                                                let n = screenshot_carousel.n_pages();
                                                n > 1 && pos.round() > 0.0
                                            },
                                        },

                                        add_overlay = &gtk::Button {
                                            set_css_classes: &["circular", "flat", "carousel-nav-btn"],
                                            set_halign: gtk::Align::End,
                                            set_valign: gtk::Align::Center,
                                            set_margin_end: 8,

                                            gtk::Image {
                                                set_icon_name: Some("go-next-symbolic"),
                                                set_pixel_size: 16,
                                            },
                                            connect_clicked[screenshot_carousel] => move |_| {
                                                let page = screenshot_carousel.position().round() as u32;
                                                let n_pages = screenshot_carousel.n_pages();
                                                if page + 1 < n_pages {
                                                    let widget = screenshot_carousel.nth_page(page + 1);
                                                    screenshot_carousel.scroll_to(&widget, true);
                                                }
                                            },
                                            #[watch]
                                            set_sensitive: {
                                                let pos = screenshot_carousel.position();
                                                let n = screenshot_carousel.n_pages();
                                                n > 1 && pos.round() < (n as f64 - 1.0)
                                            },
                                        }
                                    },

                                    gtk::Box {
                                        set_orientation: gtk::Orientation::Horizontal,
                                        set_halign: gtk::Align::Center,
                                        set_margin_top: 6,
                                        set_margin_bottom: 6,

                                        adw::CarouselIndicatorDots {
                                            set_carousel: Some(screenshot_carousel),
                                            #[watch]
                                            set_visible: screenshot_carousel.n_pages() > 1,
                                        },

                                        gtk::Box {
                                            set_css_classes: &["single-carousel-dot"],
                                            #[watch]
                                            set_visible: screenshot_carousel.n_pages() == 1,
                                        }
                                    }
                                },
                            },

                            // Description Box
                            adw::PreferencesGroup {
                                set_title: "Description",

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 6,
                                    set_css_classes: &["card"],

                                    gtk::Label {
                                        #[watch]
                                        set_label: &escape(model.selected_details.as_ref().map(|d| d.info.description.as_str()).unwrap_or("")),
                                        set_wrap: true,
                                        set_halign: gtk::Align::Fill,
                                        set_xalign: 0.0,
                                        set_use_markup: true,
                                        set_margin_all: 12,
                                    },

                                    gtk::Button {
                                        set_label: "More Description...",
                                        set_halign: gtk::Align::Center,
                                        set_margin_bottom: 16,
                                        set_css_classes: &["circular", "button-more-description"],
                                        #[watch]
                                        set_visible: model.selected_details.as_ref().map(|d| d.body.is_some()).unwrap_or(false),
                                        connect_clicked => DiscoverInput::ShowFullDescription,
                                    }
                                }
                            },

                            // Information Group
                            adw::PreferencesGroup {
                                set_title: "Information",

                                adw::ActionRow {
                                    set_title: "Minecraft Versions",
                                    add_prefix = &gtk::Image { set_icon_name: Some("computer-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref()
                                        .map(|d| d.game_versions.join(", "))
                                        .unwrap_or_default(),
                                    set_subtitle_lines: 2,
                                },
                                adw::ActionRow {
                                    set_title: "Supported Loaders",
                                    add_prefix = &gtk::Image { set_icon_name: Some("system-run-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref()
                                        .map(|d| d.loaders.join(", "))
                                        .unwrap_or_default(),
                                    set_subtitle_lines: 1,
                                },
                                adw::ActionRow {
                                    set_title: "Categories",
                                    add_prefix = &gtk::Image { set_icon_name: Some("tag-outline-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref()
                                        .map(|d| d.info.categories.join(", "))
                                        .unwrap_or_default(),
                                    set_subtitle_lines: 2,
                                },
                            },

                            // Links section
                            adw::PreferencesGroup {
                                set_title: "Links",
                                #[watch]
                                set_visible: model.selected_details.is_some(),

                                adw::ActionRow {
                                    set_title: "Modrinth Page",
                                    add_prefix = &gtk::Image { set_icon_name: Some("web-browser-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref().map(|d| format!("https://modrinth.com/modpack/{}", d.info.id)).unwrap_or_default(),
                                    set_subtitle_lines: 1,
                                    set_activatable: true,
                                    connect_activated[sender] => move |row| {
                                        if let Some(subtitle) = row.subtitle() {
                                            let url = subtitle.to_string();
                                            if !url.is_empty() {
                                                sender.input(DiscoverInput::OpenUrl(url));
                                            }
                                        }
                                    }
                                },
                                adw::ActionRow {
                                    set_title: "Source Code",
                                    add_prefix = &gtk::Image { set_icon_name: Some("code-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_visible: model.selected_details.as_ref().and_then(|d| d.source_url.as_ref()).is_some(),
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref().and_then(|d| d.source_url.clone()).unwrap_or_default(),
                                    set_subtitle_lines: 1,
                                    set_activatable: true,
                                    connect_activated[sender] => move |row| {
                                        if let Some(subtitle) = row.subtitle() {
                                            let url = subtitle.to_string();
                                            if !url.is_empty() {
                                                sender.input(DiscoverInput::OpenUrl(url));
                                            }
                                        }
                                    }
                                },
                                adw::ActionRow {
                                    set_title: "Wiki / Docs",
                                    add_prefix = &gtk::Image { set_icon_name: Some("open-book-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_visible: model.selected_details.as_ref().and_then(|d| d.wiki_url.as_ref()).is_some(),
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref().and_then(|d| d.wiki_url.clone()).unwrap_or_default(),
                                    set_subtitle_lines: 1,
                                    set_activatable: true,
                                    connect_activated[sender] => move |row| {
                                        if let Some(subtitle) = row.subtitle() {
                                            let url = subtitle.to_string();
                                            if !url.is_empty() {
                                                sender.input(DiscoverInput::OpenUrl(url));
                                            }
                                        }
                                    }
                                },
                                adw::ActionRow {
                                    set_title: "Discord",
                                    add_prefix = &gtk::Image { set_icon_name: Some("chat-bubbles-text-symbolic"), set_pixel_size: 16 },
                                    #[watch]
                                    set_visible: model.selected_details.as_ref().and_then(|d| d.discord_url.as_ref()).is_some(),
                                    #[watch]
                                    set_subtitle: &model.selected_details.as_ref().and_then(|d| d.discord_url.clone()).unwrap_or_default(),
                                    set_subtitle_lines: 1,
                                    set_activatable: true,
                                    connect_activated[sender] => move |row| {
                                        if let Some(subtitle) = row.subtitle() {
                                            let url = subtitle.to_string();
                                            if !url.is_empty() {
                                                sender.input(DiscoverInput::OpenUrl(url));
                                            }
                                        }
                                    }
                                },
                            },

                            // License footer
                            gtk::Label {
                                #[watch]
                                set_label: &model.selected_details.as_ref()
                                    .and_then(|d| d.license_name.clone())
                                    .map(|l| format!("Licensed under {}", l))
                                    .unwrap_or_default(),
                                #[watch]
                                set_visible: model.selected_details.as_ref().and_then(|d| d.license_name.as_ref()).is_some(),
                                set_halign: gtk::Align::Center,
                                set_css_classes: &["dim-label", "caption"],
                                set_margin_top: 8,
                                set_margin_bottom: 16,
                            }
                        }
                    }
                }
                },
            },
            },
        }
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let carousel_packs = FactoryVecDeque::builder()
            .launch(adw::Carousel::new())
            .forward(sender.input_sender(), |output| match output {
                CarouselCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let updated_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let newest_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let popular_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let section_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let results_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let screenshot_cards = FactoryVecDeque::builder()
            .launch(adw::Carousel::new())
            .forward(sender.input_sender(), |_| DiscoverInput::CloseDetails);

        let version_dialog = ModpackVersionDialog::builder()
            .launch(())
            .forward(sender.input_sender(), |output| match output {
                VersionDialogOutput::Selected(idx) => DiscoverInput::SelectVersion(idx as u32),
            });

        let description_dialog = DescriptionDialog::builder()
            .launch(())
            .forward(sender.input_sender(), |_| unreachable!());

        let install_dialog = ModpackInstallDialog::builder()
            .launch(())
            .forward(sender.input_sender(), |output| match output {
                ModpackInstallDialogOutput::Install {
                    name,
                    version,
                    group,
                } => DiscoverInput::PerformInstallWithNameGroup(name, Box::new(version), group),
            });

        let sort_labels: Vec<&str> = SEARCH_SORT_OPTIONS.iter().map(|s| s.label()).collect();
        let sort_model = gtk::StringList::new(&sort_labels);
        let sort_dropdown = gtk::DropDown::new(Some(sort_model.clone()), gtk::Expression::NONE);
        let section_sort_dropdown = gtk::DropDown::new(Some(sort_model), gtk::Expression::NONE);
        section_sort_dropdown.set_sensitive(false);

        let available_game_versions: Vec<String> = FALLBACK_GAME_VERSIONS
            .iter()
            .map(|v| (*v).to_string())
            .collect();
        let mut initial_version_items = vec!["Any Version"];
        initial_version_items.extend(FALLBACK_GAME_VERSIONS.iter().copied());
        let version_model = gtk::StringList::new(&initial_version_items);
        let version_expr = gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            gtk::Expression::NONE,
            "string",
        );
        let version_dropdown = gtk::DropDown::new(Some(version_model.clone()), Some(version_expr));
        version_dropdown.set_enable_search(true);
        version_dropdown.set_width_request(132);
        {
            let input_sender = sender.input_sender().clone();
            version_dropdown.connect_selected_notify(move |dd| {
                input_sender
                    .send(DiscoverInput::SetGameVersion(dd.selected()))
                    .ok();
            });
        }

        let loader_labels: Vec<&str> = LOADER_OPTIONS.iter().map(|(label, _)| *label).collect();
        let loader_model = gtk::StringList::new(&loader_labels);
        let loader_dropdown = gtk::DropDown::new(Some(loader_model), gtk::Expression::NONE);
        loader_dropdown.set_width_request(132);
        {
            let input_sender = sender.input_sender().clone();
            loader_dropdown.connect_selected_notify(move |dd| {
                input_sender
                    .send(DiscoverInput::SetLoader(dd.selected()))
                    .ok();
            });
        }

        // Native Libadwaita filter popover (attached to HeaderBar MenuButton)
        let filter_popover = gtk::Popover::new();
        filter_popover.set_autohide(true);
        filter_popover.set_position(gtk::PositionType::Bottom);

        let popover_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
        popover_box.set_margin_top(12);
        popover_box.set_margin_bottom(12);
        popover_box.set_margin_start(12);
        popover_box.set_margin_end(12);
        popover_box.set_width_request(264);

        let version_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let version_lbl = gtk::Label::new(Some("Version"));
        version_lbl.set_halign(gtk::Align::Start);
        version_lbl.set_hexpand(true);
        version_row.append(&version_lbl);
        version_row.append(&version_dropdown);
        popover_box.append(&version_row);

        let loader_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let loader_lbl = gtk::Label::new(Some("Loader"));
        loader_lbl.set_halign(gtk::Align::Start);
        loader_lbl.set_hexpand(true);
        loader_row.append(&loader_lbl);
        loader_row.append(&loader_dropdown);
        popover_box.append(&loader_row);

        popover_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let cat_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let cat_lbl = gtk::Label::new(Some("Categories"));
        cat_lbl.set_css_classes(&["caption-heading", "dim-label"]);
        cat_lbl.set_halign(gtk::Align::Start);
        cat_lbl.set_valign(gtk::Align::Center);
        cat_lbl.set_hexpand(true);
        let clear_filters_btn = gtk::Button::with_label("Clear");
        clear_filters_btn.set_css_classes(&["flat"]);
        clear_filters_btn.set_visible(false);
        {
            let input_sender = sender.input_sender().clone();
            clear_filters_btn.connect_clicked(move |_| {
                input_sender.send(DiscoverInput::ClearFilters).ok();
            });
        }
        cat_header.append(&cat_lbl);
        cat_header.append(&clear_filters_btn);
        popover_box.append(&cat_header);

        let cat_grid = gtk::Grid::new();
        cat_grid.set_column_spacing(8);
        cat_grid.set_row_spacing(4);
        cat_grid.set_column_homogeneous(true);

        let mut category_checks = HashMap::new();
        for (idx, (slug, label)) in MODPACK_CATEGORIES.iter().enumerate() {
            let check = gtk::CheckButton::with_label(label);
            let slug_owned = (*slug).to_string();
            let input_sender = sender.input_sender().clone();
            check.connect_toggled(move |cb| {
                input_sender
                    .send(DiscoverInput::ToggleCategory(
                        slug_owned.clone(),
                        cb.is_active(),
                    ))
                    .ok();
            });
            cat_grid.attach(&check, (idx % 2) as i32, (idx / 2) as i32, 1, 1);
            category_checks.insert((*slug).to_string(), check);
        }
        popover_box.append(&cat_grid);
        filter_popover.set_child(Some(&popover_box));

        let nav_view = adw::NavigationView::new();
        let sidebar_toggle = gtk::ToggleButton::new();
        let search_bar = gtk::SearchBar::new();
        let search_entry = gtk::SearchEntry::new();
        let search_btn = gtk::ToggleButton::new();
        let filter_btn = gtk::MenuButton::new();

        search_bar.connect_entry(&search_entry);
        search_btn
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .sync_create()
            .build();
        filter_btn.set_popover(Some(&filter_popover));

        {
            let input_sender = sender.input_sender().clone();
            search_entry.connect_search_changed(move |entry| {
                input_sender
                    .send(DiscoverInput::SearchDraftChanged(entry.text().to_string()))
                    .ok();
            });
        }
        {
            let input_sender = sender.input_sender().clone();
            nav_view.connect_popped(move |_, page| match page.tag().as_deref() {
                Some("details") => {
                    input_sender.send(DiscoverInput::PoppedDetails).ok();
                }
                Some("section") => {
                    input_sender.send(DiscoverInput::PoppedSection).ok();
                }
                _ => {}
            });
        }

        let model = DiscoverView {
            search_query: String::new(),
            search_draft: String::new(),
            debounce_source: None,
            sort: ModpackSort::Downloads,
            game_version: None,
            loader: None,
            selected_categories: HashSet::new(),
            syncing_controls: false,
            active_page: DiscoverPage::Browse,
            page_before_details: DiscoverPage::Browse,
            last_emitted_subpage: None,
            available_game_versions,

            home_generation: 0,
            section_generation: 0,
            results_generation: 0,
            home_loading_count: 0,
            loading_section: false,
            loading_more_section: false,
            loading_results: false,
            loading_more_popular: false,
            loading_more_results: false,
            error: None,
            section_error: None,

            section_sort: ModpackSort::Downloads,
            popular_offset: 0,
            popular_total_hits: 0,
            section_offset: 0,
            section_total_hits: 0,
            results_offset: 0,
            results_total_hits: 0,

            carousel_packs,
            updated_packs,
            newest_packs,
            popular_packs,
            section_packs,
            results_packs,
            screenshot_cards,

            installed_keys: HashSet::new(),

            nav_view,
            sidebar_toggle,
            search_bar,
            search_entry,
            search_btn,
            filter_btn,
            filter_popover,
            clear_filters_btn,
            sort_dropdown,
            section_sort_dropdown,
            version_dropdown,
            version_model,
            loader_dropdown,
            category_checks,

            show_details: false,
            selected_details: None,
            pending_author: None,
            loading_details: false,
            available_versions: Vec::new(),
            selected_version_idx: 0,
            current_folder: None,
            available_groups: Vec::new(),

            icon_cache: HashMap::new(),
            requested_icons: HashSet::new(),
            screenshot_cache: HashMap::new(),
            color_cache: HashMap::new(),
            carousel_css_provider: gtk::CssProvider::new(),

            version_dialog,
            description_dialog,
            install_dialog,
        };

        let nav_view_ref = &model.nav_view;
        let sidebar_toggle_ref = &model.sidebar_toggle;
        let search_bar_ref = &model.search_bar;
        let search_entry_ref = &model.search_entry;
        let search_btn_ref = &model.search_btn;
        let filter_btn_ref = &model.filter_btn;
        let sort_dropdown = &model.sort_dropdown;
        let section_sort_dropdown = &model.section_sort_dropdown;
        let featured_carousel = model.carousel_packs.widget();
        let updated_grid = model.updated_packs.widget();
        let newest_grid = model.newest_packs.widget();
        let popular_grid = model.popular_packs.widget();
        let section_grid = model.section_packs.widget();
        let results_grid = model.results_packs.widget();
        let screenshot_carousel = model.screenshot_cards.widget();

        let widgets = view_output!();

        #[allow(deprecated)]
        widgets.carousel_container.style_context().add_provider(
            &model.carousel_css_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        sender.input(DiscoverInput::LoadHome);
        {
            let sender_clone = sender.input_sender().clone();
            crate::backend::core::tasks::spawn_io(move || {
                let res = crate::backend::instance::modpack::get_game_versions();
                sender_clone
                    .send(DiscoverInput::GameVersionsReady(res))
                    .ok();
            });
        }

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            DiscoverInput::LoadHome => {
                self.fetch_home_feeds(&sender);
            }
            DiscoverInput::HomeFeedReady(gen, kind, result) => {
                if gen != self.home_generation {
                    return;
                }
                self.home_loading_count = self.home_loading_count.saturating_sub(1);
                match result {
                    Ok(page) => {
                        match kind {
                            HomeFeedKind::Featured => {
                                let mut urls_to_fetch = Vec::new();
                                {
                                    let mut guard = self.carousel_packs.guard();
                                    guard.clear();
                                    for pack in page.items {
                                        let icon_tex = pack
                                            .icon_url
                                            .as_ref()
                                            .and_then(|url| self.icon_cache.get(url))
                                            .cloned();
                                        let installed =
                                            is_pack_installed(&pack, &self.installed_keys);
                                        if let Some(ref url) = pack.icon_url {
                                            urls_to_fetch.push(url.clone());
                                        }
                                        guard.push_back((pack, icon_tex, installed));
                                    }
                                }
                                for url in urls_to_fetch {
                                    self.request_icon_if_missing(&url, &sender);
                                }
                                self.update_active_carousel_color();
                            }
                            HomeFeedKind::Updated => {
                                let urls = populate_grid(
                                    &mut self.updated_packs,
                                    &self.icon_cache,
                                    &self.installed_keys,
                                    page.items,
                                    true,
                                );
                                for url in urls {
                                    self.request_icon_if_missing(&url, &sender);
                                }
                            }
                            HomeFeedKind::Newest => {
                                let urls = populate_grid(
                                    &mut self.newest_packs,
                                    &self.icon_cache,
                                    &self.installed_keys,
                                    page.items,
                                    true,
                                );
                                for url in urls {
                                    self.request_icon_if_missing(&url, &sender);
                                }
                            }
                            HomeFeedKind::Popular => {
                                self.popular_offset = page.offset + page.items.len() as u32;
                                self.popular_total_hits = page.total_hits;
                                let urls = populate_grid(
                                    &mut self.popular_packs,
                                    &self.icon_cache,
                                    &self.installed_keys,
                                    page.items,
                                    true,
                                );
                                for url in urls {
                                    self.request_icon_if_missing(&url, &sender);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if self.carousel_packs.is_empty()
                            && self.popular_packs.is_empty()
                            && self.updated_packs.is_empty()
                            && self.newest_packs.is_empty()
                        {
                            self.error = Some(e);
                        }
                    }
                }
            }
            DiscoverInput::GameVersionsReady(result) => {
                if let Ok(versions) = result {
                    if !versions.is_empty() {
                        self.syncing_controls = true;
                        self.available_game_versions = versions;
                        let mut labels: Vec<&str> = Vec::with_capacity(self.available_game_versions.len() + 1);
                        labels.push("Any Version");
                        labels.extend(self.available_game_versions.iter().map(|s| s.as_str()));
                        self.version_model
                            .splice(0, self.version_model.n_items(), &labels);
                        let selected = self
                            .game_version
                            .as_deref()
                            .and_then(|v| {
                                self.available_game_versions.iter().position(|entry| entry == v)
                            })
                            .map(|i| (i + 1) as u32)
                            .unwrap_or(0);
                        self.version_dropdown.set_selected(selected);
                        self.syncing_controls = false;
                    }
                }
            }
            DiscoverInput::LoadMorePopular => {
                if self.loading_more_popular || !self.popular_has_more() {
                    return;
                }
                self.loading_more_popular = true;
                let gen = self.home_generation;
                let mut query = ModpackQuery::new(ModpackSort::Downloads, POPULAR_PAGE_SIZE);
                query.offset = self.popular_offset;
                let sender_clone = sender.input_sender().clone();
                crate::backend::core::tasks::spawn_io(move || {
                    let source = ModrinthSource;
                    let result = source.search_page(&query);
                    sender_clone
                        .send(DiscoverInput::MorePopularReady(gen, result))
                        .ok();
                });
            }
            DiscoverInput::MorePopularReady(gen, result) => {
                if gen != self.home_generation {
                    return;
                }
                self.loading_more_popular = false;
                if let Ok(page) = result {
                    self.popular_offset = page.offset + page.items.len() as u32;
                    self.popular_total_hits = page.total_hits;
                    let urls = populate_grid(
                        &mut self.popular_packs,
                        &self.icon_cache,
                        &self.installed_keys,
                        page.items,
                        false,
                    );
                    for url in urls {
                        self.request_icon_if_missing(&url, &sender);
                    }
                }
            }
            DiscoverInput::Search(query) => {
                if let Some(src) = self.debounce_source.take() {
                    src.remove();
                }
                self.search_query = query.trim().to_string();
                self.search_draft = self.search_query.clone();
                self.sync_controls_from_state();
                self.trigger_query_refresh(&sender);
            }
            DiscoverInput::SearchDraftChanged(text) => {
                if self.syncing_controls {
                    return;
                }
                if let Some(src) = self.debounce_source.take() {
                    src.remove();
                }
                self.search_draft = text.clone();
                if text.trim().is_empty() {
                    if !self.search_query.is_empty() {
                        self.search_query.clear();
                        self.trigger_query_refresh(&sender);
                    }
                    return;
                }
                let sender_clone = sender.input_sender().clone();
                self.debounce_source = Some(glib::timeout_add_local_once(
                    Duration::from_millis(SEARCH_DEBOUNCE_MS),
                    move || {
                        sender_clone
                            .send(DiscoverInput::ApplyDebouncedSearch)
                            .ok();
                    },
                ));
            }
            DiscoverInput::ApplyDebouncedSearch => {
                self.debounce_source = None;
                let trimmed = self.search_draft.trim().to_string();
                if trimmed != self.search_query {
                    self.search_query = trimmed;
                    self.trigger_query_refresh(&sender);
                }
            }
            DiscoverInput::SetSort(idx) => {
                if self.syncing_controls {
                    return;
                }
                if let Some(&sort) = SEARCH_SORT_OPTIONS.get(idx as usize) {
                    if sort != self.sort {
                        self.sort = sort;
                        if self.active_page == DiscoverPage::Search {
                            self.fetch_results(&sender, false);
                        }
                    }
                }
            }
            DiscoverInput::SetGameVersion(idx) => {
                if self.syncing_controls {
                    return;
                }
                let next = if idx == 0 {
                    None
                } else {
                    self.available_game_versions
                        .get((idx - 1) as usize)
                        .cloned()
                };
                if next != self.game_version {
                    self.game_version = next;
                    self.trigger_query_refresh(&sender);
                }
            }
            DiscoverInput::SetLoader(idx) => {
                if self.syncing_controls {
                    return;
                }
                let next = LOADER_OPTIONS
                    .get(idx as usize)
                    .and_then(|(_, opt)| opt.clone());
                if next != self.loader {
                    self.loader = next;
                    self.trigger_query_refresh(&sender);
                }
            }
            DiscoverInput::ToggleCategory(slug, active) => {
                if self.syncing_controls {
                    return;
                }
                let changed = if active {
                    self.selected_categories.insert(slug)
                } else {
                    self.selected_categories.remove(&slug)
                };
                if changed {
                    self.trigger_query_refresh(&sender);
                }
            }
            DiscoverInput::SeeAll(sort) => {
                self.section_sort = sort;
                self.active_page = DiscoverPage::Section;
                self.search_bar.set_search_mode(false);
                self.seed_section_from_home(sort);
                self.sync_controls_from_state();
                self.notify_subpage_for_current(&sender);
                if self
                    .nav_view
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    != Some("section")
                {
                    self.nav_view.push_by_tag("section");
                }
                self.fetch_section(&sender, false);
            }
            DiscoverInput::LoadMoreSection => {
                if self.loading_more_section || !self.section_has_more() {
                    return;
                }
                self.fetch_section(&sender, true);
            }
            DiscoverInput::SectionReady {
                gen,
                append,
                result,
            } => {
                if gen != self.section_generation {
                    return;
                }
                self.loading_section = false;
                self.loading_more_section = false;
                match result {
                    Ok(page) => {
                        self.section_error = None;
                        self.section_offset = page.offset + page.items.len() as u32;
                        self.section_total_hits = page.total_hits;
                        let urls = populate_grid(
                            &mut self.section_packs,
                            &self.icon_cache,
                            &self.installed_keys,
                            page.items,
                            !append,
                        );
                        for url in urls {
                            self.request_icon_if_missing(&url, &sender);
                        }
                    }
                    Err(e) => {
                        if !append {
                            self.section_error = Some(e);
                        }
                    }
                }
            }
            DiscoverInput::ClearFilters => {
                self.game_version = None;
                self.loader = None;
                self.selected_categories.clear();
                self.sync_controls_from_state();
                self.trigger_query_refresh(&sender);
            }
            DiscoverInput::CloseSubpage => {
                if self.active_page == DiscoverPage::Section {
                    if self
                        .nav_view
                        .visible_page()
                        .and_then(|p| p.tag())
                        .as_deref()
                        == Some("section")
                    {
                        self.nav_view.pop_to_tag("home");
                    }
                    self.active_page = DiscoverPage::Browse;
                    self.section_error = None;
                    self.notify_subpage_for_current(&sender);
                } else {
                    sender.input(DiscoverInput::ResetToHome);
                }
            }
            DiscoverInput::PoppedSection => {
                if self.active_page == DiscoverPage::Section {
                    self.active_page = DiscoverPage::Browse;
                    self.section_error = None;
                    self.notify_subpage_for_current(&sender);
                }
            }
            DiscoverInput::PoppedDetails => {
                self.show_details = false;
                self.active_page = self.page_before_details;
                sender.output(DiscoverOutput::DetailsClosed).ok();
            }
            DiscoverInput::ResetToHome => {
                if let Some(src) = self.debounce_source.take() {
                    src.remove();
                }
                self.search_query.clear();
                self.search_draft.clear();
                if !self.search_entry.text().is_empty() {
                    self.search_entry.set_text("");
                }
                self.search_bar.set_search_mode(false);
                self.sort = ModpackSort::Downloads;
                self.game_version = None;
                self.loader = None;
                self.selected_categories.clear();
                self.active_page = DiscoverPage::Browse;
                self.error = None;
                self.section_error = None;
                self.sync_controls_from_state();
                self.notify_subpage_for_current(&sender);
                if self.carousel_packs.is_empty() && self.popular_packs.is_empty() {
                    self.fetch_home_feeds(&sender);
                }
            }
            DiscoverInput::LoadMoreResults => {
                if self.loading_more_results || !self.results_has_more() {
                    return;
                }
                self.fetch_results(&sender, true);
            }
            DiscoverInput::ResultsReady {
                gen,
                append,
                result,
            } => {
                if gen != self.results_generation {
                    return;
                }
                self.loading_results = false;
                self.loading_more_results = false;
                match result {
                    Ok(page) => {
                        self.error = None;
                        self.results_offset = page.offset + page.items.len() as u32;
                        self.results_total_hits = page.total_hits;
                        let urls = populate_grid(
                            &mut self.results_packs,
                            &self.icon_cache,
                            &self.installed_keys,
                            page.items,
                            !append,
                        );
                        for url in urls {
                            self.request_icon_if_missing(&url, &sender);
                        }
                    }
                    Err(e) => {
                        if !append {
                            self.error = Some(e);
                        }
                    }
                }
            }
            DiscoverInput::LoadDetails(slug) => {
                self.pending_author = self.find_known_author(&slug);
                if self.active_page != DiscoverPage::Details {
                    self.page_before_details = self.active_page;
                }
                self.active_page = DiscoverPage::Details;
                self.show_details = true;
                self.loading_details = true;
                self.selected_details = None;
                self.screenshot_cards.guard().clear();

                sender.output(DiscoverOutput::DetailsOpened).ok();
                if self
                    .nav_view
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    != Some("details")
                {
                    self.nav_view.push_by_tag("details");
                }

                let slug_clone = slug.clone();
                let sender_clone = sender.input_sender().clone();
                crate::backend::core::tasks::spawn_io(move || {
                    let source = ModrinthSource;
                    let details_res = source.get_details(&slug_clone);
                    sender_clone
                        .send(DiscoverInput::DetailsReady(Box::new(details_res)))
                        .ok();

                    let versions_res = source.get_versions(&slug_clone);
                    sender_clone
                        .send(DiscoverInput::VersionsReady(versions_res))
                        .ok();
                });
            }
            DiscoverInput::DetailsReady(result) => {
                self.loading_details = false;
                match *result {
                    Ok(mut details) => {
                        if details.info.author.is_none() {
                            details.info.author = self.pending_author.take();
                        } else {
                            self.pending_author = None;
                        }

                        let mut guard = self.screenshot_cards.guard();
                        for url in &details.screenshots {
                            if let Some(tex) = self.screenshot_cache.get(url) {
                                guard.push_back(tex.clone());
                            } else {
                                fetch_screenshot(url.clone(), sender.input_sender().clone());
                            }
                        }
                        drop(guard);

                        if let Some(ref icon_url) = details.info.icon_url {
                            self.request_icon_if_missing(icon_url, &sender);
                        }

                        self.selected_details = Some(details);
                    }
                    Err(e) => {
                        self.pending_author = None;
                        self.error = Some(e);
                        self.show_details = false;
                        self.active_page = self.page_before_details;
                        if self
                            .nav_view
                            .visible_page()
                            .and_then(|p| p.tag())
                            .as_deref()
                            == Some("details")
                        {
                            self.nav_view.pop();
                        }
                        sender.output(DiscoverOutput::DetailsClosed).ok();
                    }
                }
            }
            DiscoverInput::VersionsReady(result) => match result {
                Ok(versions) => {
                    self.available_versions = versions;
                    self.selected_version_idx = 0;
                }
                Err(e) => {
                    eprintln!("[discover] Failed to load versions: {}", e);
                }
            },
            DiscoverInput::IconLoaded {
                url,
                width,
                height,
                rgba,
                average_color,
            } => {
                let gbytes = glib::Bytes::from(&rgba);
                let texture = gdk::MemoryTexture::new(
                    width,
                    height,
                    gdk::MemoryFormat::R8g8b8a8,
                    &gbytes,
                    (width * 4) as usize,
                );
                let texture: gdk::Texture = texture.upcast();

                self.icon_cache.insert(url.clone(), texture.clone());
                if let Some(color) = average_color {
                    self.color_cache.insert(url.clone(), color);
                }

                {
                    let mut carousel_guard = self.carousel_packs.guard();
                    for i in 0..carousel_guard.len() {
                        if let Some(card) = carousel_guard.get_mut(i) {
                            if card.info.icon_url.as_deref() == Some(url.as_str()) {
                                card.icon = Some(texture.clone());
                                carousel_guard.send(i, ());
                            }
                        }
                    }
                }

                update_grid_icons(&mut self.updated_packs, &url, &texture);
                update_grid_icons(&mut self.newest_packs, &url, &texture);
                update_grid_icons(&mut self.popular_packs, &url, &texture);
                update_grid_icons(&mut self.section_packs, &url, &texture);
                update_grid_icons(&mut self.results_packs, &url, &texture);
                self.update_active_carousel_color();
            }
            DiscoverInput::ScreenshotLoaded {
                url,
                width,
                height,
                rgba,
            } => {
                let gbytes = glib::Bytes::from(&rgba);
                let texture = gdk::MemoryTexture::new(
                    width,
                    height,
                    gdk::MemoryFormat::R8g8b8a8,
                    &gbytes,
                    (width * 4) as usize,
                );
                let texture: gdk::Texture = texture.upcast();

                self.screenshot_cache.insert(url.clone(), texture.clone());

                if let Some(ref details) = self.selected_details {
                    if details.screenshots.contains(&url) {
                        self.screenshot_cards.guard().push_back(texture);
                    }
                }
            }
            DiscoverInput::SelectVersion(idx) => {
                let idx_usize = idx as usize;
                if idx_usize < self.available_versions.len() {
                    self.selected_version_idx = idx_usize;
                }
            }
            DiscoverInput::CloseDetails => {
                self.show_details = false;
                self.active_page = self.page_before_details;
                if self
                    .nav_view
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    == Some("details")
                {
                    self.nav_view.pop();
                }
                sender.output(DiscoverOutput::DetailsClosed).ok();
            }
            DiscoverInput::InstallClicked => {
                if !self.available_versions.is_empty() {
                    let default_name = self
                        .selected_details
                        .as_ref()
                        .map(|d| d.info.title.clone())
                        .unwrap_or_else(|| "My Modpack Instance".to_string());
                    self.install_dialog.emit(ModpackInstallDialogInput::Show {
                        default_name,
                        versions: self.available_versions.clone(),
                        selected_idx: self.selected_version_idx,
                        target_group: self.current_folder.clone(),
                        available_groups: self.available_groups.clone(),
                    });
                    let parent = relm4::main_application().active_window();
                    self.install_dialog.widget().present(parent.as_ref());
                }
            }
            DiscoverInput::PerformInstallWithNameGroup(name, version, group) => {
                sender
                    .output(DiscoverOutput::InstallModpack(
                        name,
                        version,
                        group,
                        "Modrinth".to_string(),
                    ))
                    .ok();

                self.show_details = false;
                self.active_page = self.page_before_details;
                sender.output(DiscoverOutput::DetailsClosed).ok();
            }
            DiscoverInput::UpdateGroups {
                current_folder,
                available_groups,
            } => {
                self.current_folder = current_folder;
                self.available_groups = available_groups;
            }
            DiscoverInput::UpdateInstalledInstances(names) => {
                self.installed_keys = names
                    .into_iter()
                    .map(|n| normalize_pack_key(&n))
                    .filter(|k| !k.is_empty())
                    .collect();
                self.update_all_installed_states();
            }
            DiscoverInput::CarouselScroll(_pos) => {
                self.update_active_carousel_color();
            }
            DiscoverInput::ScreenshotScroll(_pos) => {}
            DiscoverInput::Refresh => {
                clear_caches();
                self.requested_icons.clear();
                match self.active_page {
                    DiscoverPage::Details => {
                        if let Some(ref details) = self.selected_details {
                            sender.input(DiscoverInput::LoadDetails(details.info.slug.clone()));
                        }
                    }
                    DiscoverPage::Browse => {
                        self.fetch_home_feeds(&sender);
                    }
                    DiscoverPage::Section => {
                        self.fetch_section(&sender, false);
                    }
                    DiscoverPage::Search => {
                        self.fetch_results(&sender, false);
                    }
                }
            }
            DiscoverInput::OpenVersionDialog => {
                self.version_dialog.emit(VersionDialogInput::Show(
                    self.available_versions.clone(),
                    self.selected_version_idx,
                ));
                let parent = relm4::main_application().active_window();
                self.version_dialog.widget().present(parent.as_ref());
            }
            DiscoverInput::OpenUrl(url) => {
                crate::frontend::utils::open_url(&url);
            }
            DiscoverInput::ShowFullDescription => {
                if let Some(ref details) = self.selected_details {
                    let body = details
                        .body
                        .clone()
                        .unwrap_or_else(|| details.info.description.clone());
                    self.description_dialog.emit(DescriptionDialogInput::Show {
                        title: details.info.title.clone(),
                        body,
                    });
                    let parent = relm4::main_application().active_window();
                    self.description_dialog.widget().present(parent.as_ref());
                }
            }
        }
    }
}

fn populate_grid(
    grid: &mut FactoryVecDeque<ModpackCard>,
    icon_cache: &HashMap<String, gdk::Texture>,
    installed_keys: &HashSet<String>,
    packs: Vec<ModpackInfo>,
    clear_first: bool,
) -> Vec<String> {
    let mut urls_to_fetch = Vec::new();
    let mut guard = grid.guard();
    if clear_first {
        guard.clear();
    }
    for pack in packs {
        let icon_tex = pack
            .icon_url
            .as_ref()
            .and_then(|url| icon_cache.get(url))
            .cloned();
        let installed = is_pack_installed(&pack, installed_keys);
        if let Some(ref url) = pack.icon_url {
            urls_to_fetch.push(url.clone());
        }
        guard.push_back((pack, icon_tex, installed));
    }
    urls_to_fetch
}

fn fetch_icon(url: String, sender: relm4::Sender<DiscoverInput>) {
    let url_clone = url.clone();
    crate::backend::core::image_cache::fetch_image_async(url, move |res| {
        if let Some(img) = res {
            let _ = sender.send(DiscoverInput::IconLoaded {
                url: url_clone,
                width: img.width,
                height: img.height,
                rgba: img.rgba,
                average_color: img.average_color,
            });
        }
    });
}

fn fetch_screenshot(url: String, sender: relm4::Sender<DiscoverInput>) {
    let url_clone = url.clone();
    crate::backend::core::image_cache::fetch_image_async(url, move |res| {
        if let Some(img) = res {
            let _ = sender.send(DiscoverInput::ScreenshotLoaded {
                url: url_clone,
                width: img.width,
                height: img.height,
                rgba: img.rgba,
            });
        }
    });
}
