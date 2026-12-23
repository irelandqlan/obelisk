use crate::backend::instance::modpack::ModpackVersionInfo;
use crate::frontend::utils::format::escape_pango as escape;
use adw::prelude::*;
use relm4::factory::FactoryVecDeque;
use relm4::prelude::*;

// ---------------------------------------------------------------------------
// Version Select Row Factory Component (for dialog version list)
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
// Modpack Version Dialog Component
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
// Modpack Install Dialog Component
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
    NextStep,
    PrevStep,
    Confirm,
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

                    gtk::Button {
                        #[watch]
                        set_label: if model.current_step == 0 { "Cancel" } else { "Back" },
                        set_css_classes: &["pill"],
                        connect_clicked[sender] => move |_| {
                            sender.input(ModpackInstallDialogInput::PrevStep);
                        }
                    },

                    gtk::Box { set_hexpand: true },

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
            ModpackInstallDialogInput::Show {
                default_name,
                versions,
                selected_idx,
                target_group,
                available_groups,
            } => {
                self.name = default_name.clone();
                self.versions = versions;
                self.selected_idx = selected_idx;
                self.target_group = target_group.clone();
                self.available_groups = available_groups;
                self.current_step = 0;
                self.search_text.clear();

                let items: Vec<String> = std::iter::once("None (No Group)".to_string())
                    .chain(self.available_groups.iter().cloned())
                    .collect();
                let str_refs: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
                self.group_model
                    .splice(0, self.group_model.n_items(), &str_refs);

                self.selected_group_idx = if let Some(ref tg) = target_group {
                    self.available_groups
                        .iter()
                        .position(|g| g == tg)
                        .map(|i| (i + 1) as u32)
                        .unwrap_or(0)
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
            ModpackInstallDialogInput::NextStep => {
                if self.current_step == 0 && !self.name.trim().is_empty() && !self.versions.is_empty()
                {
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
                        sender
                            .output(ModpackInstallDialogOutput::Install {
                                name: trimmed.to_string(),
                                version: version.clone(),
                                group: self.target_group.clone(),
                            })
                            .ok();
                        root.close();
                    }
                }
            }
        }
    }
}
