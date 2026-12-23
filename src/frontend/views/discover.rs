use crate::backend::instance::modpack::{
    ModpackDetails, ModpackInfo, ModpackSource, ModpackVersionInfo, ModrinthSource,
};
use crate::frontend::dialogs::description::{DescriptionDialog, DescriptionDialogInput};
use crate::frontend::utils::format::{escape_pango as escape, format_downloads};
use adw::prelude::*;
use gtk::gdk;
use gtk::glib;
use relm4::factory::FactoryVecDeque;
use relm4::prelude::*;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// 1. Modpack Card Factory Component (for lists/grids)
// ---------------------------------------------------------------------------
pub struct ModpackCard {
    pub info: ModpackInfo,
    pub icon: Option<gdk::Texture>,
}

#[derive(Debug)]
pub enum ModpackCardOutput {
    Clicked(String),
}

#[relm4::factory(pub)]
impl FactoryComponent for ModpackCard {
    type Init = (ModpackInfo, Option<gdk::Texture>);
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
            set_height_request: 96,
            set_hexpand: false,
            set_vexpand: false,
            connect_clicked[sender, slug = self.info.slug.clone()] => move |_| {
                sender.output(ModpackCardOutput::Clicked(slug.clone())).ok();
            },

            gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 12,
                set_margin_all: 10,

                gtk::Stack {
                    set_hhomogeneous: true,
                    set_vhomogeneous: true,
                    set_valign: gtk::Align::Center,
                    add_css_class: "overview-card-icon",

                    add_named[Some("icon")] = &gtk::Image {
                        #[watch]
                        set_paintable: self.icon.as_ref().map(|t| t as &gdk::Texture),
                        set_pixel_size: 56,
                    },
                    add_named[Some("fallback")] = &gtk::Image {
                        set_icon_name: Some("package-x-generic-symbolic"),
                        set_pixel_size: 56,
                    },

                    #[watch]
                    set_visible_child_name: if self.icon.is_some() { "icon" } else { "fallback" },
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 4,
                    set_valign: gtk::Align::Center,
                    set_hexpand: true,

                    gtk::Label {
                        set_label: &self.info.title,
                        set_css_classes: &["overview-card-title"],
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_halign: gtk::Align::Start,
                        set_max_width_chars: 18,
                    },

                    gtk::Label {
                        set_label: &self.info.description,
                        set_css_classes: &["overview-card-subtitle"],
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_halign: gtk::Align::Start,
                        set_wrap: true,
                        set_wrap_mode: gtk::pango::WrapMode::Word,
                        set_lines: 2,
                        set_max_width_chars: 22,
                    },
                }
            }
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            info: init.0,
            icon: init.1,
        }
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// 2. Carousel Card Factory Component (for featured carousel)
// ---------------------------------------------------------------------------
pub struct CarouselCard {
    pub info: ModpackInfo,
    pub icon: Option<gdk::Texture>,
}

#[derive(Debug)]
pub enum CarouselCardOutput {
    Clicked(String),
}

#[relm4::factory(pub)]
impl FactoryComponent for CarouselCard {
    type Init = (ModpackInfo, Option<gdk::Texture>);
    type Input = ();
    type Output = CarouselCardOutput;
    type CommandOutput = ();
    type ParentWidget = adw::Carousel;

    view! {
        #[root]
        #[name = "card_button"]
        gtk::Button {
            set_has_frame: false,
            set_css_classes: &["featured-carousel-item"],
            set_height_request: 200,
            set_hexpand: true,
            connect_clicked[sender, slug = self.info.slug.clone()] => move |_| {
                sender.output(CarouselCardOutput::Clicked(slug.clone())).ok();
            },

            gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 16,
                set_margin_start: 24,
                set_margin_end: 24,
                set_margin_top: 16,
                set_margin_bottom: 16,

                gtk::Stack {
                    set_hhomogeneous: true,
                    set_vhomogeneous: true,
                    set_valign: gtk::Align::Center,

                    add_named[Some("icon")] = &gtk::Image {
                        #[watch]
                        set_paintable: self.icon.as_ref().map(|t| t as &gdk::Texture),
                        set_pixel_size: 96,
                    },
                    add_named[Some("fallback")] = &gtk::Image {
                        set_icon_name: Some("package-x-generic-symbolic"),
                        set_pixel_size: 96,
                    },
                    #[watch]
                    set_visible_child_name: if self.icon.is_some() { "icon" } else { "fallback" },
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 8,
                    set_valign: gtk::Align::Center,
                    set_hexpand: true,

                    gtk::Label {
                        set_label: &self.info.title,
                        set_css_classes: &["title-3"],
                        set_halign: gtk::Align::Start,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_lines: 1,
                    },

                    gtk::Label {
                        set_label: &self.info.description,
                        set_css_classes: &["body"],
                        set_halign: gtk::Align::Start,
                        set_wrap: true,
                        set_wrap_mode: gtk::pango::WrapMode::Word,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_lines: 2,
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 16,

                        gtk::Label {
                            set_label: &format!("⬇ {} Downloads", format_downloads(self.info.downloads)),
                            set_css_classes: &["dim-label", "caption"],
                            set_valign: gtk::Align::Center,
                        },
                    }
                }
            }
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            info: init.0,
            icon: init.1,
        }
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// 3. Screenshot Card Factory Component (for details screenshot gallery)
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
// 3b. Version Select Row Factory Component (for dialog version list)
// ---------------------------------------------------------------------------
pub struct VersionSelectRow {
    pub version: ModpackVersionInfo,
    pub index: usize,
    pub is_selected: bool,
}

#[derive(Debug)]
pub enum VersionSelectRowOutput {
    Selected(usize),
}

#[relm4::factory(pub)]
impl FactoryComponent for VersionSelectRow {
    type Init = (ModpackVersionInfo, usize, bool);
    type Input = ();
    type Output = VersionSelectRowOutput;
    type CommandOutput = ();
    type ParentWidget = gtk::ListBox;

