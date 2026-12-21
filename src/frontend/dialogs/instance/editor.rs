#![allow(unused_assignments)]
use adw::prelude::*;
use gtk::gdk;
use relm4::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ModUpdateInfo {
    pub filename: String,
    pub new_version: String,
    pub new_filename: String,
    pub version_id: String,
    pub project_id: String,
}

#[derive(Debug, Clone)]
pub struct EditorItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub filename: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub sources: Option<String>,
    pub icon_path: Option<String>,
    pub is_checked: bool,
    pub size: Option<String>,
    pub seed: Option<String>,
    pub last_played: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub enum EditorType {
    Mods,
    Components,
    ResourcePacks,
    ShaderPacks,
    Worlds,
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum EditorInput {
    Open(EditorType, String, Vec<EditorItem>),
    Close,

    // Selection
    SelectionChanged,
    SelectAll,
    DeselectAll,

    // Actions
    RemoveSelected,
    RemoveRequest(Option<usize>),
    OpenFolder,
    BrowseModrinth,
    AddItemsRequest,
    AddItems(Vec<PathBuf>),
    ConfirmRemove(Vec<String>),

    // Search
    Search(String),

    // Mod Updates
    CheckUpdatesRequest,
    UpdatesAvailable(Vec<ModUpdateInfo>),
    UpdateModRequest,
    UpdateSuccess(String),
    UpdateAllRequest,
    UpdateAllSuccess(Vec<String>),

    // Keyboard
    KeyPressed(gdk::Key, gdk::ModifierType),

    // Drag & Drop
    FilesDropped(Vec<PathBuf>),

    // Status/Toasts
    UpdateItems(Vec<EditorItem>),
    ShowToast(String),
    ToggleFocusedModEnabled,
    ToggleModEnabled(usize),
    SetSelectedModsEnabled(bool),
    RenameWorldRequest(usize),
    RenameWorld(usize, String),
    MoveItemRequest(usize),
    CopyItemRequest(usize),
    SetCollapsed(bool),
    GoBack,
    MoveSelectedRequest,
    CopySelectedRequest,
    ShowContextMenu(usize, f64, f64),
    OpenUrl(String),
}

#[derive(Debug)]
pub enum EditorOutput {
    RemoveMods(Vec<String>),
    RemoveComponents(Vec<String>),
    RemoveResourcePacks(Vec<String>),
    RemoveShaderPacks(Vec<String>),
    RemoveWorlds(Vec<String>),
    AddItems(EditorType, Vec<PathBuf>),
    OpenFolder(EditorType),
    BrowseModrinth(EditorType),
    SetModsEnabled(Vec<String>, bool),
    RenameWorld(String, String), // folder, new_name
    MoveItems(EditorType, Vec<String>),
    CopyItems(EditorType, Vec<String>),
    CheckModsUpdates(Vec<EditorItem>),
    UpdateMod(String, String, String), // filename, project_id, version_id
    UpdateAllMods(Vec<(String, String, String)>), // list of (filename, project_id, version_id)
}

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

pub struct InstanceEditorDialog {
    visible: bool,
    title: String,
    editor_type: EditorType,
    items: Vec<EditorItem>,
    focused_index: Option<usize>,
    search_query: String,

    // Maps list-box visible row index → items Vec index
    visible_indices: Vec<usize>,

    // Cache loaded textures so we don't re-read from disk on every rebuild
    icon_cache: HashMap<String, gdk::Texture>,
    is_rebuilding: Rc<Cell<bool>>,
    // Widget references
    list_box: gtk::ListBox,
    sidebar_scroll: gtk::ScrolledWindow,

    // Detail panel widget refs (imperative updates)
    detail_icon: gtk::Image,
    detail_name: gtk::Label,
    detail_version_row: adw::ActionRow,
    detail_filename_row: adw::ActionRow,
    detail_homepage_row: adw::ActionRow,
    detail_size_row: adw::ActionRow,
    detail_seed_row: adw::ActionRow,
    detail_last_played_row: adw::ActionRow,
    detail_description: gtk::Label,
    detail_remove_btn: gtk::Button,
    detail_toggle_enabled_btn: gtk::Button,
    detail_banner: adw::Banner,
    detail_box: gtk::Box,
    detail_placeholder: adw::StatusPage,

    updates: HashMap<String, ModUpdateInfo>,
    context_menu: gtk::Popover,
    toast_overlay: adw::ToastOverlay,
    split_view: adw::NavigationSplitView,
    collapsed: bool,
}

impl InstanceEditorDialog {
    fn focused_item(&self) -> Option<&EditorItem> {
        self.focused_index.and_then(|i| self.items.get(i))
    }

    fn checked_count(&self) -> usize {
        self.items.iter().filter(|i| i.is_checked).count()
    }

    fn selection_status_text(&self) -> String {
        let checked_items: Vec<&EditorItem> = self.items.iter().filter(|i| i.is_checked).collect();
        let count = checked_items.len();
        if count == 0 {
            return String::new();
        }

        let label = match self.editor_type {
            EditorType::Mods => ("mod", "mods"),
            EditorType::Components => ("component", "components"),
            EditorType::ResourcePacks => ("resource pack", "resource packs"),
            EditorType::ShaderPacks => ("shader pack", "shader packs"),
            EditorType::Worlds => ("world", "worlds"),
        };

        if count == 1 {
            format!("\"{}\" selected", checked_items[0].name)
        } else {
            format!("{} {} selected", count, label.1)
        }
    }

    fn type_icon(&self) -> &'static str {
        match &self.editor_type {
            EditorType::Mods => "application-x-addon-symbolic",
            EditorType::Components => "application-x-firmware-symbolic",
            EditorType::ResourcePacks => "package-x-generic-symbolic",
            EditorType::ShaderPacks => "package-x-generic-symbolic",
            EditorType::Worlds => "globe-symbolic",
        }
    }

    /// Should we show this item given the current search query?
    fn item_matches_search(&self, item: &EditorItem) -> bool {
        if self.search_query.is_empty() {
            return true;
        }
        let q = self.search_query.to_lowercase();
        item.name.to_lowercase().contains(&q)
            || item.filename.to_lowercase().contains(&q)
            || item.id.to_lowercase().contains(&q)
    }

    /// Update the detail panel to show the currently focused item.
    fn update_detail_panel(&self) {
        if let Some(item) = self.focused_item() {

            // Icon — each setter clears the other internally in GTK4
            if let Some(icon_path) = &item.icon_path {
                if let Some(tex) = self.icon_cache.get(icon_path.as_str()) {
                    self.detail_icon.set_paintable(Some(tex));
                } else {
                    self.detail_icon.set_icon_name(Some(self.type_icon()));
                }
            } else {
                self.detail_icon.set_icon_name(Some(self.type_icon()));
            }

            self.detail_name.set_label(&item.name);

            // Version row (titled "Format" for RPs)
            if matches!(self.editor_type, EditorType::ResourcePacks) {
                self.detail_version_row.set_title("Format");
            } else {
                self.detail_version_row.set_title("Version");
            }

            if !item.version.is_empty() {
                self.detail_version_row.set_subtitle(&item.version);
                self.detail_version_row.set_visible(true);
            } else {
                self.detail_version_row.set_visible(false);
            }

            // Filename row
            if !item.filename.is_empty() {
                self.detail_filename_row.set_subtitle(&item.filename);
                self.detail_filename_row.set_visible(true);
            } else {
                self.detail_filename_row.set_visible(false);
            }

            // Homepage row
            if let Some(hp) = &item.homepage {
                self.detail_homepage_row.set_subtitle(hp);
                self.detail_homepage_row.set_visible(true);
            } else {
                self.detail_homepage_row.set_visible(false);
            }

            // Size row
            if let Some(size) = &item.size {
                self.detail_size_row.set_subtitle(size);
                self.detail_size_row.set_visible(true);
            } else {
                self.detail_size_row.set_visible(false);
            }

            // Seed row
            if let Some(seed) = &item.seed {
                self.detail_seed_row.set_subtitle(seed);
                self.detail_seed_row.set_visible(true);
            } else {
                self.detail_seed_row.set_visible(false);
            }

            // Last Played row
            if let Some(lp) = &item.last_played {
                self.detail_last_played_row.set_subtitle(lp);
                self.detail_last_played_row.set_visible(true);
            } else {
                self.detail_last_played_row.set_visible(false);
            }

            // Description
            if let Some(desc) = &item.description {
                self.detail_description.set_label(desc);
                self.detail_description.set_visible(true);
            } else {
                self.detail_description.set_visible(false);
            }

            // Buttons visibility
            let is_world = matches!(self.editor_type, EditorType::Worlds);
            let is_pack = matches!(
                self.editor_type,
                EditorType::ResourcePacks | EditorType::ShaderPacks
            );
            self.detail_remove_btn.set_visible(!is_world && !is_pack);

            if matches!(self.editor_type, EditorType::Mods) {
                self.detail_toggle_enabled_btn.set_visible(true);
                if item.enabled {
                    self.detail_toggle_enabled_btn.set_label("Disable");
                    self.detail_toggle_enabled_btn
                        .set_icon_name("list-remove-symbolic");
                } else {
                    self.detail_toggle_enabled_btn.set_label("Enable");
                    self.detail_toggle_enabled_btn
                        .set_icon_name("list-add-symbolic");
                }

                if let Some(update) = self.updates.get(&item.filename) {
                    self.detail_banner.set_title(&format!("Update to {} is available.", update.new_version));
                    self.detail_banner.set_revealed(true);
                } else {
                    self.detail_banner.set_revealed(false);
                }
            } else {
                self.detail_toggle_enabled_btn.set_visible(false);
                self.detail_banner.set_revealed(false);
            }
        } else {
            self.detail_banner.set_revealed(false);
            if self.collapsed {
                self.split_view.set_show_content(false);
            }
        }
    }



    fn toggle_mod_enabled(&mut self, idx: usize, sender: &ComponentSender<Self>) {
        if let Some(item) = self.items.get_mut(idx) {
            item.enabled = !item.enabled;
            let filename = item.filename.clone();
            let enabled = item.enabled;

            // Update row appearance in place instead of rebuilding the whole list.
            if let Some(pos) = self.visible_indices.iter().position(|&i| i == idx) {
                if let Some(row) = self.list_box.row_at_index(pos as i32) {
                    if enabled {
                        row.remove_css_class("dim-label");
                    } else {
                        row.add_css_class("dim-label");
                    }
                }
            }

            if self.focused_index == Some(idx) {
                self.update_detail_panel();
            }

            sender
                .output_sender()
                .send(EditorOutput::SetModsEnabled(vec![filename], enabled))
                .ok();
        }
    }

    // -------------------------------------------------------------------
    // Full list rebuild — only called when the list content actually changes
    // (open, search, remove, updates)
    // -------------------------------------------------------------------
    fn rebuild_list(&mut self, _sender: &relm4::ComponentSender<Self>) {
        self.is_rebuilding.set(true);
        // Pre-cache all icons before entering the loop (needs &mut self)
        for item in &self.items {
            if let Some(icon_path) = &item.icon_path {
                if !self.icon_cache.contains_key(icon_path.as_str()) {
                    if let Ok(tex) = gdk::Texture::from_filename(icon_path) {
                        self.icon_cache.insert(icon_path.clone(), tex);
                    }
                }
            }
        }

        let list_box = &self.list_box;

        // Save scroll position
        let vadj = self.sidebar_scroll.vadjustment();
        let scroll_pos = vadj.value();

        // Unparent persistent context menu to avoid warnings/crashes during destruction
        if self.context_menu.parent().is_some() {
            self.context_menu.popdown();
            self.context_menu.unparent();
        }

        // Remove all children
        while let Some(child) = list_box.first_child() {
            list_box.remove(&child);
        }

        self.visible_indices.clear();

        for (idx, item) in self.items.iter().enumerate() {
            if !self.item_matches_search(item) {
                continue;
            }

            let row = adw::ActionRow::builder()
                .title(&item.name)
                .use_markup(false)
                .activatable(false)
                .build();

            // Subtitle - only show if it's different from the title or provides new info
            if !item.version.is_empty() {
                row.set_subtitle(&item.version);
            } else if !item.filename.is_empty() && item.filename != item.name {
                row.set_subtitle(&item.filename);
            }

            // Icon prefix (from cache — no &mut self needed)
            let icon_widget = if let Some(icon_path) = &item.icon_path {
                if let Some(tex) = self.icon_cache.get(icon_path.as_str()) {
                    let img = gtk::Image::from_paintable(Some(tex));
                    img.set_pixel_size(32);
                    img
                } else {
                    let img = gtk::Image::from_icon_name(self.type_icon());
                    img.set_pixel_size(24);
                    img
                }
            } else {
                let img = gtk::Image::from_icon_name(self.type_icon());
                img.set_pixel_size(24);
                img
            };
            row.add_prefix(&icon_widget);

            if !item.enabled {
                row.add_css_class("dim-label");
            }

            if let Some(update) = self.updates.get(&item.filename) {
                let badge = gtk::Label::builder()
                    .label("●")
                    .valign(gtk::Align::Center)
                    .tooltip_text(format!("Update Available: {}", update.new_version))
                    .build();
                badge.add_css_class("success");
                badge.add_css_class("title-3");
                row.add_suffix(&badge);
            }

            list_box.append(&row);
            self.visible_indices.push(idx);
        }

        // Restore selection natively in GTK ListBox
        for (pos, &item_idx) in self.visible_indices.iter().enumerate() {
            if self.items.get(item_idx).is_some_and(|i| i.is_checked) {
                if let Some(row) = list_box.row_at_index(pos as i32) {
                    list_box.select_row(Some(&row));
                }
            }
        }
        if let Some(focused) = self.focused_index {
            if let Some(pos) = self.visible_indices.iter().position(|&i| i == focused) {
                if let Some(row) = list_box.row_at_index(pos as i32) {
                    if !row.is_selected() {
                        list_box.select_row(Some(&row));
                    }
                }
            }
        }

        // Restore scroll position
        gtk::glib::idle_add_local_once(move || {
            vadj.set_value(scroll_pos);
        });

        // Update detail panel
        self.update_detail_panel();
        self.is_rebuilding.set(false);
    }
}

