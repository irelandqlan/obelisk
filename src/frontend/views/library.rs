use crate::backend::instance::groups::InstanceGroups;
use crate::backend::instance::manager::Instance;
use crate::config::SortBy;
use crate::frontend::views::instance::helpers::{self, ContextMenuOutput};
use crate::frontend::app::InstanceStatus;
use crate::frontend::utils::format::format_playtime;
use adw::prelude::*;
use relm4::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;

// ─── Helpers ──────────────────────────────────────────────────────────────────

fn loader_css_class(loader: &str) -> &'static str {
    match loader {
        "Fabric" => "overview-loader-fabric",
        "Forge" => "overview-loader-forge",
        "Quilt" => "overview-loader-quilt",
        "NeoForge" => "overview-loader-neoforge",
        _ => "overview-loader-generic",
    }
}

fn attach_library_bg_context_menu(
    widget: &impl IsA<gtk::Widget>,
    in_group: bool,
    sender: &ComponentSender<OverviewGrid>,
) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(3);
    let s = sender.clone();
    let target = widget.clone().upcast::<gtk::Widget>();
    gesture.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        s.input(OverviewInput::ShowLibraryContextMenu(
            in_group,
            target.clone(),
            x,
            y,
        ));
    });
    widget.add_controller(gesture);
}

fn build_version_badge(version: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(version)
        .css_classes(vec![
            "overview-badge".to_string(),
            "overview-version-badge".to_string(),
        ])
        .build()
}

fn build_loader_badge(loader: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(loader)
        .css_classes(vec![
            "overview-badge".to_string(),
            loader_css_class(loader).to_string(),
        ])
        .build()
}

fn build_badges_box(inst: &Instance) -> gtk::Box {
    let badges = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();

    if let Some(v) = &inst.minecraft_version {
        badges.append(&build_version_badge(v));
    }
    if let Some(l) = &inst.mod_loader {
        badges.append(&build_loader_badge(l));
    }
    badges
}

#[derive(Debug)]
pub enum OverviewInput {
    /// Full rebuild (called whenever instances or groups change).
    Rebuild(Vec<Instance>, InstanceGroups, HashMap<PathBuf, InstanceStatus>),
    /// Navigate into a group.
    SwitchToGroup(String),
    /// Navigate back to root.
    GoBack,
    /// Notification that the group page was popped via NavigationView.
    PoppedGroup,
    /// A child in the flowbox was clicked.
    ChildActivated(gtk::FlowBoxChild),
    /// Responsive state change.
    SetNarrow(bool),
    /// Set layout mode.
    SetLayoutMode(LayoutMode),
    /// Set sort option.
    SetSortBy(SortBy),
    SetLoading(bool),
    ClearTextureCache(PathBuf),
    ShowLibraryContextMenu(bool, gtk::Widget, f64, f64),
}

#[derive(Debug)]
pub enum OverviewOutput {
    /// User activated an instance card.
    SelectInstance(usize),
    /// Request to rename an instance.
    RenameInstance(usize),
    /// Request to delete an instance.
    DeleteInstance(usize),
    /// Move instance into a group.
    MoveToGroupRequest(usize),
    /// Remove instance from group.
    RemoveFromGroup(usize),
    /// Create a new group.
    CreateGroup,
    /// Trigger "Add Instance" dialog.
    AddInstance(Option<String>),
    /// Trigger "Import Instance" dialog.
    ImportInstance,
    /// Rename a group.
    RenameGroup(String),
    /// Delete a group.
    DeleteGroup(String),
    /// Request to change an instance icon from file.
    ChangeIconFromFile(usize),
    /// Request to change an instance icon to default.
    ApplyDefaultIcon(usize),
    /// Request to share the instance.
    ShareInstance(usize),
    /// Notify that layout mode has changed.
    LayoutModeChanged(LayoutMode),
    /// Request to toggle between grid and list layout.
    ToggleLayout,
    /// Notify that sort order has changed.
    SortByChanged(SortBy),
    /// Request to reload all instances from disk.
    Refresh,
    /// Notify that the active group folder has changed.
    FolderChanged(Option<String>),
    /// Launch instance by index.
    LaunchInstance(usize),
    /// Kill instance by index.
    KillInstance(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    Grid,
    List,
}

// ─── Internal state ───────────────────────────────────────────────────────────

/// What the grid is currently showing.
#[derive(Debug, Clone)]
enum GridView {
    /// Top-level: groups + ungrouped instances
    Root,
    /// Filtered to a single group
    Group(String),
}

pub struct OverviewGrid {
    instances: Vec<Instance>,
    groups: InstanceGroups,
    current_view: GridView,
    root_flow_box: gtk::FlowBox,
    group_flow_box: gtk::FlowBox,
    root_scrolled: gtk::ScrolledWindow,
    group_scrolled: gtk::ScrolledWindow,
    root_page: adw::NavigationPage,
    group_page: adw::NavigationPage,
    sidebar_toggle: gtk::ToggleButton,
    layout_buttons: Vec<adw::SplitButton>,
    sort_checks: Vec<(SortBy, gtk::CheckButton)>,
    syncing_sort: std::rc::Rc<std::cell::Cell<bool>>,
    active_group_target: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    is_narrow: bool,
    layout_mode: LayoutMode,
    sort_by: SortBy,
    loading: bool,
    popovers: std::cell::RefCell<Vec<gtk::Popover>>,
    bg_popover: std::cell::RefCell<Option<gtk::Popover>>,
    texture_cache: std::cell::RefCell<HashMap<PathBuf, gtk::gdk::Texture>>,
    statuses: HashMap<PathBuf, InstanceStatus>,
}

impl OverviewGrid {
    /// Returns the sidebar toggle button in the root Library header bar.
    pub fn sidebar_toggle(&self) -> &gtk::ToggleButton {
        &self.sidebar_toggle
    }

    /// Returns the root Library navigation page for direct registration in a flat `NavigationView`.
    pub fn root_page(&self) -> &adw::NavigationPage {
        &self.root_page
    }

    /// Returns the group folder navigation page for direct registration in a flat `NavigationView`.
    pub fn group_page(&self) -> &adw::NavigationPage {
        &self.group_page
    }