    view! {
        adw::ActionRow {
            set_title: &escape(&self.version.name),
            set_subtitle: &escape(&format!(
                "{} · {} · {}",
                self.version.version_number,
                self.version.loaders.join(", "),
                self.version.game_versions.join(", ")
            )),
            set_activatable: true,

            add_suffix = &gtk::Image {
                set_icon_name: Some("object-select-symbolic"),
                #[watch]
                set_visible: self.is_selected,
                set_valign: gtk::Align::Center,
            },

            connect_activated[sender, idx = self.index] => move |_| {
                sender.output(VersionSelectRowOutput::Selected(idx)).ok();
            }
        }
    }

    fn init_model(init: Self::Init, _index: &DynamicIndex, _sender: FactorySender<Self>) -> Self {
        Self {
            version: init.0,
            index: init.1,
            is_selected: init.2,
        }
    }

    fn update(&mut self, _msg: Self::Input, _sender: FactorySender<Self>) {}
}

// ---------------------------------------------------------------------------
// 3c. Modpack Version Dialog Component
// ---------------------------------------------------------------------------
pub struct ModpackVersionDialog {
    versions: Vec<ModpackVersionInfo>,
    selected_idx: usize,
    visible: bool,
    version_rows: FactoryVecDeque<VersionSelectRow>,
}

#[derive(Debug)]
pub enum VersionDialogInput {
    Show(Vec<ModpackVersionInfo>, usize),
    Select(usize),
    Confirm,
    Close,
}

#[derive(Debug)]
pub enum VersionDialogOutput {
    Selected(usize),
}

#[relm4::component(pub)]
impl Component for ModpackVersionDialog {
    type Init = ();
    type Input = VersionDialogInput;
    type Output = VersionDialogOutput;
    type CommandOutput = ();

    view! {
        adw::Dialog {
            set_title: "Select Version",
            set_content_width: 500,
            set_content_height: 450,
            set_can_close: true,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    #[wrap(Some)]
                    set_title_widget = &adw::WindowTitle {
                        set_title: "Select Modpack Version",
                    },
                },

                #[wrap(Some)]
                set_content = &gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 12,
                    set_margin_all: 16,

                    gtk::ScrolledWindow {
                        set_vexpand: true,
                        set_hscrollbar_policy: gtk::PolicyType::Never,
                        set_vscrollbar_policy: gtk::PolicyType::Automatic,

                        #[local_ref]
                        versions_list -> gtk::ListBox {
                            set_selection_mode: gtk::SelectionMode::None,
                            set_css_classes: &["boxed-list"],
                        }
                    }
                },

                add_bottom_bar = &gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 12,
                    set_margin_bottom: 16,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    set_halign: gtk::Align::Center,

                    gtk::Button {
                        set_label: "Cancel",
                        set_css_classes: &["pill"],
                        connect_clicked[sender] => move |_| {
                            sender.input(VersionDialogInput::Close);
                        }
                    },