// ---------------------------------------------------------------------------
// Component
// ---------------------------------------------------------------------------

#[relm4::component(pub)]
impl SimpleComponent for InstanceEditorDialog {
    type Init = ();
    type Input = EditorInput;
    type Output = EditorOutput;

    view! {
        adw::Dialog {
            #[watch]
            set_title: &model.title,
            set_content_width: 850,
            set_content_height: 550,
            set_width_request: 360,
            set_height_request: 320,
            set_can_close: true,

            #[name = "toast_overlay"]
            #[wrap(Some)]
            set_child = &adw::ToastOverlay {
                adw::ToolbarView {
                    #[wrap(Some)]
                    #[name = "split_view"]
                    set_content = &adw::NavigationSplitView {
                        set_vexpand: true,
                        set_min_sidebar_width: 280.0,
                        set_max_sidebar_width: 400.0,
                            connect_collapsed_notify[sender] => move |split| {
                                sender.input(EditorInput::SetCollapsed(split.is_collapsed()));
                            },

                        // Sidebar: item list (page 1 when collapsed)
                        #[wrap(Some)]
                        set_sidebar = &adw::NavigationPage {
                            set_title: "Items",

                            #[wrap(Some)]
                            set_child = &adw::ToolbarView {
                                add_top_bar = &adw::HeaderBar {
                                    #[wrap(Some)]
                                    set_title_widget = &adw::WindowTitle {
                                        #[watch]
                                        set_title: &model.title,
                                        #[watch]
                                        set_subtitle: &{
                                            let count = model.items.len();
                                            let label = match model.editor_type {
                                                EditorType::Mods => "mod",
                                                EditorType::Components => "component",
                                                EditorType::ResourcePacks => "resource pack",
                                                EditorType::ShaderPacks => "shader pack",
                                                EditorType::Worlds => "world",
                                            };
                                            if count == 1 { format!("1 {}", label) } else { format!("{} {}s", count, label) }
                                        },
                                    },

                                    // Actions on the right
                                    pack_end = &gtk::MenuButton {
                                        set_icon_name: "open-menu-symbolic",
                                        set_tooltip_text: Some("Options"),
                                        #[wrap(Some)]
                                        set_popover: options_popover = &gtk::Popover {
                                            set_autohide: true,
                                            set_has_arrow: true,
                                            #[wrap(Some)]
                                            set_child = &gtk::Box {
                                                set_orientation: gtk::Orientation::Vertical,
                                                set_css_classes: &["menu-box"],
                                                set_width_request: 180,

                                                gtk::Button {
                                                    set_has_frame: false,
                                                    set_css_classes: &["flat", "menu-btn"],
                                                    #[watch]
                                                    set_visible: !matches!(model.editor_type, EditorType::Components),
                                                    #[wrap(Some)]
                                                    set_child = &gtk::Label {
                                                        set_label: "Add...",
                                                        set_hexpand: true,
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                    connect_clicked[sender, options_popover] => move |_| {
                                                        options_popover.popdown();
                                                        sender.input(EditorInput::AddItemsRequest);
                                                    },
                                                },

                                                gtk::Button {
                                                    set_has_frame: false,
                                                    set_css_classes: &["flat", "menu-btn"],
                                                    #[watch]
                                                    set_visible: !matches!(model.editor_type, EditorType::Components),
                                                    #[wrap(Some)]
                                                    set_child = &gtk::Label {
                                                        set_label: "Open Folder",
                                                        set_hexpand: true,
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                    connect_clicked[sender, options_popover] => move |_| {
                                                        options_popover.popdown();
                                                        sender.input(EditorInput::OpenFolder);
                                                    },
                                                },

                                                gtk::Separator {
                                                    #[watch]
                                                    set_visible: matches!(model.editor_type, EditorType::Mods),
                                                    set_margin_top: 4,
                                                    set_margin_bottom: 4,
                                                },

                                                gtk::Button {
                                                    set_has_frame: false,
                                                    set_css_classes: &["flat", "menu-btn"],
                                                    #[watch]
                                                    set_visible: matches!(model.editor_type, EditorType::Mods),
                                                    #[wrap(Some)]
                                                    set_child = &gtk::Label {
                                                        set_label: "Check for Updates",
                                                        set_hexpand: true,
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                    connect_clicked[sender, options_popover] => move |_| {
                                                        options_popover.popdown();
                                                        sender.input(EditorInput::CheckUpdatesRequest);
                                                    },
                                                },

                                                gtk::Button {
                                                    set_has_frame: false,
                                                    set_css_classes: &["flat", "menu-btn"],
                                                    #[watch]
                                                    set_visible: matches!(model.editor_type, EditorType::Mods),
                                                    #[watch]
                                                    set_sensitive: !model.updates.is_empty(),
                                                    #[wrap(Some)]
                                                    set_child = &gtk::Label {
                                                        set_label: "Update All",
                                                        set_hexpand: true,
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                    connect_clicked[sender, options_popover] => move |_| {
                                                        options_popover.popdown();
                                                        sender.input(EditorInput::UpdateAllRequest);
                                                    },
                                                },
                                            },
                                        },
                                    },
                                },

                                #[wrap(Some)]
                                set_content = &gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,

                                    // Search Bar
                                    gtk::SearchEntry {
                                        set_margin_all: 8,
                                        set_placeholder_text: Some("Search items..."),
                                        connect_search_changed[sender] => move |entry| {
                                            sender.input(EditorInput::Search(entry.text().to_string()));
                                        },
                                    },

                                    gtk::ScrolledWindow {
                                        #[watch]
                                        set_visible: model.items.is_empty(),
                                        set_vexpand: true,
                                        set_hscrollbar_policy: gtk::PolicyType::Never,
                                        set_vscrollbar_policy: gtk::PolicyType::Automatic,

                                        adw::StatusPage {
                                            set_vexpand: true,
                                            #[watch]
                                            set_icon_name: Some(model.type_icon()),
                                            #[watch]
                                            set_title: match model.editor_type {
                                                EditorType::Mods => "No Mods",
                                                EditorType::Components => "No Components",
                                                EditorType::ResourcePacks => "No Resource Packs",
                                                EditorType::ShaderPacks => "No Shader Packs",
                                                EditorType::Worlds => "No Worlds",
                                            },
                                            #[watch]
                                            set_description: Some(match model.editor_type {
                                                EditorType::Mods => "Drag and drop .jar mod files here or click + to add.",
                                                EditorType::ResourcePacks => "Drag and drop .zip resource packs here or click + to add.",
                                                EditorType::ShaderPacks => "Drag and drop .zip shader packs here or click + to add.",
                                                EditorType::Worlds => "Drag and drop world folders or archives here or click + to add.",
                                                EditorType::Components => "This instance has no extra components.",
                                            }),
                                        },
                                    },

                                    gtk::Overlay {
                                        set_vexpand: true,
                                        #[watch]
                                        set_visible: !model.items.is_empty(),

                                        #[wrap(Some)]
                                        #[local_ref]
                                        set_child = sidebar_scroll_ref -> gtk::ScrolledWindow {
                                            set_vexpand: true,
                                            set_hscrollbar_policy: gtk::PolicyType::Never,

                                            #[local_ref]
                                            list_box_ref -> gtk::ListBox {
                                                set_selection_mode: gtk::SelectionMode::Multiple,
                                                set_activate_on_single_click: false,
                                                set_css_classes: &["editor-list"],
                                                set_margin_start: 6,
                                                set_margin_end: 6,
                                                set_margin_bottom: 6,
                                            }
                                        },

                                        add_overlay = &gtk::Box {
                                            set_halign: gtk::Align::End,
                                            set_valign: gtk::Align::End,
                                            set_margin_bottom: 8,
                                            set_margin_end: 8,
                                            set_css_classes: &["floating-bar"],
                                            #[watch]
                                            set_visible: model.checked_count() > 0,

                                            gtk::Label {
                                                #[watch]
                                                set_label: &model.selection_status_text(),
                                            }
                                        }
                                    },
                                },
                            },
                        },

                        // Content: detail panel (page 2 when collapsed)
                        #[wrap(Some)]
                        set_content = &adw::NavigationPage {
                            set_title: "Details",

                            #[wrap(Some)]
                            set_child = &adw::ToolbarView {
                                add_top_bar = &adw::HeaderBar {
                                    set_show_back_button: false,
                                    pack_start = &gtk::Button {
                                        set_icon_name: "go-previous-symbolic",
                                        set_tooltip_text: Some("Back"),
                                        connect_clicked => EditorInput::GoBack,
                                        #[watch]
                                        set_visible: model.focused_index.is_some(),
                                    },
                                },

                                #[wrap(Some)]
                                set_content = &gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,

                                    #[local_ref]
                                    detail_banner_ref -> adw::Banner {
                                        set_use_markup: false,
                                        set_button_label: Some("Update"),
                                        connect_button_clicked => EditorInput::UpdateModRequest,
                                    },

                                    append = &gtk::Stack {
                                        set_vexpand: true,
                                        set_transition_type: gtk::StackTransitionType::SlideLeftRight,

                                        // No-selection placeholder
                                        add_named[Some("placeholder")] = &gtk::ScrolledWindow {
                                            set_hscrollbar_policy: gtk::PolicyType::Never,
                                            set_vscrollbar_policy: gtk::PolicyType::Automatic,

                                            #[wrap(Some)]
                                            #[local_ref]
                                            set_child = detail_placeholder_ref -> adw::StatusPage {
                                                set_vexpand: true,
                                                set_icon_name: Some("find-location-symbolic"),
                                                set_title: "Select an Item",
                                                set_description: Some("Click an item to view its details."),
                                            },
                                        },

                                        // Detail view
                                        add_named[Some("details")] = &gtk::ScrolledWindow {
                                            set_hscrollbar_policy: gtk::PolicyType::Never,
                                            set_vscrollbar_policy: gtk::PolicyType::Automatic,

                                            #[wrap(Some)]
                                            #[local_ref]
                                            set_child = detail_box_ref -> gtk::Box {
                                                set_orientation: gtk::Orientation::Vertical,
                                                set_margin_all: 24,
                                                set_spacing: 16,
                                                set_vexpand: true,

                                                // Icon + title centered
                                                gtk::Box {
                                                    set_orientation: gtk::Orientation::Vertical,
                                                    set_spacing: 8,
                                                    set_halign: gtk::Align::Center,
                                                    set_margin_top: 16,

                                                    #[local_ref]
                                                    detail_icon_ref -> gtk::Image {
                                                        set_pixel_size: 64,
                                                    },

                                                    #[local_ref]
                                                    detail_name_ref -> gtk::Label {
                                                        set_css_classes: &["title-3"],
                                                        set_wrap: true,
                                                        set_wrap_mode: gtk::pango::WrapMode::WordChar,
                                                        set_justify: gtk::Justification::Center,
                                                        set_max_width_chars: 30,
                                                    },
                                                },

                                                // Info rows
                                                adw::PreferencesGroup {
                                                    #[local_ref]
                                                    detail_version_row_ref -> adw::ActionRow {
                                                        set_title: "Version",
                                                    },

                                                    #[local_ref]
                                                    detail_filename_row_ref -> adw::ActionRow {
                                                        set_title: "Filename",
                                                    },

                                                    #[local_ref]
                                                    detail_homepage_row_ref -> adw::ActionRow {
                                                        set_title: "Homepage",
                                                        set_activatable: true,
                                                        connect_activated[sender] => move |row| {
                                                            if let Some(subtitle) = row.subtitle() {
                                                                let url = subtitle.to_string();
                                                                if !url.is_empty() {
                                                                    sender.input(EditorInput::OpenUrl(url));
                                                                }
                                                            }
                                                        }
                                                    },

                                                    #[local_ref]
                                                    detail_size_row_ref -> adw::ActionRow {
                                                        set_title: "Size",
                                                    },

                                                    #[local_ref]
                                                    detail_seed_row_ref -> adw::ActionRow {
                                                        set_title: "Seed",
                                                    },

                                                    #[local_ref]
                                                    detail_last_played_row_ref -> adw::ActionRow {
                                                        set_title: "Last Played",
                                                    },
                                                },

                                                // Description
                                                gtk::ScrolledWindow {
                                                    set_hscrollbar_policy: gtk::PolicyType::Never,
                                                    set_vscrollbar_policy: gtk::PolicyType::Automatic,
                                                    set_min_content_height: 60,
                                                    set_max_content_height: 150,
                                                    set_propagate_natural_height: true,
                                                    #[watch]
                                                    set_visible: model.focused_item().and_then(|i| i.description.as_ref()).is_some(),

                                                    #[wrap(Some)]
                                                    #[local_ref]
                                                    set_child = detail_description_ref -> gtk::Label {
                                                        set_wrap: true,
                                                        set_halign: gtk::Align::Start,
                                                        set_valign: gtk::Align::Start,
                                                        set_xalign: 0.0,
                                                        set_yalign: 0.0,
                                                        set_css_classes: &["dim-label", "body"],
                                                    },
                                                },

                                                gtk::Box { set_vexpand: true },

                                                gtk::Box {
                                                    set_orientation: gtk::Orientation::Horizontal,
                                                    set_spacing: 8,
                                                    set_halign: gtk::Align::Center,
                                                    set_margin_bottom: 12,

                                                    #[local_ref]
                                                    detail_toggle_enabled_btn_ref -> gtk::Button {
                                                        set_label: "Disable",
                                                        set_icon_name: "list-remove-symbolic",
                                                        set_css_classes: &["pill"],
                                                        set_visible: false,
                                                        connect_clicked => EditorInput::ToggleFocusedModEnabled,
                                                    },

                                                    #[local_ref]
                                                    detail_remove_btn_ref -> gtk::Button {
                                                        set_label: "Remove",
                                                        set_css_classes: &["destructive-action", "pill"],
                                                        set_visible: false,
                                                        connect_clicked => EditorInput::RemoveRequest(None),
                                                    },
                                                },
                                            },
                                        },

                                        #[watch]
                                        set_visible_child_name: if model.focused_index.is_some() { "details" } else { "placeholder" },
                                    },
                                },
                            },
                        },
                    }
                }
            }
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let list_box = gtk::ListBox::new();
        let sidebar_scroll = gtk::ScrolledWindow::new();

        // Create detail panel widgets
        let detail_icon = gtk::Image::from_icon_name("image-missing-symbolic");
        detail_icon.set_pixel_size(64);
        let detail_name = gtk::Label::new(None);
        let detail_version_row = adw::ActionRow::new();
        let detail_filename_row = adw::ActionRow::new();
        let detail_homepage_row = adw::ActionRow::new();
        let detail_size_row = adw::ActionRow::new();
        let detail_seed_row = adw::ActionRow::new();
        let detail_last_played_row = adw::ActionRow::new();
        let detail_description = gtk::Label::new(None);
        let detail_remove_btn = gtk::Button::new();
        let detail_toggle_enabled_btn = gtk::Button::new();
        let detail_banner = adw::Banner::new("");
        let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 16);
        let detail_placeholder = adw::StatusPage::new();
        let context_menu = gtk::Popover::new();

        let is_rebuilding = Rc::new(Cell::new(false));
        let mut model = InstanceEditorDialog {
            visible: false,
            title: String::new(),
            editor_type: EditorType::Mods,
            items: Vec::new(),
            focused_index: None,
            search_query: String::new(),
            visible_indices: Vec::new(),
            is_rebuilding: Rc::clone(&is_rebuilding),
            icon_cache: HashMap::new(),
            list_box: list_box.clone(),
            sidebar_scroll: sidebar_scroll.clone(),
            detail_icon: detail_icon.clone(),
            detail_name: detail_name.clone(),
            detail_version_row: detail_version_row.clone(),
            detail_filename_row: detail_filename_row.clone(),
            detail_homepage_row: detail_homepage_row.clone(),
            detail_size_row: detail_size_row.clone(),
            detail_seed_row: detail_seed_row.clone(),
            detail_last_played_row: detail_last_played_row.clone(),
            detail_description: detail_description.clone(),
            detail_remove_btn: detail_remove_btn.clone(),
            detail_toggle_enabled_btn: detail_toggle_enabled_btn.clone(),
            detail_banner: detail_banner.clone(),
            detail_box: detail_box.clone(),
            detail_placeholder: detail_placeholder.clone(),
            updates: HashMap::new(),
            context_menu: context_menu.clone(),
            toast_overlay: adw::ToastOverlay::new(),
            split_view: adw::NavigationSplitView::new(),
            collapsed: false,
        };

        let list_box_ref = &model.list_box;
        let sidebar_scroll_ref = &model.sidebar_scroll;
        let detail_icon_ref = &model.detail_icon;
        let detail_name_ref = &model.detail_name;
        let detail_version_row_ref = &model.detail_version_row;
        let detail_filename_row_ref = &model.detail_filename_row;
        let detail_homepage_row_ref = &model.detail_homepage_row;
        let detail_size_row_ref = &model.detail_size_row;
        let detail_seed_row_ref = &model.detail_seed_row;
        let detail_last_played_row_ref = &model.detail_last_played_row;
        let detail_description_ref = &model.detail_description;
        let detail_remove_btn_ref = &model.detail_remove_btn;
        let detail_toggle_enabled_btn_ref = &model.detail_toggle_enabled_btn;
        let detail_banner_ref = &model.detail_banner;
        let detail_box_ref = &model.detail_box;
        let detail_placeholder_ref = &model.detail_placeholder;
        let widgets = view_output!();

        // --- Keyboard shortcut: Ctrl+A, Delete, Escape ---
        let key_controller = gtk::EventControllerKey::new();
        {
            let sender_clone = sender.input_sender().clone();
            key_controller.connect_key_pressed(move |_, keyval, _, state| {
                sender_clone
                    .send(EditorInput::KeyPressed(keyval, state))
                    .ok();
                gtk::glib::Propagation::Proceed
            });
        }
        root.add_controller(key_controller);

        // --- Drag & Drop ---
        let drop_target =
            gtk::DropTarget::new(gtk::glib::types::Type::INVALID, gdk::DragAction::COPY);
        drop_target.set_types(&[gtk::gio::File::static_type(), gdk::FileList::static_type()]);
        {
            let sender_clone = sender.input_sender().clone();
            drop_target.connect_drop(move |_, value, _x, _y| {
                let mut paths = Vec::new();
                if let Ok(file_list) = value.get::<gdk::FileList>() {
                    for file in file_list.files() {
                        if let Some(path) = file.path() {
                            paths.push(path);
                        }
                    }
                } else if let Ok(file) = value.get::<gtk::gio::File>() {
                    if let Some(path) = file.path() {
                        paths.push(path);
                    }
                }
                if !paths.is_empty() {
                    sender_clone
                        .send(EditorInput::FilesDropped(paths))
                        .ok();
                    return true;
                }
                false
            });
        }
        root.add_controller(drop_target);
        // --- Native ListBox selection changes (mouse, Shift/Ctrl, and keyboard) ---
        {
            let sender_clone = sender.input_sender().clone();
            let rebuilding_flag = Rc::clone(&is_rebuilding);
            list_box.connect_selected_rows_changed(move |_lb| {
                if !rebuilding_flag.get() {
                    sender_clone.send(EditorInput::SelectionChanged).ok();
                }
            });
        }

        // --- Single right-click controller on the ListBox (preserves multi-selection) ---
        {
            let rclick = gtk::GestureClick::builder()
                .button(3)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            let sender_clone = sender.input_sender().clone();
            let lb_clone = list_box.clone();
            let rebuilding_flag = Rc::clone(&is_rebuilding);
            rclick.connect_pressed(move |gesture, _, x, y| {
                let Some(row) = lb_clone.row_at_y(y as i32) else {
                    return;
                };
                let visible_idx = row.index();
                if visible_idx < 0 {
                    return;
                }
                if !row.is_selected() {
                    rebuilding_flag.set(true);
                    lb_clone.unselect_all();
                    lb_clone.select_row(Some(&row));
                    rebuilding_flag.set(false);
                    sender_clone.send(EditorInput::SelectionChanged).ok();
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                sender_clone
                    .send(EditorInput::ShowContextMenu(visible_idx as usize, x, y))
                    .ok();
            });
            list_box.add_controller(rclick);
        }

        model.toast_overlay = widgets.toast_overlay.clone();
        model.split_view = widgets.split_view.clone();

        let bp_condition = adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            760.0,
            adw::LengthUnit::Sp,
        );
        let bp = adw::Breakpoint::new(bp_condition);
        {
            let split = model.split_view.clone();
            bp.connect_apply(move |_| {
                split.set_collapsed(true);
            });
        }
        {
            let split = model.split_view.clone();
            bp.connect_unapply(move |_| {
                split.set_collapsed(false);
            });
        }
        root.add_breakpoint(bp);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            EditorInput::SetCollapsed(b) => {
                self.collapsed = b;
                if b {
                    self.split_view.set_show_content(self.focused_index.is_some());
                } else {
                    // When returning to wide mode, show the detail content pane
                    self.split_view.set_show_content(true);
                }
            }
            EditorInput::OpenUrl(url) => {
                crate::frontend::utils::open_url(&url);
            }
            EditorInput::GoBack => {
                self.focused_index = None;
                self.is_rebuilding.set(true);
                self.list_box.unselect_all();
                self.is_rebuilding.set(false);
                for item in &mut self.items {
                    item.is_checked = false;
                }
                self.update_detail_panel();
                if self.collapsed {
                    self.split_view.set_show_content(false);
                }
            }
            EditorInput::Open(editor_type, title, items) => {
                self.visible = true;
                self.editor_type = editor_type;
                self.title = title;
                self.items = items;
                self.focused_index = None;
                self.search_query = String::new();
                self.icon_cache.clear(); // New item set → fresh cache
                self.updates.clear();
                self.rebuild_list(&sender);
            }
            EditorInput::ToggleFocusedModEnabled => {
                if let Some(focused) = self.focused_index {
                    self.toggle_mod_enabled(focused, &sender);
                }
            }
            EditorInput::ToggleModEnabled(idx) => {
                self.toggle_mod_enabled(idx, &sender);
            }
            EditorInput::SetSelectedModsEnabled(enable) => {
                let filenames: Vec<String> = self
                    .items
                    .iter()
                    .filter(|i| i.is_checked)
                    .map(|i| i.filename.clone())
                    .collect();

                if !filenames.is_empty() {
                    sender
                        .output_sender()
                        .send(EditorOutput::SetModsEnabled(filenames, enable))
                        .ok();
                }
            }
            EditorInput::Close => {
                self.visible = false;
            }
            EditorInput::Search(query) => {
                self.search_query = query;
                self.rebuild_list(&sender);
            }

            EditorInput::UpdateItems(items) => {
                self.items = items;
                self.rebuild_list(&sender);
            }
            EditorInput::CheckUpdatesRequest => {
                sender.input(EditorInput::ShowToast("Checking for mod updates...".to_string()));
                sender
                    .output(EditorOutput::CheckModsUpdates(self.items.clone()))
                    .ok();
            }
            EditorInput::UpdatesAvailable(updates_list) => {
                self.updates = updates_list
                    .into_iter()
                    .map(|u| (u.filename.clone(), u))
                    .collect();
                self.rebuild_list(&sender);
            }
            EditorInput::UpdateModRequest => {
                if let Some(focused) = self.focused_index {
                    if let Some(item) = self.items.get(focused) {
                        if let Some(update) = self.updates.get(&item.filename) {
                            sender
                                .output(EditorOutput::UpdateMod(
                                    item.filename.clone(),
                                    update.project_id.clone(),
                                    update.version_id.clone(),
                                ))
                                .ok();
                        }
                    }
                }
            }
            EditorInput::UpdateSuccess(filename) => {
                self.updates.remove(&filename);
                self.rebuild_list(&sender);
                sender.input(EditorInput::ShowToast("Mod updated successfully!".to_string()));
            }
            EditorInput::UpdateAllRequest => {
                let updates_to_send: Vec<(String, String, String)> = self
                    .updates
                    .values()
                    .map(|u| (u.filename.clone(), u.project_id.clone(), u.version_id.clone()))
                    .collect();
                if !updates_to_send.is_empty() {
                    sender
                        .output(EditorOutput::UpdateAllMods(updates_to_send))
                        .ok();
                }
            }
            EditorInput::UpdateAllSuccess(filenames) => {
                for filename in filenames {
                    self.updates.remove(&filename);
                }
                self.rebuild_list(&sender);
                sender.input(EditorInput::ShowToast("All mods updated successfully!".to_string()));
            }
            EditorInput::ShowToast(msg) => {
                crate::frontend::toast::show_toast(&self.toast_overlay, msg);
            }

            // ---------------------------------------------------------------
            // Focus / selection: sync model directly from native ListBox state
            // ---------------------------------------------------------------
            EditorInput::SelectionChanged => {
                let selected_rows = self.list_box.selected_rows();
                for item in &mut self.items {
                    item.is_checked = false;
                }

                let mut selected_item_indices: Vec<usize> = Vec::with_capacity(selected_rows.len());
                for row in &selected_rows {
                    let pos = row.index();
                    if pos >= 0 {
                        if let Some(&item_idx) = self.visible_indices.get(pos as usize) {
                            if let Some(item) = self.items.get_mut(item_idx) {
                                item.is_checked = true;
                                selected_item_indices.push(item_idx);
                            }
                        }
                    }
                }

                let focused_row_idx = self
                    .list_box
                    .focus_child()
                    .and_downcast::<gtk::ListBoxRow>()
                    .and_then(|r| {
                        let idx = r.index();
                        (idx >= 0)
                            .then_some(idx as usize)
                            .and_then(|p| self.visible_indices.get(p).copied())
                    });

                self.focused_index = if let Some(fr) = focused_row_idx {
                    if selected_item_indices.contains(&fr) {
                        Some(fr)
                    } else {
                        selected_item_indices.last().copied()
                    }
                } else if selected_item_indices.len() == 1 {
                    selected_item_indices.first().copied()
                } else if self
                    .focused_index
                    .is_some_and(|fi| selected_item_indices.contains(&fi))
                {
                    self.focused_index
                } else {
                    selected_item_indices.last().copied()
                };

                self.update_detail_panel();

                if self.collapsed && self.focused_index.is_some() {
                    self.split_view.set_show_content(true);
                }
            }

            EditorInput::SelectAll => {
                self.list_box.select_all();
            }
            EditorInput::DeselectAll => {
                self.list_box.unselect_all();
            }
            EditorInput::RemoveRequest(index_opt) => {
                let target_idx = index_opt.or(self.focused_index);
                if let Some(idx) = target_idx {
                    if let Some(item) = self.items.get(idx) {
                        let id = item.id.clone();
                        let name = item.name.clone();
                        let window = self.list_box.root().and_downcast::<gtk::Window>();

                        let dialog = adw::AlertDialog::builder()
                            .heading("Confirm Removal")
                            .body(format!("Are you sure you want to remove '{}'?", name))
                            .build();

                        dialog.add_response("cancel", "Cancel");
                        dialog.add_response("remove", "Remove");
                        dialog.set_response_appearance(
                            "remove",
                            adw::ResponseAppearance::Destructive,
                        );
                        dialog.set_default_response(Some("cancel"));
                        dialog.set_close_response("cancel");

                        let sender_clone = sender.input_sender().clone();
                        dialog.connect_response(None, move |_d, response| {
                            if response == "remove" {
                                sender_clone
                                    .send(EditorInput::ConfirmRemove(vec![id.clone()]))
                                    .ok();
                            }
                        });
                        if let Some(w) = window {
                            dialog.present(Some(&w));
                        } else {
                            dialog.present(None::<&gtk::Widget>);
                        }
                    }
                }
            }
            EditorInput::OpenFolder => {
                sender
                    .output(EditorOutput::OpenFolder(self.editor_type.clone()))
                    .ok();
            }
            EditorInput::BrowseModrinth => {
                sender
                    .output(EditorOutput::BrowseModrinth(self.editor_type.clone()))
                    .ok();
            }
            EditorInput::RemoveSelected => {
                let ids: Vec<String> = self
                    .items
                    .iter()
                    .filter(|item| item.is_checked)
                    .map(|item| item.id.clone())
                    .collect();

                if ids.is_empty() {
                    return;
                }

                let count = ids.len();
                let window = self.list_box.root().and_downcast::<gtk::Window>();

                let dialog = adw::AlertDialog::builder()
                    .heading("Confirm Removal")
                    .body(format!(
                        "Are you sure you want to remove {} selected items?",
                        count
                    ))
                    .build();

                dialog.add_response("cancel", "Cancel");
                dialog.add_response("remove", "Remove");
                dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");

                let sender_clone = sender.input_sender().clone();
                let ids_clone = ids.clone();
                dialog.connect_response(None, move |_d, response| {
                    if response == "remove" {
                        sender_clone
                            .send(EditorInput::ConfirmRemove(ids_clone.clone()))
                            .ok();
                    }
                });
                if let Some(w) = window {
                    dialog.present(Some(&w));
                } else {
                    dialog.present(None::<&gtk::Widget>);
                }
            }
            EditorInput::ConfirmRemove(ids) => {
                let output = match &self.editor_type {
                    EditorType::Mods => EditorOutput::RemoveMods(ids.clone()),
                    EditorType::Components => EditorOutput::RemoveComponents(ids.clone()),
                    EditorType::ResourcePacks => EditorOutput::RemoveResourcePacks(ids.clone()),
                    EditorType::ShaderPacks => EditorOutput::RemoveShaderPacks(ids.clone()),
                    EditorType::Worlds => EditorOutput::RemoveWorlds(ids.clone()),
                };
                let sender_clone = sender.clone();
                gtk::glib::idle_add_local_once(move || {
                    if let Err(e) = sender_clone.output(output) {
                        eprintln!("Failed to send EditorOutput: {:?}", e);
                    }
                });

                // Clear focused state before modifying the list
                self.focused_index = None;
                self.items.retain(|item| !ids.contains(&item.id));

                self.rebuild_list(&sender);
            }
            EditorInput::AddItemsRequest => {
                let (title, label, suffixes) = match self.editor_type {
                    EditorType::Mods => ("Select Mods to Add", "Add Mods", vec!["jar"]),
                    EditorType::ResourcePacks => (
                        "Select Resource Packs to Add",
                        "Add Resource Packs",
                        vec!["zip"],
                    ),
                    EditorType::ShaderPacks => (
                        "Select Shader Packs to Add",
                        "Add Shader Packs",
                        vec!["zip"],
                    ),
                    EditorType::Worlds => ("Select Worlds to Add", "Add Worlds", vec![]),
                    _ => ("Select Items to Add", "Add", vec![]),
                };

                let dialog = gtk::FileDialog::builder()
                    .title(title)
                    .accept_label(label)
                    .modal(true)
                    .build();

                if !suffixes.is_empty() {
                    let filter = gtk::FileFilter::new();
                    for s in suffixes {
                        filter.add_suffix(s);
                    }
                    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
                    filters.append(&filter);
                    dialog.set_filters(Some(&filters));
                }

                let sender_clone = sender.input_sender().clone();
                let window = self.list_box.root().and_downcast::<gtk::Window>();

                if matches!(self.editor_type, EditorType::Worlds) {
                    dialog.select_folder(
                        window.as_ref(),
                        None::<&gtk::gio::Cancellable>,
                        move |res| {
                            if let Ok(folder) = res {
                                if let Some(path) = folder.path() {
                                    let _ = sender_clone.send(EditorInput::AddItems(vec![path]));
                                }
                            }
                        },
                    );
                } else {
                    dialog.open_multiple(
                        window.as_ref(),
                        None::<&gtk::gio::Cancellable>,
                        move |res| {
                            if let Ok(files) = res {
                                let mut paths = Vec::new();
                                for i in 0..files.n_items() {
                                    if let Some(item) = files.item(i) {
                                        if let Ok(file) = item.downcast::<gtk::gio::File>() {
                                            if let Some(path) = file.path() {
                                                paths.push(path);
                                            }
                                        }
                                    }
                                }
                                if !paths.is_empty() {
                                    let _ = sender_clone.send(EditorInput::AddItems(paths));
                                }
                            }
                        },
                    );
                }
            }
            EditorInput::AddItems(paths) => {
                sender
                    .output(EditorOutput::AddItems(self.editor_type.clone(), paths))
                    .ok();
                self.visible = false;
            }
            EditorInput::KeyPressed(key, modifiers) => {
                let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
                match key {
                    gdk::Key::a if ctrl => {
                        self.list_box.select_all();
                    }
                    gdk::Key::Delete | gdk::Key::BackSpace => {
                        if self.checked_count() > 0 {
                            sender.input(EditorInput::RemoveSelected);
                        } else if self.focused_index.is_some() {
                            sender.input(EditorInput::RemoveRequest(None));
                        }
                    }
                    gdk::Key::Escape => {
                        if self.checked_count() > 0 {
                            self.list_box.unselect_all();
                        } else {
                            self.visible = false;
                        }
                    }
                    _ => {}
                }
            }
            EditorInput::FilesDropped(paths) => {
                if !matches!(self.editor_type, EditorType::Components) {
                    sender
                        .output(EditorOutput::AddItems(self.editor_type.clone(), paths))
                        .ok();
                }
            }
            EditorInput::RenameWorldRequest(index) => {
                if let Some(item) = self.items.get(index) {
                    let current_name = item.name.clone();
                    let window = self.list_box.root().and_downcast::<gtk::Window>();
                    let dialog = adw::AlertDialog::builder()
                        .heading("Rename World")
                        .body("Enter a new display name for the world:")
                        .build();
                    dialog.add_response("cancel", "Cancel");
                    dialog.add_response("rename", "Rename");
                    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);

                    let entry = gtk::Entry::builder()
                        .text(&current_name)
                        .activates_default(true)
                        .build();
                    dialog.set_extra_child(Some(&entry));

                    let sender_clone = sender.input_sender().clone();
                    dialog.connect_response(None, move |_, response| {
                        if response == "rename" {
                            let new_name = entry.text().to_string();
                            sender_clone
                                .send(EditorInput::RenameWorld(index, new_name))
                                .ok();
                        }
                    });
                    dialog.present(window.as_ref());
                }
            }
            EditorInput::RenameWorld(index, new_name) => {
                if let Some(item) = self.items.get_mut(index) {
                    let folder = item.id.clone();
                    item.name = new_name.clone();
                    sender
                        .output_sender()
                        .send(EditorOutput::RenameWorld(folder, new_name))
                        .ok();
                    self.rebuild_list(&sender);
                }
            }
            EditorInput::MoveItemRequest(index) => {
                if let Some(item) = self.items.get(index) {
                    sender
                        .output(EditorOutput::MoveItems(
                            self.editor_type.clone(),
                            vec![item.id.clone()],
                        ))
                        .ok();
                    self.visible = false;
                }
            }
            EditorInput::CopyItemRequest(index) => {
                if let Some(item) = self.items.get(index) {
                    sender
                        .output(EditorOutput::CopyItems(
                            self.editor_type.clone(),
                            vec![item.id.clone()],
                        ))
                        .ok();
                    self.visible = false;
                }
            }
            EditorInput::MoveSelectedRequest => {
                let ids: Vec<String> = self
                    .items
                    .iter()
                    .filter(|i| i.is_checked)
                    .map(|i| i.id.clone())
                    .collect();
                if !ids.is_empty() {
                    sender
                        .output(EditorOutput::MoveItems(self.editor_type.clone(), ids))
                        .ok();
                    self.visible = false;
                }
            }
            EditorInput::CopySelectedRequest => {
                let ids: Vec<String> = self
                    .items
                    .iter()
                    .filter(|i| i.is_checked)
                    .map(|i| i.id.clone())
                    .collect();
                if !ids.is_empty() {
                    sender
                        .output(EditorOutput::CopyItems(self.editor_type.clone(), ids))
                        .ok();
                    self.visible = false;
                }
            }
            EditorInput::ShowContextMenu(visible_idx, x, y) => {
                let Some(&index) = self.visible_indices.get(visible_idx) else {
                    return;
                };
                let popover = &self.context_menu;
                if popover.parent().is_some() {
                    popover.popdown();
                    popover.unparent();
                }

                let menu = gtk::gio::Menu::new();
                let action_group = gtk::gio::SimpleActionGroup::new();
                let s_clone = sender.input_sender().clone();

                let checked_indices: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.is_checked)
                    .map(|(idx, _)| idx)
                    .collect();

                let is_mods = matches!(self.editor_type, EditorType::Mods);
                let is_components = matches!(self.editor_type, EditorType::Components);
                let is_world = matches!(self.editor_type, EditorType::Worlds);

                if checked_indices.len() > 1 {
                    // MULTI-SELECT MENU
                    let section1 = gtk::gio::Menu::new();

                    if is_mods {
                        let any_disabled = checked_indices.iter().any(|&idx| !self.items[idx].enabled);
                        let any_enabled = checked_indices.iter().any(|&idx| self.items[idx].enabled);

                        if any_disabled {
                            section1.append(Some("Enable Selected"), Some("menu.enable_selected"));
                            let s = s_clone.clone();
                            let act = gtk::gio::SimpleAction::new("enable_selected", None);
                            act.connect_activate(move |_, _| {
                                s.send(EditorInput::SetSelectedModsEnabled(true)).ok();
                            });
                            action_group.add_action(&act);
                        }
                        if any_enabled {
                            section1.append(Some("Disable Selected"), Some("menu.disable_selected"));
                            let s = s_clone.clone();
                            let act = gtk::gio::SimpleAction::new("disable_selected", None);
                            act.connect_activate(move |_, _| {
                                s.send(EditorInput::SetSelectedModsEnabled(false)).ok();
                            });
                            action_group.add_action(&act);
                        }
                    }

                    // Move submenu
                    if !is_components {
                        let move_submenu = gtk::gio::Menu::new();

                        move_submenu.append(Some("Send to…"), Some("menu.send_selected"));
                        let s = s_clone.clone();
                        let act = gtk::gio::SimpleAction::new("send_selected", None);
                        act.connect_activate(move |_, _| {
                            s.send(EditorInput::MoveSelectedRequest).ok();
                        });
                        action_group.add_action(&act);

                        move_submenu.append(Some("Copy to…"), Some("menu.copy_selected"));
                        let s = s_clone.clone();
                        let act = gtk::gio::SimpleAction::new("copy_selected", None);
                        act.connect_activate(move |_, _| {
                            s.send(EditorInput::CopySelectedRequest).ok();
                        });
                        action_group.add_action(&act);

                        section1.append_submenu(Some("Move"), &move_submenu);
                    }

                    if section1.n_items() > 0 {
                        menu.append_section(None, &section1);
                    }

                    if !is_components {
                        let section2 = gtk::gio::Menu::new();
                        let delete_item = gtk::gio::MenuItem::new(None, None);
                        use relm4::gtk::glib::prelude::ToVariant;
                        delete_item.set_attribute_value("custom", Some(&"delete-btn".to_variant()));
                        section2.append_item(&delete_item);
                        menu.append_section(None, &section2);
                    }
                } else {
                    // SINGLE-SELECT MENU
                    let section1 = gtk::gio::Menu::new();

                    if is_world {
                        section1.append(Some("Rename…"), Some("menu.rename"));
                        let s = s_clone.clone();
                        let act = gtk::gio::SimpleAction::new("rename", None);
                        act.connect_activate(move |_, _| {
                            s.send(EditorInput::RenameWorldRequest(index)).ok();
                        });
                        action_group.add_action(&act);
                    }

                    if is_mods {
                        if let Some(item) = self.items.get(index) {
                            let label = if item.enabled { "Disable" } else { "Enable" };
                            section1.append(Some(label), Some("menu.toggle_enabled"));
                            let s = s_clone.clone();
                            let act = gtk::gio::SimpleAction::new("toggle_enabled", None);
                            act.connect_activate(move |_, _| {
                                s.send(EditorInput::ToggleModEnabled(index)).ok();
                            });
                            action_group.add_action(&act);
                        }
                    }

                    // Move submenu
                    if !is_components {
                        let move_submenu = gtk::gio::Menu::new();

                        move_submenu.append(Some("Send to…"), Some("menu.send"));
                        let s = s_clone.clone();
                        let act = gtk::gio::SimpleAction::new("send", None);
                        act.connect_activate(move |_, _| {
                            s.send(EditorInput::MoveItemRequest(index)).ok();
                        });
                        action_group.add_action(&act);

                        move_submenu.append(Some("Copy to…"), Some("menu.copy"));
                        let s = s_clone.clone();
                        let act = gtk::gio::SimpleAction::new("copy", None);
                        act.connect_activate(move |_, _| {
                            s.send(EditorInput::CopyItemRequest(index)).ok();
                        });
                        action_group.add_action(&act);

                        section1.append_submenu(Some("Move"), &move_submenu);
                    }

                    if section1.n_items() > 0 {
                        menu.append_section(None, &section1);
                    }

                    if !is_components {
                        let section2 = gtk::gio::Menu::new();
                        let delete_item = gtk::gio::MenuItem::new(None, None);
                        use relm4::gtk::glib::prelude::ToVariant;
                        delete_item.set_attribute_value("custom", Some(&"delete-btn".to_variant()));
                        section2.append_item(&delete_item);
                        menu.append_section(None, &section2);
                    }
                }

                // General section (Select All)
                let section_all = gtk::gio::Menu::new();
                section_all.append(Some("Select All"), Some("menu.select_all"));
                let s = s_clone.clone();
                let act = gtk::gio::SimpleAction::new("select_all", None);
                act.connect_activate(move |_, _| {
                    s.send(EditorInput::SelectAll).ok();
                });
                action_group.add_action(&act);
                menu.append_section(None, &section_all);

                let popover_menu = gtk::PopoverMenu::from_model(Some(&menu));
                popover_menu.insert_action_group("menu", Some(&action_group));

                if !is_components {
                    let is_multi = checked_indices.len() > 1;
                    let label = if is_multi { "Remove Selected" } else { "Delete" };
                    let delete_btn =
                        crate::frontend::views::instance::helpers::build_flat_menu_button(label);
                    delete_btn.add_css_class("destructive-action");

                    let s = s_clone.clone();
                    let pop = popover_menu.clone();
                    delete_btn.connect_clicked(move |_| {
                        pop.popdown();
                        if is_multi {
                            s.send(EditorInput::RemoveSelected).ok();
                        } else {
                            s.send(EditorInput::RemoveRequest(Some(index))).ok();
                        }
                    });
                    popover_menu.add_child(&delete_btn, "delete-btn");
                }

                popover_menu.set_parent(&self.list_box);
                crate::frontend::utils::configure_and_show_popover(
                    popover_menu.upcast_ref::<gtk::Popover>(),
                    &self.list_box,
                    x,
                    y,
                );
                self.context_menu = popover_menu.upcast::<gtk::Popover>();
            }
        }
    }
}