    fn current_group_name(&self) -> Option<&str> {
        match &self.current_view {
            GridView::Root => None,
            GridView::Group(name) => Some(name.as_str()),
        }
    }

    fn sync_header_controls(&self) {
        let (icon_name, tooltip) = if self.layout_mode == LayoutMode::Grid {
            ("view-list-symbolic", "Switch to list view")
        } else {
            ("view-grid-symbolic", "Switch to grid view")
        };
        for btn in &self.layout_buttons {
            btn.set_icon_name(icon_name);
            btn.set_tooltip_text(Some(tooltip));
        }

        self.syncing_sort.set(true);
        for (sort, rb) in &self.sort_checks {
            if *sort == self.sort_by && !rb.is_active() {
                rb.set_active(true);
            }
        }
        self.syncing_sort.set(false);
    }
}

fn build_add_menu_button(
    sender: &ComponentSender<OverviewGrid>,
    direction: gtk::ArrowType,
    pop_position: gtk::PositionType,
    group_target: Option<std::rc::Rc<std::cell::RefCell<Option<String>>>>,
) -> gtk::MenuButton {
    let menu_btn = gtk::MenuButton::new();
    menu_btn.set_icon_name("list-add-symbolic");
    menu_btn.set_tooltip_text(Some("Add instance or group"));
    menu_btn.set_direction(direction);

    let popover = gtk::Popover::new();
    popover.set_autohide(true);
    popover.set_position(pop_position);

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    vbox.set_css_classes(&["menu-box"]);
    vbox.set_width_request(180);

    let make_row = |icon: &str, label: &str| {
        let btn = gtk::Button::new();
        btn.set_has_frame(false);
        btn.set_css_classes(&["flat", "menu-btn"]);
        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let img = gtk::Image::from_icon_name(icon);
        let lbl = gtk::Label::new(Some(label));
        lbl.set_hexpand(true);
        lbl.set_halign(gtk::Align::Start);
        hbox.append(&img);
        hbox.append(&lbl);
        btn.set_child(Some(&hbox));
        btn
    };

    let add_btn = make_row("list-add-symbolic", "Add Instance...");
    {
        let s = sender.clone();
        let p = popover.clone();
        let g = group_target.clone();
        add_btn.connect_clicked(move |_| {
            p.popdown();
            let target = g.as_ref().and_then(|c| c.borrow().clone());
            s.output(OverviewOutput::AddInstance(target)).ok();
        });
    }
    vbox.append(&add_btn);

    let import_btn = make_row("document-open-symbolic", "Import Instance...");
    {
        let s = sender.clone();
        let p = popover.clone();
        import_btn.connect_clicked(move |_| {
            p.popdown();
            s.output(OverviewOutput::ImportInstance).ok();
        });
    }
    vbox.append(&import_btn);

    let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    sep.set_margin_top(4);
    sep.set_margin_bottom(4);
    vbox.append(&sep);

    let group_btn = make_row("folder-new-symbolic", "New Group...");
    {
        let s = sender.clone();
        let p = popover.clone();
        group_btn.connect_clicked(move |_| {
            p.popdown();
            s.output(OverviewOutput::CreateGroup).ok();
        });
    }
    vbox.append(&group_btn);

    popover.set_child(Some(&vbox));
    menu_btn.set_popover(Some(&popover));
    menu_btn
}

fn build_layout_sort_button(
    sender: &ComponentSender<OverviewGrid>,
    pop_position: gtk::PositionType,
    initial_layout: LayoutMode,
    initial_sort: SortBy,
    syncing_sort: std::rc::Rc<std::cell::Cell<bool>>,
) -> (adw::SplitButton, Vec<(SortBy, gtk::CheckButton)>) {
    let split = adw::SplitButton::new();
    split.set_icon_name(if initial_layout == LayoutMode::Grid {
        "view-list-symbolic"
    } else {
        "view-grid-symbolic"
    });
    split.set_tooltip_text(Some(if initial_layout == LayoutMode::Grid {
        "Switch to list view"
    } else {
        "Switch to grid view"
    }));
    split.set_dropdown_tooltip("Sort instances");
    {
        let s = sender.clone();
        split.connect_clicked(move |_| {
            s.output(OverviewOutput::ToggleLayout).ok();
        });
    }

    let popover = gtk::Popover::new();
    popover.set_autohide(true);
    popover.set_position(pop_position);

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    vbox.set_css_classes(&["menu-box"]);
    vbox.set_width_request(180);

    let header = gtk::Label::new(Some("Sort"));
    header.set_halign(gtk::Align::Start);
    header.set_css_classes(&["menu-subtitle"]);
    header.set_margin_start(34);
    vbox.append(&header);

    let options = [
        (SortBy::Alphabetical, "Name"),
        (SortBy::LastPlayed, "Last Played"),
        (SortBy::Playtime, "Playtime"),
    ];

    let mut checks = Vec::new();
    let mut first_rb: Option<gtk::CheckButton> = None;
    for (sort_val, label) in options {
        let rb = gtk::CheckButton::with_label(label);
        rb.set_css_classes(&["flat", "menu-btn"]);
        if let Some(ref group_head) = first_rb {
            rb.set_group(Some(group_head));
        } else {
            first_rb = Some(rb.clone());
        }
        rb.set_active(sort_val == initial_sort);
        let s = sender.clone();
        let syncing = syncing_sort.clone();
        rb.connect_toggled(move |btn| {
            if btn.is_active() && !syncing.get() {
                s.output(OverviewOutput::SortByChanged(sort_val)).ok();
            }
        });
        vbox.append(&rb);
        checks.push((sort_val, rb));
    }

    popover.set_child(Some(&vbox));
    split.set_popover(Some(&popover));
    (split, checks)
}

// ─── Component ────────────────────────────────────────────────────────────────

#[relm4::component(pub)]
impl SimpleComponent for OverviewGrid {
    type Init = (LayoutMode, SortBy);
    type Input = OverviewInput;
    type Output = OverviewOutput;