                    gtk::Button {
                        set_label: "Use",
                        set_css_classes: &["pill", "suggested-action"],
                        connect_clicked[sender] => move |_| {
                            sender.input(VersionDialogInput::Confirm);
                        }
                    }
                }
            }
        }
    }

    fn init(_init: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let version_rows = FactoryVecDeque::builder()
            .launch(gtk::ListBox::new())
            .forward(sender.input_sender(), |out| match out {
                VersionSelectRowOutput::Selected(idx) => VersionDialogInput::Select(idx),
            });

        let model = ModpackVersionDialog {
            versions: Vec::new(),
            selected_idx: 0,
            visible: false,
            version_rows,
        };

        let versions_list = model.version_rows.widget();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            VersionDialogInput::Show(versions, selected) => {
                self.versions = versions;
                self.selected_idx = selected;
                self.visible = true;

                let mut guard = self.version_rows.guard();
                guard.clear();
                for (idx, v) in self.versions.iter().enumerate() {
                    guard.push_back((v.clone(), idx, idx == self.selected_idx));
                }
            }
            VersionDialogInput::Select(idx) => {
                let old_idx = self.selected_idx;
                self.selected_idx = idx;
                let mut guard = self.version_rows.guard();
                if old_idx < guard.len() {
                    if let Some(row) = guard.get_mut(old_idx) {
                        row.is_selected = false;
                        guard.send(old_idx, ());
                    }
                }
                if idx < guard.len() {
                    if let Some(row) = guard.get_mut(idx) {
                        row.is_selected = true;
                        guard.send(idx, ());
                    }
                }
            }
            VersionDialogInput::Confirm => {
                sender.output(VersionDialogOutput::Selected(self.selected_idx)).ok();
                self.visible = false;
                root.close();
            }
            VersionDialogInput::Close => {
                self.visible = false;
                root.close();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 3d. Modpack Install Dialog Component
// ---------------------------------------------------------------------------
pub struct ModpackInstallDialog {
    name: String,
    versions: Vec<ModpackVersionInfo>,
    selected_idx: usize,
    target_group: Option<String>,
    available_groups: Vec<String>,
    selected_group_idx: u32,
    current_step: usize,
    search_text: String,

    group_model: gtk::StringList,
    version_rows: FactoryVecDeque<VersionSelectRow>,
    name_entry: Option<adw::EntryRow>,
}

#[derive(Debug)]
pub enum ModpackInstallDialogInput {
    Show {
        default_name: String,
        versions: Vec<ModpackVersionInfo>,
        selected_idx: usize,
        target_group: Option<String>,
        available_groups: Vec<String>,
    },
    SetName(String),
    SelectGroup(u32),
    SelectVersion(usize),
    SearchChanged(String),
    SetStep(usize),
    NextStep,
    PrevStep,
    Confirm,
    Close,
}

#[derive(Debug)]
pub enum ModpackInstallDialogOutput {
    Install {
        name: String,
        version: ModpackVersionInfo,
        group: Option<String>,
    },
}

impl ModpackInstallDialog {
    fn update_version_list(&mut self) {
        let mut guard = self.version_rows.guard();
        guard.clear();
        let query = self.search_text.trim().to_lowercase();
        for (idx, v) in self.versions.iter().enumerate() {
            if query.is_empty()
                || v.name.to_lowercase().contains(&query)
                || v.version_number.to_lowercase().contains(&query)
                || v.game_versions.iter().any(|g| g.to_lowercase().contains(&query))
            {
                guard.push_back((v.clone(), idx, idx == self.selected_idx));
            }
        }
    }
}

#[relm4::component(pub)]
impl Component for ModpackInstallDialog {
    type Init = ();
    type Input = ModpackInstallDialogInput;
    type Output = ModpackInstallDialogOutput;
    type CommandOutput = ();

    view! {
        adw::Dialog {
            set_title: "Install Modpack",
            set_content_width: 500,
            set_content_height: 540,
            set_can_close: true,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    #[wrap(Some)]
                    set_title_widget = &adw::WindowTitle {
                        set_title: "Install Modpack",
                        #[watch]
                        set_subtitle: match model.current_step {
                            0 => "Step 1 of 2: General & Version",
                            _ => "Step 2 of 2: Confirm Details",
                        },
                    },
                },

                #[wrap(Some)]
                set_content = &gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 0,

                    gtk::Stack {
                        set_vexpand: true,
                        set_hexpand: true,
                        set_transition_type: gtk::StackTransitionType::SlideLeftRight,
                        set_transition_duration: 250,

                        // Step 1: General Details & Version Selector
                        add_named[Some("general")] = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            set_margin_top: 16,
                            set_margin_start: 16,
                            set_margin_end: 16,
                            set_margin_bottom: 4,

                            adw::PreferencesGroup {
                                set_title: "Instance Details",

                                #[name = "name_entry"]
                                adw::EntryRow {
                                    set_title: "Instance Name",
                                    connect_changed[sender] => move |entry| {
                                        sender.input(ModpackInstallDialogInput::SetName(entry.text().to_string()));
                                    },
                                    connect_entry_activated[sender] => move |_| {
                                        sender.input(ModpackInstallDialogInput::NextStep);
                                    },
                                },
                                adw::ComboRow {
                                    set_title: "Group / Folder",
                                    #[watch]
                                    set_model: Some(&model.group_model),
                                    #[watch]
                                    set_selected: model.selected_group_idx,
                                    connect_selected_notify[sender] => move |combo| {
                                        sender.input(ModpackInstallDialogInput::SelectGroup(combo.selected()));
                                    },
                                },
                            },

                            adw::PreferencesGroup {
                                set_title: "Modpack Version",

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 8,

                                    gtk::SearchEntry {
                                        set_placeholder_text: Some("Search modpack versions..."),
                                        connect_search_changed[sender] => move |entry| {
                                            sender.input(ModpackInstallDialogInput::SearchChanged(entry.text().to_string()));
                                        },
                                    },

                                    gtk::ScrolledWindow {
                                        set_vexpand: true,
                                        set_hscrollbar_policy: gtk::PolicyType::Never,
                                        set_vscrollbar_policy: gtk::PolicyType::Automatic,
                                        set_min_content_height: 180,

                                        #[local_ref]
                                        versions_list -> gtk::ListBox {
                                            set_selection_mode: gtk::SelectionMode::None,
                                            set_css_classes: &["boxed-list"],
                                        }
                                    }
                                }
                            }
                        },

                        // Step 2: Confirm Details
                        add_named[Some("confirm")] = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_margin_top: 16,
                            set_margin_start: 16,
                            set_margin_end: 16,
                            set_margin_bottom: 4,

                            adw::PreferencesPage {
                                adw::PreferencesGroup {
                                    set_title: "Summary &amp; Review",
                                    adw::ActionRow {
                                        set_title: "Instance Name",
                                        #[watch]
                                        set_subtitle: if model.name.trim().is_empty() { "Not set" } else { model.name.trim() },
                                    },
                                    adw::ActionRow {
                                        set_title: "Group / Folder",
                                        #[watch]
                                        set_subtitle: model.target_group.as_deref().unwrap_or("None (No Group)"),
                                    },
                                    adw::ActionRow {
                                        set_title: "Selected Modpack Version",
                                        #[watch]
                                        set_subtitle: &if let Some(v) = model.versions.get(model.selected_idx) {
                                            format!("{} ({}) · {}", v.name, v.version_number, v.game_versions.join(", "))
                                        } else {
                                            "Not selected".to_string()
                                        },
                                    },
                                },
                            }
                        },
                        #[watch]
                        set_visible_child_name: match model.current_step {
                            0 => "general",
                            _ => "confirm",
                        },
                    }
                },

                add_bottom_bar = &gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 12,
                    set_margin_bottom: 16,
                    set_margin_start: 16,
                    set_margin_end: 16,

                    // Left action button: Cancel on step 0, Back on step 1
                    gtk::Button {
                        #[watch]
                        set_label: if model.current_step == 0 { "Cancel" } else { "Back" },
                        set_css_classes: &["pill"],
                        connect_clicked[sender] => move |_| {
                            sender.input(ModpackInstallDialogInput::PrevStep);
                        }
                    },

                    gtk::Box { set_hexpand: true },

                    // Right action button: Next on step 0, Install Modpack on step 1
                    gtk::Button {
                        set_label: "Next",
                        set_css_classes: &["suggested-action", "pill"],
                        #[watch]
                        set_visible: model.current_step == 0,
                        #[watch]
                        set_sensitive: !model.name.trim().is_empty() && !model.versions.is_empty(),
                        connect_clicked[sender] => move |_| {
                            sender.input(ModpackInstallDialogInput::NextStep);
                        }
                    },

                    gtk::Button {
                        set_label: "Install Modpack",
                        set_css_classes: &["suggested-action", "pill"],
                        #[watch]
                        set_visible: model.current_step == 1,
                        #[watch]
                        set_sensitive: !model.name.trim().is_empty() && !model.versions.is_empty(),
                        connect_clicked[sender] => move |_| {
                            sender.input(ModpackInstallDialogInput::Confirm);
                        }
                    }
                }
            }
        }
    }

    fn init(_init: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let version_rows = FactoryVecDeque::builder()
            .launch(gtk::ListBox::new())
            .forward(sender.input_sender(), |out| match out {
                VersionSelectRowOutput::Selected(idx) => ModpackInstallDialogInput::SelectVersion(idx),
            });

        let group_model = gtk::StringList::new(&["None (No Group)"]);

        let model = ModpackInstallDialog {
            name: String::new(),
            versions: Vec::new(),
            selected_idx: 0,
            target_group: None,
            available_groups: Vec::new(),
            selected_group_idx: 0,
            current_step: 0,
            search_text: String::new(),
            group_model,
            version_rows,
            name_entry: None,
        };

        let versions_list = model.version_rows.widget();
        let widgets = view_output!();

        let mut model = model;
        model.name_entry = Some(widgets.name_entry.clone());

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            ModpackInstallDialogInput::Show { default_name, versions, selected_idx, target_group, available_groups } => {
                self.name = default_name.clone();
                self.versions = versions;
                self.selected_idx = selected_idx;
                self.target_group = target_group.clone();
                self.available_groups = available_groups;
                self.current_step = 0;
                self.search_text.clear();

                // Rebuild group string list model
                let items: Vec<String> = std::iter::once("None (No Group)".to_string())
                    .chain(self.available_groups.iter().cloned())
                    .collect();
                let str_refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
                self.group_model.splice(0, self.group_model.n_items(), &str_refs);

                self.selected_group_idx = if let Some(ref tg) = target_group {
                    self.available_groups.iter().position(|g| g == tg).map(|i| (i + 1) as u32).unwrap_or(0)
                } else {
                    0
                };

                if let Some(ref entry) = self.name_entry {
                    entry.set_text(&default_name);
                }

                self.update_version_list();
            }
            ModpackInstallDialogInput::SetName(name) => {
                self.name = name;
            }
            ModpackInstallDialogInput::SelectGroup(idx) => {
                self.selected_group_idx = idx;
                if idx == 0 {
                    self.target_group = None;
                } else if let Some(group) = self.available_groups.get((idx - 1) as usize) {
                    self.target_group = Some(group.clone());
                }
            }
            ModpackInstallDialogInput::SelectVersion(idx) => {
                self.selected_idx = idx;
                self.update_version_list();
            }
            ModpackInstallDialogInput::SearchChanged(text) => {
                self.search_text = text;
                self.update_version_list();
            }
            ModpackInstallDialogInput::SetStep(step) => {
                self.current_step = step;
            }
            ModpackInstallDialogInput::NextStep => {
                if self.current_step == 0 && !self.name.trim().is_empty() && !self.versions.is_empty() {
                    self.current_step = 1;
                }
            }
            ModpackInstallDialogInput::PrevStep => {
                if self.current_step == 0 {
                    root.close();
                } else {
                    self.current_step = 0;
                }
            }
            ModpackInstallDialogInput::Confirm => {
                let trimmed = self.name.trim();
                if !trimmed.is_empty() {
                    if let Some(version) = self.versions.get(self.selected_idx) {
                        sender.output(ModpackInstallDialogOutput::Install {
                            name: trimmed.to_string(),
                            version: version.clone(),
                            group: self.target_group.clone(),
                        }).ok();
                        root.close();
                    }
                }
            }
            ModpackInstallDialogInput::Close => {
                root.close();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Main Component Model & Controller
// ---------------------------------------------------------------------------
#[derive(Debug)]
pub enum DiscoverInput {
    LoadPopular,
    Search(String),
    SearchResultsReady(u64, Result<Vec<ModpackInfo>, String>),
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
    CarouselScroll(f64),
    ScreenshotScroll(f64),
    Refresh,
    OpenVersionDialog,
    OpenUrl(String),
    ShowFullDescription,
}

#[derive(Debug)]
pub enum DiscoverOutput {
    InstallModpack(String, Box<ModpackVersionInfo>, Option<String>, String), // Name, VersionInfo, TargetGroup, ProviderName
    DetailsOpened,
    DetailsClosed,
}

pub struct DiscoverView {
    search_query: String,
    search_generation: u64,
    loading: bool,
    error: Option<String>,

    popular_packs: FactoryVecDeque<ModpackCard>,
    carousel_packs: FactoryVecDeque<CarouselCard>,
    search_packs: FactoryVecDeque<ModpackCard>,
    screenshot_cards: FactoryVecDeque<ScreenshotCard>,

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
    screenshot_cache: HashMap<String, gdk::Texture>,
    color_cache: HashMap<String, (u8, u8, u8)>,
    carousel_css_provider: gtk::CssProvider,

    version_dialog: Controller<ModpackVersionDialog>,
    description_dialog: Controller<DescriptionDialog>,
    install_dialog: Controller<ModpackInstallDialog>,
}

impl DiscoverView {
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
            .chain(self.popular_packs.iter().map(|card| &card.info))
            .chain(self.search_packs.iter().map(|card| &card.info))
            .find(|info| info.slug == slug)
            .and_then(|info| info.author.clone())
    }

    fn update_active_carousel_color(&self) {
        let mut r = 40;
        let mut g = 40;
        let mut b = 40;
        let mut has_color = false;

        let carousel = self.carousel_packs.widget();
        let page = carousel.position().round() as usize;
        if let Some(card) = self.carousel_packs.get(page) {
            if let Some(ref icon_url) = card.info.icon_url {
                if let Some(&(cr, cg, cb)) = self.color_cache.get(icon_url) {
                    r = cr;
                    g = cg;
                    b = cb;
                    has_color = true;
                }
            }
        }

        let css = if has_color {
            format!(
                ".featured-carousel-container {{ background-color: rgba({}, {}, {}, 0.15); border: none; }}",
                r, g, b
            )
        } else {
            ".featured-carousel-container { background-color: var(--card-bg-color); border: none; }".to_string()
        };
        self.carousel_css_provider.load_from_string(&css);
    }
}

#[relm4::component(pub)]
impl SimpleComponent for DiscoverView {
    type Init = ();
    type Input = DiscoverInput;
    type Output = DiscoverOutput;

    view! {
        #[name = "discover_stack"]
        gtk::Stack {
            set_vexpand: true,
            set_hexpand: true,
            set_hhomogeneous: false,
            set_vhomogeneous: false,
            set_transition_type: gtk::StackTransitionType::SlideLeftRight,
            set_transition_duration: 300,

            // ── Page 1: Browse View ──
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
                        set_margin_all: 24,



                        // Loading spinner
                        gtk::Spinner {
                            #[watch]
                            set_visible: model.loading,
                            set_spinning: true,
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_width_request: 32,
                            set_height_request: 32,
                            set_margin_all: 24,
                        },

                        // Error page
                        adw::StatusPage {
                            #[watch]
                            set_visible: model.error.is_some() && !model.loading,
                            #[watch]
                            set_title: model.error.as_deref().unwrap_or("Error"),
                            set_description: Some("Could not fetch modpacks. Please check your internet connection and try again."),
                            set_icon_name: Some("network-offline-symbolic"),
                        },

                        // Empty results page
                        adw::StatusPage {
                            #[watch]
                            set_visible: !model.loading && model.error.is_none() && !model.search_query.is_empty() && model.search_packs.is_empty(),
                            set_title: "No Modpacks Found",
                            set_description: Some("Try refining your search terms."),
                            set_icon_name: Some("system-search-symbolic"),
                        },

                        // Layout 1: Featured Carousel + Popular Grid (When query is empty)
                        gtk::Box {
                            #[watch]
                            set_visible: !model.loading && model.error.is_none() && model.search_query.is_empty(),
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 16,
                            set_hexpand: true,

                            gtk::Label {
                                set_label: "Featured Modpacks",
                                set_css_classes: &["title-2"],
                                set_halign: gtk::Align::Start,
                            },

                            // Featured carousel with arrow button overlay navigation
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
                                        set_margin_start: 8,
                                        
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
                                        set_margin_end: 8,
                                        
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
                                    }
                                },
                            },

                            gtk::Box {
                                set_orientation: gtk::Orientation::Horizontal,
                                set_halign: gtk::Align::Center,
                                set_margin_top: 8,
                                set_margin_bottom: 8,

                                adw::CarouselIndicatorDots {
                                    set_carousel: Some(featured_carousel),
                                    #[watch]
                                    set_visible: featured_carousel.n_pages() > 1,
                                },

                                gtk::Box {
                                    set_css_classes: &["single-carousel-dot"],
                                    #[watch]
                                    set_visible: featured_carousel.n_pages() == 1,
                                }
                            },

                            gtk::Label {
                                set_label: "Popular Modpacks",
                                set_css_classes: &["title-2"],
                                set_halign: gtk::Align::Start,
                                set_margin_top: 12,
                            },

                            #[local_ref]
                            popular_grid -> gtk::FlowBox {
                                set_valign: gtk::Align::Start,
                                set_hexpand: true,
                                set_homogeneous: true,
                                set_max_children_per_line: 3,
                                set_min_children_per_line: 1,
                                set_selection_mode: gtk::SelectionMode::None,
                                set_column_spacing: 24,
                                set_row_spacing: 24,
                                add_css_class: "overview-grid",
                            }
                        },

                        // Layout 2: Search results grid (When query is NOT empty)
                        gtk::Box {
                            #[watch]
                            set_visible: !model.loading && model.error.is_none() && !model.search_query.is_empty() && !model.search_packs.is_empty(),
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            set_hexpand: true,

                            gtk::Label {
                                set_label: "Search Results",
                                set_css_classes: &["title-2"],
                                set_halign: gtk::Align::Start,
                            },

                            #[local_ref]
                            search_grid -> gtk::FlowBox {
                                set_valign: gtk::Align::Start,
                                set_hexpand: true,
                                set_homogeneous: true,
                                set_max_children_per_line: 3,
                                set_min_children_per_line: 1,
                                set_selection_mode: gtk::SelectionMode::None,
                                set_column_spacing: 24,
                                set_row_spacing: 24,
                                add_css_class: "overview-grid",
                            }
                        }
                    }
                }
            },

            // ── Page 2: Details View (Full Width Stack) ──
            add_named[Some("details")] = &gtk::ScrolledWindow {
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

                        // Loading spinner for details
                        gtk::Spinner {
                            #[watch]
                            set_visible: model.loading_details,
                            set_spinning: true,
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_margin_all: 24,
                        },

                        // Details container
                        gtk::Box {
                            #[watch]
                            set_visible: !model.loading_details && model.selected_details.is_some(),
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 16,

                            // Header: Icon + Title + Author Subtitle + Install Icon Button (matching Mod Browser)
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

                            // Stats badges row (matching Mod Browser)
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
                                    set_label: &format!("{} likes", format_downloads(model.selected_details.as_ref().map(|d| d.info.follows).unwrap_or(0))),
                                    set_css_classes: &["pill-badge"],
                                },
                            },

                            // Screenshot Gallery Carousel (nested, wrapped in a tight adw::Clamp)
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





                            // License footer (centered)
                            gtk::Label {
                                #[watch]
                                set_label: &{
                                    model.selected_details.as_ref()
                                        .and_then(|d| d.license_name.clone())
                                        .map(|l| format!("Licensed under {}", l))
                                        .unwrap_or_default()
                                },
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
            #[watch]
            set_visible_child_name: if model.show_details { "details" } else { "browse" },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let popular_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let carousel_packs = FactoryVecDeque::builder()
            .launch(adw::Carousel::new())
            .forward(sender.input_sender(), |output| match output {
                CarouselCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let search_packs = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::new())
            .forward(sender.input_sender(), |output| match output {
                ModpackCardOutput::Clicked(slug) => DiscoverInput::LoadDetails(slug),
            });

        let screenshot_cards = FactoryVecDeque::builder()
            .launch(adw::Carousel::new())
            .forward(sender.input_sender(), |_| DiscoverInput::CloseDetails); // Dummy forward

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
                ModpackInstallDialogOutput::Install { name, version, group } => {
                    DiscoverInput::PerformInstallWithNameGroup(name, Box::new(version), group)
                }
            });

        let model = DiscoverView {
            search_query: String::new(),
            search_generation: 0,
            loading: false,
            error: None,

            popular_packs,
            carousel_packs,
            search_packs,
            screenshot_cards,

            show_details: false,
            selected_details: None,
            pending_author: None,
            loading_details: false,
            available_versions: Vec::new(),
            selected_version_idx: 0,
            current_folder: None,
            available_groups: Vec::new(),

            icon_cache: HashMap::new(),
            screenshot_cache: HashMap::new(),
            color_cache: HashMap::new(),
            carousel_css_provider: gtk::CssProvider::new(),

            version_dialog,
            description_dialog,
            install_dialog,
        };

        let popular_grid = model.popular_packs.widget();
        let featured_carousel = model.carousel_packs.widget();
        let search_grid = model.search_packs.widget();
        let screenshot_carousel = model.screenshot_cards.widget();

        let widgets = view_output!();
        #[allow(deprecated)]
        widgets.carousel_container.style_context().add_provider(
            &model.carousel_css_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        // Trigger loading of popular modpacks on startup
        sender.input(DiscoverInput::LoadPopular);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            DiscoverInput::LoadPopular => {
                self.search_generation = self.search_generation.wrapping_add(1);
                let gen = self.search_generation;
                self.loading = true;
                self.error = None;
                let sender_clone = sender.input_sender().clone();
                crate::backend::core::tasks::spawn_io(move || {
                    let source = ModrinthSource;
                    let result = source.get_popular(25, 0);
                    sender_clone.send(DiscoverInput::SearchResultsReady(gen, result)).ok();
                });
            }
            DiscoverInput::Search(query) => {
                self.search_generation = self.search_generation.wrapping_add(1);
                let gen = self.search_generation;
                self.search_query = query.trim().to_string();
                self.loading = true;
                self.error = None;
                
                let query_clone = self.search_query.clone();
                let sender_clone = sender.input_sender().clone();
                crate::backend::core::tasks::spawn_io(move || {
                    let source = ModrinthSource;
                    let result = source.search(&query_clone, 25, 0, None, None);
                    sender_clone.send(DiscoverInput::SearchResultsReady(gen, result)).ok();
                });
            }
            DiscoverInput::SearchResultsReady(gen, result) => {
                if gen != self.search_generation {
                    return;
                }
                self.loading = false;
                match result {
                    Ok(packs) => {
                        self.error = None;
                        if self.search_query.is_empty() {
                            // Populate carousel with the first 5, popular_packs with the rest
                            let mut carousel_guard = self.carousel_packs.guard();
                            let mut popular_guard = self.popular_packs.guard();
                            carousel_guard.clear();
                            popular_guard.clear();

                            for (idx, pack) in packs.into_iter().enumerate() {
                                let icon_tex = pack.icon_url.as_ref().and_then(|url| self.icon_cache.get(url)).cloned();
                                if idx < 5 {
                                    carousel_guard.push_back((pack.clone(), icon_tex.clone()));
                                } else {
                                    popular_guard.push_back((pack.clone(), icon_tex.clone()));
                                }

                                // Load icon if not cached
                                if let Some(ref icon_url) = pack.icon_url {
                                    if !self.icon_cache.contains_key(icon_url) {
                                        fetch_icon(icon_url.clone(), sender.input_sender().clone());
                                    }
                                }
                            }
                        } else {
                            // Search results grid
                            let mut search_guard = self.search_packs.guard();
                            search_guard.clear();

                            for pack in packs {
                                let icon_tex = pack.icon_url.as_ref().and_then(|url| self.icon_cache.get(url)).cloned();
                                search_guard.push_back((pack.clone(), icon_tex.clone()));

                                // Load icon if not cached
                                if let Some(ref icon_url) = pack.icon_url {
                                    if !self.icon_cache.contains_key(icon_url) {
                                        fetch_icon(icon_url.clone(), sender.input_sender().clone());
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        self.error = Some(e);
                    }
                }
            }
            DiscoverInput::LoadDetails(slug) => {
                self.pending_author = self.find_known_author(&slug);
                self.show_details = true;
                self.loading_details = true;
                self.selected_details = None;
                
                // Clear screenshot carousel
                self.screenshot_cards.guard().clear();

                // Notify parent component that details panel has opened
                sender.output(DiscoverOutput::DetailsOpened).ok();

                let slug_clone = slug.clone();
                let sender_clone = sender.input_sender().clone();
                crate::backend::core::tasks::spawn_io(move || {
                    let source = ModrinthSource;
                    let details_res = source.get_details(&slug_clone);
                    sender_clone.send(DiscoverInput::DetailsReady(Box::new(details_res))).ok();

                    let versions_res = source.get_versions(&slug_clone);
                    sender_clone.send(DiscoverInput::VersionsReady(versions_res)).ok();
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

                        // Load screenshots
                        let mut guard = self.screenshot_cards.guard();
                        for url in &details.screenshots {
                            if let Some(tex) = self.screenshot_cache.get(url) {
                                guard.push_back(tex.clone());
                            } else {
                                fetch_screenshot(url.clone(), sender.input_sender().clone());
                            }
                        }

                        // Load details icon if not in cache
                        if let Some(ref icon_url) = details.info.icon_url {
                            if !self.icon_cache.contains_key(icon_url) {
                                fetch_icon(icon_url.clone(), sender.input_sender().clone());
                            }
                        }

                        self.selected_details = Some(details);
                    }
                    Err(e) => {
                        self.pending_author = None;
                        self.error = Some(e);
                        self.show_details = false;
                        sender.output(DiscoverOutput::DetailsClosed).ok();
                    }
                }
            }
            DiscoverInput::VersionsReady(result) => {
                match result {
                    Ok(versions) => {
                        self.available_versions = versions;
                        self.selected_version_idx = 0;
                    }
                    Err(e) => {
                        eprintln!("[discover] Failed to load versions: {}", e);
                    }
                }
            }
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

                // Update popular packs
                let mut popular_guard = self.popular_packs.guard();
                for i in 0..popular_guard.len() {
                    if let Some(row) = popular_guard.get_mut(i) {
                        if row.info.icon_url.as_ref() == Some(&url) {
                            row.icon = Some(texture.clone());
                            popular_guard.send(i, ());
                        }
                    }
                }

                // Update carousel packs
                let mut carousel_guard = self.carousel_packs.guard();
                for i in 0..carousel_guard.len() {
                    if let Some(row) = carousel_guard.get_mut(i) {
                        if row.info.icon_url.as_ref() == Some(&url) {
                            row.icon = Some(texture.clone());
                            carousel_guard.send(i, ());
                        }
                    }
                }

                // Update search packs
                let mut search_guard = self.search_packs.guard();
                for i in 0..search_guard.len() {
                    if let Some(row) = search_guard.get_mut(i) {
                        if row.info.icon_url.as_ref() == Some(&url) {
                            row.icon = Some(texture.clone());
                            search_guard.send(i, ());
                        }
                    }
                }
                drop(popular_guard);
                drop(carousel_guard);
                drop(search_guard);
                #[allow(deprecated)]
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
                
                // If this screenshot is part of the currently selected details, append to the carousel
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
                sender.output(DiscoverOutput::DetailsClosed).ok();
            }
            DiscoverInput::InstallClicked => {
                if !self.available_versions.is_empty() {
                    let default_name = self.selected_details.as_ref()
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
                sender.output(DiscoverOutput::InstallModpack(
                    name,
                    version,
                    group,
                    "Modrinth".to_string()
                )).ok();
                
                self.show_details = false;
                sender.output(DiscoverOutput::DetailsClosed).ok();
            }
            DiscoverInput::UpdateGroups { current_folder, available_groups } => {
                self.current_folder = current_folder;
                self.available_groups = available_groups;
            }
            DiscoverInput::CarouselScroll(_pos) => {
                self.update_active_carousel_color();
            }
            DiscoverInput::ScreenshotScroll(_pos) => {
                // Just triggers update/re-evaluation of watches
            }
            DiscoverInput::Refresh => {
                crate::backend::instance::modpack::clear_caches();
                if self.show_details {
                    if let Some(ref details) = self.selected_details {
                        sender.input(DiscoverInput::LoadDetails(details.info.slug.clone()));
                    }
                } else if self.search_query.is_empty() {
                    sender.input(DiscoverInput::LoadPopular);
                } else {
                    sender.input(DiscoverInput::Search(self.search_query.clone()));
                }
            }
            DiscoverInput::OpenVersionDialog => {
                self.version_dialog.emit(VersionDialogInput::Show(self.available_versions.clone(), self.selected_version_idx));
                let parent = relm4::main_application().active_window();
                self.version_dialog.widget().present(parent.as_ref());
            }
            DiscoverInput::OpenUrl(url) => {
                crate::frontend::utils::open_url(&url);
            }
            DiscoverInput::ShowFullDescription => {
                if let Some(ref details) = self.selected_details {
                    let body = details.body.clone().unwrap_or_else(|| details.info.description.clone());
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

// Background network helpers for images (uses cached & coalesced image fetcher)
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