    view! {
        gtk::Box {
            // ── Root Library Page (own HeaderBar; detached into app's flat library_nav_view) ──
            #[name = "root_page"]
            adw::NavigationPage {
                set_tag: Some("root"),
                set_title: "Library",
                set_css_classes: &["overview-root"],

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    #[watch]
                    set_reveal_bottom_bars: model.is_narrow,

                    add_top_bar = &adw::HeaderBar {
                        #[local_ref]
                        pack_start = sidebar_toggle_ref -> gtk::ToggleButton {
                            set_icon_name: "sidebar-show-symbolic",
                            set_tooltip_text: Some("Toggle sidebar"),
                        },

                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            set_title: "Library",
                        },

                        pack_end = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some("Reload all instances from disk"),
                            connect_clicked[sender] => move |_| {
                                sender.output(OverviewOutput::Refresh).ok();
                            },
                        },

                        #[local_ref]
                        pack_end = root_top_layout_btn_ref -> adw::SplitButton {
                            #[watch]
                            set_visible: !model.is_narrow,
                        },

                        #[local_ref]
                        pack_end = root_top_add_btn_ref -> gtk::MenuButton {
                            #[watch]
                            set_visible: !model.is_narrow,
                        },
                    },

                    #[wrap(Some)]
                    set_content = &gtk::Stack {
                        set_vexpand: true,
                        set_hexpand: true,
                        set_transition_type: gtk::StackTransitionType::None,

                        add_named[Some("loading")] = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_hexpand: true,
                            set_vexpand: true,
                            set_spacing: 16,

                            adw::Spinner {
                                set_width_request: 64,
                                set_height_request: 64,
                            },

                            gtk::Label {
                                set_label: "Refreshing instances...",
                                set_css_classes: &["dim-label"],
                            }
                        },

                        #[name = "root_scrolled"]
                        add_named[Some("content")] = &gtk::ScrolledWindow {
                            set_vexpand: true,
                            set_hexpand: true,
                            set_hscrollbar_policy: gtk::PolicyType::Never,

                            adw::Clamp {
                                set_maximum_size: 1100,
                                set_tightening_threshold: 600,

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_margin_top: 32,
                                    set_margin_bottom: 32,
                                    set_spacing: 24,

                                    #[local_ref]
                                    root_flow_box -> gtk::FlowBox {
                                        #[watch]
                                        set_css_classes: if model.layout_mode == LayoutMode::List {
                                            &["overview-grid", "overview-list-mode"]
                                        } else {
                                            &["overview-grid", "overview-grid-mode"]
                                        },
                                        set_homogeneous: false,
                                        set_activate_on_single_click: true,
                                        #[watch]
                                        set_row_spacing: match model.layout_mode {
                                            LayoutMode::List => 8,
                                            LayoutMode::Grid => 24,
                                        },
                                        #[watch]
                                        set_column_spacing: 24,
                                        set_margin_start: 32,
                                        set_margin_end: 32,
                                        set_selection_mode: gtk::SelectionMode::Single,
                                        set_can_focus: true,
                                        set_focusable: true,
                                        #[watch]
                                        set_max_children_per_line: match model.layout_mode {
                                            LayoutMode::List => 1,
                                            LayoutMode::Grid => 8,
                                        },
                                        set_min_children_per_line: 1,
                                        set_valign: gtk::Align::Start,
                                    }
                                }
                            }
                        },

                        #[name = "root_empty_page"]
                        add_named[Some("empty")] = &adw::StatusPage {
                            set_title: "No Instances Found",
                            set_description: Some("Create a new instance to get started!"),
                            set_icon_name: Some("application-x-executable-symbolic"),
                            set_vexpand: true,

                            #[wrap(Some)]
                            set_child = &gtk::Button {
                                set_label: "Create Instance",
                                set_halign: gtk::Align::Center,
                                set_css_classes: &["suggested-action", "pill"],
                                connect_clicked[sender] => move |_| {
                                    sender.output(OverviewOutput::AddInstance(None)).unwrap();
                                }
                            }
                        },

                        // Must come after add_named so children exist on first render
                        #[watch]
                        set_visible_child_name: if model.loading {
                            "loading"
                        } else if model.instances.is_empty() {
                            "empty"
                        } else {
                            "content"
                        },
                    },

                    add_bottom_bar = &gtk::ActionBar {
                        #[watch]
                        set_visible: model.is_narrow,

                        #[local_ref]
                        pack_end = root_bottom_add_btn_ref -> gtk::MenuButton {},

                        #[local_ref]
                        pack_end = root_bottom_layout_btn_ref -> adw::SplitButton {},
                    },
                },
            },

            // ── Group Folder Slide-Over Page (own HeaderBar; detached into app's flat library_nav_view) ──
            #[name = "group_page"]
            adw::NavigationPage {
                set_tag: Some("group"),
                set_css_classes: &["overview-root"],
                #[watch]
                set_title: model.current_group_name().unwrap_or("Group"),

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    #[watch]
                    set_reveal_bottom_bars: model.is_narrow,

                    add_top_bar = &adw::HeaderBar {
                        #[wrap(Some)]
                        set_title_widget = &adw::WindowTitle {
                            #[watch]
                            set_title: model.current_group_name().unwrap_or("Group"),
                            set_subtitle: "Group Folder",
                        },

                        pack_end = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some("Reload all instances from disk"),
                            connect_clicked[sender] => move |_| {
                                sender.output(OverviewOutput::Refresh).ok();
                            },
                        },

                        #[local_ref]
                        pack_end = group_top_layout_btn_ref -> adw::SplitButton {
                            #[watch]
                            set_visible: !model.is_narrow,
                        },

                        #[local_ref]
                        pack_end = group_top_add_btn_ref -> gtk::MenuButton {
                            #[watch]
                            set_visible: !model.is_narrow,
                        },
                    },

                    #[wrap(Some)]
                    set_content = &gtk::Stack {
                        set_hexpand: true,
                        set_vexpand: true,
                        set_transition_type: gtk::StackTransitionType::None,

                        #[name = "group_scrolled"]
                        add_named[Some("content")] = &gtk::ScrolledWindow {
                            set_vexpand: true,
                            set_hexpand: true,
                            set_hscrollbar_policy: gtk::PolicyType::Never,

                            adw::Clamp {
                                set_maximum_size: 1100,
                                set_tightening_threshold: 600,

                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_margin_top: 32,
                                    set_margin_bottom: 32,
                                    set_spacing: 24,

                                    #[local_ref]
                                    group_flow_box -> gtk::FlowBox {
                                        #[watch]
                                        set_css_classes: if model.layout_mode == LayoutMode::List {
                                            &["overview-grid", "overview-list-mode"]
                                        } else {
                                            &["overview-grid", "overview-grid-mode"]
                                        },
                                        set_homogeneous: false,
                                        set_activate_on_single_click: true,
                                        #[watch]
                                        set_row_spacing: match model.layout_mode {
                                            LayoutMode::List => 8,
                                            LayoutMode::Grid => 24,
                                        },
                                        #[watch]
                                        set_column_spacing: 24,
                                        set_margin_start: 32,
                                        set_margin_end: 32,
                                        set_selection_mode: gtk::SelectionMode::Single,
                                        set_can_focus: true,
                                        set_focusable: true,
                                        #[watch]
                                        set_max_children_per_line: match model.layout_mode {
                                            LayoutMode::List => 1,
                                            LayoutMode::Grid => 8,
                                        },
                                        set_min_children_per_line: 1,
                                        set_valign: gtk::Align::Start,
                                    }
                                }
                            }
                        },

                        #[name = "group_empty_page"]
                        add_named[Some("empty")] = &adw::StatusPage {
                            set_title: "Folder is Empty",
                            set_description: Some("Move instances here to organize your library!"),
                            set_icon_name: Some("folder-open-symbolic"),
                            set_vexpand: true,
                        },

                        #[watch]
                        set_visible_child_name: if model.is_current_group_empty() {
                            "empty"
                        } else {
                            "content"
                        },
                    },

                    add_bottom_bar = &gtk::ActionBar {
                        #[watch]
                        set_visible: model.is_narrow,

                        #[local_ref]
                        pack_end = group_bottom_add_btn_ref -> gtk::MenuButton {},

                        #[local_ref]
                        pack_end = group_bottom_layout_btn_ref -> adw::SplitButton {},
                    },
                },
            },
        }
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let (layout_mode, sort_by) = init;
        let root_flow_box = gtk::FlowBox::new();
        let group_flow_box = gtk::FlowBox::new();
        let sidebar_toggle = gtk::ToggleButton::new();
        let syncing_sort = std::rc::Rc::new(std::cell::Cell::new(false));
        let active_group_target = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));

        let root_top_add_btn =
            build_add_menu_button(&sender, gtk::ArrowType::Down, gtk::PositionType::Bottom, None);
        let root_bottom_add_btn =
            build_add_menu_button(&sender, gtk::ArrowType::Up, gtk::PositionType::Top, None);
        let group_top_add_btn = build_add_menu_button(
            &sender,
            gtk::ArrowType::Down,
            gtk::PositionType::Bottom,
            Some(active_group_target.clone()),
        );
        let group_bottom_add_btn = build_add_menu_button(
            &sender,
            gtk::ArrowType::Up,
            gtk::PositionType::Top,
            Some(active_group_target.clone()),
        );

        let (root_top_layout_btn, mut sort_checks) = build_layout_sort_button(
            &sender,
            gtk::PositionType::Bottom,
            layout_mode,
            sort_by,
            syncing_sort.clone(),
        );
        let (root_bottom_layout_btn, checks2) = build_layout_sort_button(
            &sender,
            gtk::PositionType::Top,
            layout_mode,
            sort_by,
            syncing_sort.clone(),
        );
        let (group_top_layout_btn, checks3) = build_layout_sort_button(
            &sender,
            gtk::PositionType::Bottom,
            layout_mode,
            sort_by,
            syncing_sort.clone(),
        );
        let (group_bottom_layout_btn, checks4) = build_layout_sort_button(
            &sender,
            gtk::PositionType::Top,
            layout_mode,
            sort_by,
            syncing_sort.clone(),
        );
        sort_checks.extend(checks2);
        sort_checks.extend(checks3);
        sort_checks.extend(checks4);

        let layout_buttons = vec![
            root_top_layout_btn.clone(),
            root_bottom_layout_btn.clone(),
            group_top_layout_btn.clone(),
            group_bottom_layout_btn.clone(),
        ];

        // Connect signal handlers for BOTH flowboxes
        {
            let s = sender.clone();
            root_flow_box.connect_child_activated(move |_, child| {
                s.input(OverviewInput::ChildActivated(child.clone()));
            });
            let s2 = sender.clone();
            group_flow_box.connect_child_activated(move |_, child| {
                s2.input(OverviewInput::ChildActivated(child.clone()));
            });
        }

        let model = OverviewGrid {
            instances: Vec::new(),
            groups: InstanceGroups::default(),
            current_view: GridView::Root,
            root_flow_box: root_flow_box.clone(),
            group_flow_box: group_flow_box.clone(),
            root_scrolled: gtk::ScrolledWindow::new(), // placeholder, set after view_output!
            group_scrolled: gtk::ScrolledWindow::new(), // placeholder, set after view_output!
            root_page: adw::NavigationPage::builder().tag("root").title("Library").child(&adw::Bin::new()).build(),
            group_page: adw::NavigationPage::builder().tag("group").title("Group").child(&adw::Bin::new()).build(),
            sidebar_toggle,
            layout_buttons,
            sort_checks,
            syncing_sort,
            active_group_target: active_group_target.clone(),
            is_narrow: false,
            layout_mode,
            sort_by,
            loading: true,
            popovers: std::cell::RefCell::new(Vec::new()),
            bg_popover: std::cell::RefCell::new(None),
            texture_cache: std::cell::RefCell::new(HashMap::new()),
            statuses: HashMap::new(),
        };

        let sidebar_toggle_ref = &model.sidebar_toggle;
        let root_top_add_btn_ref = &root_top_add_btn;
        let root_bottom_add_btn_ref = &root_bottom_add_btn;
        let group_top_add_btn_ref = &group_top_add_btn;
        let group_bottom_add_btn_ref = &group_bottom_add_btn;
        let root_top_layout_btn_ref = &root_top_layout_btn;
        let root_bottom_layout_btn_ref = &root_bottom_layout_btn;
        let group_top_layout_btn_ref = &group_top_layout_btn;
        let group_bottom_layout_btn_ref = &group_bottom_layout_btn;

        let widgets = view_output!();

        // Detach pages from the dummy container so AppModel can mount them in a single flat NavigationView
        root.remove(&widgets.root_page);
        root.remove(&widgets.group_page);

        // Store real scrolled window and page references after widget tree is built
        let mut model = model;
        model.root_scrolled = widgets.root_scrolled.clone();
        model.group_scrolled = widgets.group_scrolled.clone();
        model.root_page = widgets.root_page.clone();
        model.group_page = widgets.group_page.clone();
        let model = model;

        attach_library_bg_context_menu(&widgets.root_scrolled, false, &sender);
        attach_library_bg_context_menu(&widgets.group_scrolled, true, &sender);
        attach_library_bg_context_menu(&widgets.root_empty_page, false, &sender);
        attach_library_bg_context_menu(&widgets.group_empty_page, true, &sender);

        ComponentParts { model, widgets }
     }
 
     fn update(&mut self, msg: OverviewInput, sender: ComponentSender<Self>) {
          match msg {
              OverviewInput::ShowLibraryContextMenu(in_group, source_widget, x, y) => {
                  if let Some(prev) = self.bg_popover.borrow_mut().take() {
                      if prev.parent().is_some() {
                          prev.popdown();
                          prev.unparent();
                      }
                  }

                  let target_group = if in_group {
                      match self.current_view {
                          GridView::Group(ref gname) => Some(gname.clone()),
                          GridView::Root => None,
                      }
                  } else {
                      None
                  };

                  let s = sender.clone();
                  let popover = helpers::create_library_popover(
                      target_group,
                      move |out| {
                          match out {
                              helpers::ContextMenuOutput::AddInstance(tg) => {
                                  s.output(OverviewOutput::AddInstance(tg)).ok();
                              }
                              helpers::ContextMenuOutput::ImportInstance => {
                                  s.output(OverviewOutput::ImportInstance).ok();
                              }
                              helpers::ContextMenuOutput::CreateGroup => {
                                  s.output(OverviewOutput::CreateGroup).ok();
                              }
                              _ => {}
                          }
                      },
                      Some(&source_widget),
                  );

                  crate::frontend::utils::configure_and_show_popover(
                      &popover,
                      &source_widget,
                      x,
                      y,
                  );
                  *self.bg_popover.borrow_mut() = Some(popover);
              }
              OverviewInput::Rebuild(instances, groups, statuses) => {
                 self.instances = instances;
                 self.groups = groups;
                 self.statuses = statuses;
                 self.loading = false;
                 if let GridView::Group(ref gname) = self.current_view {
                     if !self.groups.groups.contains_key(gname.as_str()) {
                         self.current_view = GridView::Root;
                     }
                 }
                 self.rebuild_grid(&sender);
             }
            OverviewInput::SwitchToGroup(name) => {
                self.current_view = GridView::Group(name);
                self.rebuild_grid(&sender);
            }
            OverviewInput::GoBack => {
                self.current_view = GridView::Root;
                self.rebuild_grid(&sender);
            }
            OverviewInput::PoppedGroup => {
                self.current_view = GridView::Root;
                self.rebuild_grid(&sender);
            }
            OverviewInput::ChildActivated(child) => {
                let idx = child.index();
                if let GridView::Root = self.current_view {
                    let group_count = self.groups.groups.len();
                    if (idx as usize) < group_count {
                        let gname = self.groups.sorted_group_names()[idx as usize].to_string();
                        sender.input(OverviewInput::SwitchToGroup(gname));
                    } else {
                        let mut ungrouped: Vec<(usize, &Instance)> = self
                            .instances
                            .iter()
                            .enumerate()
                            .filter(|(_, inst)| {
                                let folder =
                                    inst.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                                self.groups.get_instance_group(folder).is_none()
                            })
                            .collect();
                        self.sort_instances(&mut ungrouped);

                        let ungrouped_idx = idx as usize - group_count;
                        if let Some(&(flat_idx, _)) = ungrouped.get(ungrouped_idx) {
                            sender.output(OverviewOutput::SelectInstance(flat_idx)).ok();
                        }
                    }
                } else if let GridView::Group(ref gname) = self.current_view {
                    let info = &self.groups.groups[gname];
                    let mut members: Vec<(usize, &Instance)> = self
                        .instances
                        .iter()
                        .enumerate()
                        .filter(|(_, inst)| {
                            let folder =
                                inst.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                            info.instances.contains(folder)
                        })
                        .collect();
                    self.sort_instances(&mut members);

                    if let Some(&(flat_idx, _)) = members.get(idx as usize) {
                        sender.output(OverviewOutput::SelectInstance(flat_idx)).ok();
                    }
                }
            }
            OverviewInput::SetNarrow(narrow) => {
                self.is_narrow = narrow;
                if self.layout_mode == LayoutMode::Grid && narrow {
                    self.layout_mode = LayoutMode::List;
                    self.sync_header_controls();
                    self.rebuild_grid(&sender);
                    sender
                        .output(OverviewOutput::LayoutModeChanged(LayoutMode::List))
                        .ok();
                }
            }
            OverviewInput::SetLayoutMode(mode) => {
                self.layout_mode = mode;
                self.sync_header_controls();
                self.rebuild_grid(&sender);
            }
            OverviewInput::SetSortBy(sort_by) => {
                self.sort_by = sort_by;
                self.sync_header_controls();
                self.rebuild_grid(&sender);
            }
            OverviewInput::SetLoading(loading) => {
                self.loading = loading;
            }
            OverviewInput::ClearTextureCache(path) => {
                self.texture_cache.borrow_mut().remove(&path);
            }
        }
    }
}

// ─── Grid builder ─────────────────────────────────────────────────────────────

impl OverviewGrid {
    fn is_current_group_empty(&self) -> bool {
        if let GridView::Group(ref gname) = self.current_view {
            if let Some(info) = self.groups.groups.get(gname) {
                let count = self.instances
                    .iter()
                    .filter(|inst| {
                        let folder = inst.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        info.instances.contains(folder)
                    })
                    .count();
                return count == 0;
            }
        }
        false
    }

    fn sort_instances(&self, list: &mut Vec<(usize, &Instance)>) {
        match self.sort_by {
            SortBy::Alphabetical => {
                list.sort_by_key(|a| a.1.name.to_lowercase());
            }
            SortBy::LastPlayed => {
                list.sort_by(|a, b| {
                    let a_time = a.1.last_launched.unwrap_or(0);
                    let b_time = b.1.last_launched.unwrap_or(0);
                    b_time
                        .cmp(&a_time)
                        .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
                });
            }
            SortBy::Playtime => {
                list.sort_by(|a, b| {
                    let a_play = a.1.total_time_played;
                    let b_play = b.1.total_time_played;
                    b_play
                        .cmp(&a_play)
                        .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
                });
            }
        }
    }

    fn rebuild_grid(&self, _sender: &ComponentSender<Self>) {
        for pop in self.popovers.borrow_mut().drain(..) {
            pop.unparent();
        }
        if let Some(pop) = self.bg_popover.borrow_mut().take() {
            if pop.parent().is_some() {
                pop.popdown();
                pop.unparent();
            }
        }

        match &self.current_view.clone() {
            GridView::Root => {
                *self.active_group_target.borrow_mut() = None;

                while let Some(child) = self.root_flow_box.first_child() {
                    self.root_flow_box.remove(&child);
                }
                self.build_root_view(&self.root_flow_box, _sender);
                _sender.output(OverviewOutput::FolderChanged(None)).ok();
            }
            GridView::Group(gname) => {
                *self.active_group_target.borrow_mut() = Some(gname.clone());

                while let Some(child) = self.group_flow_box.first_child() {
                    self.group_flow_box.remove(&child);
                }
                self.build_group_view(gname, &self.group_flow_box, _sender);
                _sender
                    .output(OverviewOutput::FolderChanged(Some(gname.clone())))
                    .ok();
            }
        }
    }

    fn build_root_view(&self, flow_box: &gtk::FlowBox, _sender: &ComponentSender<Self>) {
        for gname in self.groups.sorted_group_names() {
            let info = &self.groups.groups[gname];
            let count = info.instances.len();
            let card = self.build_folder_card(gname, count, _sender);
            flow_box.append(&card);
        }

        let mut ungrouped_instances: Vec<(usize, &Instance)> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, inst)| {
                let folder = inst.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                self.groups.get_instance_group(folder).is_none()
            })
            .collect();

        self.sort_instances(&mut ungrouped_instances);

        for (flat_idx, inst) in ungrouped_instances {
            let card = self.build_instance_card(flat_idx, inst, _sender);
            flow_box.append(&card);
        }
    }

    fn build_group_view(
        &self,
        gname: &str,
        flow_box: &gtk::FlowBox,
        _sender: &ComponentSender<Self>,
    ) {
        let info = match self.groups.groups.get(gname) {
            Some(i) => i,
            None => return,
        };

        let mut group_instances: Vec<(usize, &Instance)> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, inst)| {
                let folder = inst.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                info.instances.contains(folder)
            })
            .collect();

        self.sort_instances(&mut group_instances);

        for (flat_idx, inst) in group_instances {
            let card = self.build_instance_card(flat_idx, inst, _sender);
            flow_box.append(&card);
        }
    }

    fn build_folder_card(
        &self,
        name: &str,
        count: usize,
        sender: &ComponentSender<Self>,
    ) -> gtk::FlowBoxChild {
        let child = gtk::FlowBoxChild::builder()
            .css_classes(vec!["overview-card-child"])
            .focusable(true)
            .build();

        if self.layout_mode == LayoutMode::List {
            let card = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .css_classes(vec!["overview-list-card"])
                .build();

            let icon = gtk::Image::builder()
                .icon_name("folder-symbolic")
                .pixel_size(32)
                .margin_start(4)
                .build();
            card.append(&icon);

            let txt_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(2)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            let lbl = gtk::Label::builder()
                .label(name)
                .halign(gtk::Align::Start)
                .css_classes(vec!["overview-card-title"])
                .build();
            let sub = gtk::Label::builder()
                .label(format!("{} instances", count))
                .halign(gtk::Align::Start)
                .css_classes(vec!["dim-label", "caption"])
                .build();
            txt_box.append(&lbl);
            txt_box.append(&sub);
            card.append(&txt_box);

            let menu_btn = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .css_classes(vec!["flat"])
                .valign(gtk::Align::Center)
                .margin_end(8)
                .tooltip_text("Options")
                .build();
            card.append(&menu_btn);

            self.attach_group_context_menu(&child, Some(&menu_btn), name.to_string(), sender);

            child.set_child(Some(&card));
            return child;
        }

        let card_width = 180;
        let card_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();

        let icon_box = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .margin_top(20)
            .build();
        let icon = gtk::Image::builder()
            .icon_name("folder-symbolic")
            .pixel_size(64)
            .build();
        icon_box.append(&icon);
        card_content.append(&icon_box);

        let info_area = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_bottom(20)
            .build();

        let title = gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(vec!["overview-card-title"])
            .halign(gtk::Align::Center)
            .build();
        info_area.append(&title);

        let sub = gtk::Label::builder()
            .label(format!("{} instances", count))
            .css_classes(vec!["overview-card-subtitle"])
            .halign(gtk::Align::Center)
            .build();
        info_area.append(&sub);

        card_content.append(&info_area);

        let card = gtk::Overlay::builder()
            .child(&card_content)
            .css_classes(vec!["overview-card", "overview-folder-card"])
            .width_request(card_width)
            .build();

        let menu_btn = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .css_classes(vec!["flat", "circular"])
            .valign(gtk::Align::Start)
            .halign(gtk::Align::End)
            .margin_top(4)
            .margin_end(4)
            .tooltip_text("Options")
            .build();
        card.add_overlay(&menu_btn);

        self.attach_group_context_menu(&child, Some(&menu_btn), name.to_string(), sender);

        child.set_child(Some(&card));
        child
    }

    fn build_instance_card(
        &self,
        flat_idx: usize,
        inst: &Instance,
        sender: &ComponentSender<Self>,
    ) -> gtk::FlowBoxChild {
        let child = gtk::FlowBoxChild::builder()
            .css_classes(vec!["overview-card-child"])
            .focusable(true)
            .build();

        if self.layout_mode == LayoutMode::List {
            // ── Card-backed list row ─────────────────────────────────────
            let card = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .css_classes(vec!["overview-list-card"])
                .build();

            let icon = self.get_instance_icon(inst, 40);
            icon.set_margin_start(4);
            card.append(&icon);

            // Text + badges column
            let text_col = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();

            let title = gtk::Label::builder()
                .label(&inst.name)
                .halign(gtk::Align::Start)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(vec!["overview-card-title"])
                .build();
            text_col.append(&title);

            // Badges row
            let badges = build_badges_box(inst);
            badges.set_halign(gtk::Align::Start);
            text_col.append(&badges);

            card.append(&text_col);

            // Right-side playtime highlight
            if inst.total_time_played > 0 {
                let pt_label = gtk::Label::builder()
                    .label(format_playtime(inst.total_time_played))
                    .css_classes(vec!["dim-label", "caption"])
                    .valign(gtk::Align::Center)
                    .margin_end(4)
                    .build();
                card.append(&pt_label);
            }

            let menu_btn = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .css_classes(vec!["flat"])
                .valign(gtk::Align::Center)
                .margin_end(4)
                .tooltip_text("Options")
                .build();
            card.append(&menu_btn);

            let status = self.statuses.get(&inst.path).copied().unwrap_or(InstanceStatus::NotRunning);
            match status {
                InstanceStatus::NotRunning => {
                    let launch_btn = gtk::Button::builder()
                        .icon_name("media-playback-start-symbolic")
                        .css_classes(vec!["flat", "circular"])
                        .valign(gtk::Align::Center)
                        .margin_end(8)
                        .tooltip_text("Launch")
                        .build();
                    let s_clone = sender.clone();
                    launch_btn.connect_clicked(move |_| {
                        s_clone.output(OverviewOutput::LaunchInstance(flat_idx)).ok();
                    });
                    card.append(&launch_btn);
                }
                InstanceStatus::Loading => {
                    let loading_btn = gtk::Button::builder()
                        .css_classes(vec!["flat", "circular"])
                        .valign(gtk::Align::Center)
                        .margin_end(8)
                        .sensitive(false)
                        .tooltip_text("Loading…")
                        .build();
                    let spinner = adw::Spinner::builder()
                        .width_request(16)
                        .height_request(16)
                        .build();
                    loading_btn.set_child(Some(&spinner));
                    card.append(&loading_btn);
                }
                InstanceStatus::Running => {
                    let stop_btn = gtk::Button::builder()
                        .icon_name("media-playback-stop-symbolic")
                        .css_classes(vec!["flat", "circular", "destructive-action"])
                        .valign(gtk::Align::Center)
                        .margin_end(8)
                        .tooltip_text("Stop")
                        .build();
                    let s_clone = sender.clone();
                    stop_btn.connect_clicked(move |_| {
                        s_clone.output(OverviewOutput::KillInstance(flat_idx)).ok();
                    });
                    card.append(&stop_btn);
                }
            }

            self.attach_instance_context_menu(&child, Some(&menu_btn), flat_idx, inst, sender);
            child.set_child(Some(&card));
            return child;
        }

        // ── Grid Card ────────────────────────────────────────────────────────
        let card_width = 180;
        let card_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(0)
            .build();

        let icon_area = gtk::Box::builder()
            .margin_top(24)
            .margin_bottom(12)
            .halign(gtk::Align::Center)
            .build();
        let icon = self.get_instance_icon(inst, 64);
        icon_area.append(&icon);
        card_content.append(&icon_area);

        let info_area = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(16)
            .build();

        let title = gtk::Label::builder()
            .label(&inst.name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(vec!["overview-card-title"])
            .halign(gtk::Align::Center)
            .build();
        info_area.append(&title);

        // Badges row (centered)
        let badges = build_badges_box(inst);
        badges.set_halign(gtk::Align::Center);
        info_area.append(&badges);

        // Stats line
        let mut stat_parts: Vec<String> = Vec::new();
        if inst.total_time_played > 0 {
            stat_parts.push(format_playtime(inst.total_time_played));
        }
        if !inst.mods.is_empty() {
            stat_parts.push(format!("{} mods", inst.mods.len()));
        }
        if !stat_parts.is_empty() {
            let stats_label = gtk::Label::builder()
                .label(stat_parts.join(" · "))
                .css_classes(vec!["overview-card-stats"])
                .halign(gtk::Align::Center)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            info_area.append(&stats_label);
        }

        card_content.append(&info_area);

        let card = gtk::Overlay::builder()
            .child(&card_content)
            .css_classes(vec!["overview-card"])
            .width_request(card_width)
            .build();

        let menu_btn = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .css_classes(vec!["flat", "circular"])
            .valign(gtk::Align::Start)
            .halign(gtk::Align::End)
            .margin_top(4)
            .margin_end(4)
            .tooltip_text("Options")
            .build();
        card.add_overlay(&menu_btn);

        let status = self.statuses.get(&inst.path).copied().unwrap_or(InstanceStatus::NotRunning);
        match status {
            InstanceStatus::NotRunning => {
                let launch_btn = gtk::Button::builder()
                    .icon_name("media-playback-start-symbolic")
                    .css_classes(vec!["flat", "circular"])
                    .valign(gtk::Align::Start)
                    .halign(gtk::Align::Start)
                    .margin_top(4)
                    .margin_start(4)
                    .tooltip_text("Launch")
                    .build();
                let s_clone = sender.clone();
                launch_btn.connect_clicked(move |_| {
                    s_clone.output(OverviewOutput::LaunchInstance(flat_idx)).ok();
                });
                card.add_overlay(&launch_btn);
            }
            InstanceStatus::Loading => {
                let loading_btn = gtk::Button::builder()
                    .css_classes(vec!["flat", "circular"])
                    .valign(gtk::Align::Start)
                    .halign(gtk::Align::Start)
                    .margin_top(4)
                    .margin_start(4)
                    .sensitive(false)
                    .tooltip_text("Loading…")
                    .build();
                let spinner = adw::Spinner::builder()
                    .width_request(16)
                    .height_request(16)
                    .build();
                loading_btn.set_child(Some(&spinner));
                card.add_overlay(&loading_btn);
            }
            InstanceStatus::Running => {
                let stop_btn = gtk::Button::builder()
                    .icon_name("media-playback-stop-symbolic")
                    .css_classes(vec!["flat", "circular", "destructive-action"])
                    .valign(gtk::Align::Start)
                    .halign(gtk::Align::Start)
                    .margin_top(4)
                    .margin_start(4)
                    .tooltip_text("Stop")
                    .build();
                let s_clone = sender.clone();
                stop_btn.connect_clicked(move |_| {
                    s_clone.output(OverviewOutput::KillInstance(flat_idx)).ok();
                });
                card.add_overlay(&stop_btn);
            }
        }

        self.attach_instance_context_menu(&child, Some(&menu_btn), flat_idx, inst, sender);

        child.set_child(Some(&card));
        child
    }

    fn attach_instance_context_menu(
        &self,
        widget: &impl IsA<gtk::Widget>,
        menu_btn: Option<&gtk::MenuButton>,
        flat_idx: usize,
        inst: &Instance,
        sender: &ComponentSender<Self>,
    ) {
        let folder_name = inst
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let s_clone = sender.clone();

        let parent_widget = if menu_btn.is_some() {
            None
        } else {
            Some(widget.upcast_ref::<gtk::Widget>())
        };
        let popover = helpers::create_instance_popover(
            flat_idx,
            inst,
            self.groups.get_instance_group(&folder_name).is_some(),
            move |out| {
                match out {
                    ContextMenuOutput::SelectInstance(idx) => {
                        s_clone.output(OverviewOutput::SelectInstance(idx)).ok()
                    }
                    ContextMenuOutput::RenameInstance(idx) => {
                        s_clone.output(OverviewOutput::RenameInstance(idx)).ok()
                    }
                    ContextMenuOutput::DeleteInstance(idx) => {
                        s_clone.output(OverviewOutput::DeleteInstance(idx)).ok()
                    }
                    ContextMenuOutput::MoveToGroupRequest(idx) => {
                        s_clone.output(OverviewOutput::MoveToGroupRequest(idx)).ok()
                    }
                    ContextMenuOutput::RemoveFromGroup(idx) => {
                        s_clone.output(OverviewOutput::RemoveFromGroup(idx)).ok()
                    }
                    ContextMenuOutput::ChangeIconFromFile(idx) => {
                        s_clone.output(OverviewOutput::ChangeIconFromFile(idx)).ok()
                    }
                    ContextMenuOutput::ApplyDefaultIcon(idx) => {
                        s_clone.output(OverviewOutput::ApplyDefaultIcon(idx)).ok()
                    }
                    ContextMenuOutput::ShareInstance(idx) => {
                        s_clone.output(OverviewOutput::ShareInstance(idx)).ok()
                    }
                    _ => None,
                };
            },
            parent_widget,
        );

        self.wire_context_menu_popover(widget, menu_btn, popover);
    }

    fn attach_group_context_menu(
        &self,
        widget: &impl IsA<gtk::Widget>,
        menu_btn: Option<&gtk::MenuButton>,
        group_name: String,
        sender: &ComponentSender<Self>,
    ) {
        let s_clone = sender.clone();

        let parent_widget = if menu_btn.is_some() {
            None
        } else {
            Some(widget.upcast_ref::<gtk::Widget>())
        };
        let popover = helpers::create_group_popover(
            group_name,
            move |out| {
                match out {
                    ContextMenuOutput::RenameGroup(name) => {
                        s_clone.output(OverviewOutput::RenameGroup(name)).ok()
                    }
                    ContextMenuOutput::DeleteGroup(name) => {
                        s_clone.output(OverviewOutput::DeleteGroup(name)).ok()
                    }
                    _ => None,
                };
            },
            parent_widget,
        );

        self.wire_context_menu_popover(widget, menu_btn, popover);
    }

    fn wire_context_menu_popover(
        &self,
        widget: &impl IsA<gtk::Widget>,
        menu_btn: Option<&gtk::MenuButton>,
        popover: gtk::Popover,
    ) {
        if let Some(mb) = menu_btn {
            mb.set_popover(Some(&popover));
        }

        let click_gesture = gtk::GestureClick::new();
        click_gesture.set_button(3); // Right click

        let w_open = widget.clone();
        popover.connect_map(move |_| {
            w_open.add_css_class("menu-open");
        });
        let has_menu_btn = menu_btn.is_some();
        let w_closed = widget.clone();
        popover.connect_closed(move |p| {
            w_closed.remove_css_class("menu-open");
            p.set_pointing_to(None);
            if has_menu_btn {
                p.set_has_arrow(true);
                p.set_halign(gtk::Align::Fill);
                p.set_position(gtk::PositionType::Bottom);
            }
        });

        let pop = popover.clone();
        let w_ref = widget.clone();
        let mb_clone = menu_btn.cloned();
        click_gesture.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);

            if let Some(mb) = &mb_clone {
                if let Some(pt) =
                    w_ref.compute_point(mb, &gtk::graphene::Point::new(x as f32, y as f32))
                {
                    crate::frontend::utils::configure_and_show_popover(
                        &pop,
                        mb,
                        pt.x() as f64,
                        pt.y() as f64,
                    );
                }
            } else {
                let parent = w_ref.upcast_ref::<gtk::Widget>();
                crate::frontend::utils::configure_and_show_popover(&pop, parent, x, y);
            }
        });
        widget.add_controller(click_gesture);
        self.popovers.borrow_mut().push(popover);
    }
    fn get_instance_icon(&self, inst: &Instance, size: i32) -> gtk::Image {
        let mut icon_path = inst.path.join("icon.png");
        if !icon_path.exists() {
            icon_path = inst.minecraft_dir.join("icon.png");
        }

        if icon_path.exists() {
            let mut cache = self.texture_cache.borrow_mut();
            if let Some(texture) = cache.get(&icon_path) {
                return gtk::Image::builder()
                    .paintable(texture)
                    .pixel_size(size)
                    .build();
            }

            if let Ok(texture) = gtk::gdk::Texture::from_filename(&icon_path) {
                cache.insert(icon_path, texture.clone());
                return gtk::Image::builder()
                    .paintable(&texture)
                    .pixel_size(size)
                    .build();
            }
        }

        gtk::Image::builder()
            .icon_name("application-x-executable-symbolic")
            .pixel_size(size)
            .build()
    }
}
