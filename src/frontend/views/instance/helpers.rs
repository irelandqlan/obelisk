use crate::backend::instance::manager::Instance;
use adw::prelude::*;
use relm4::prelude::*;

#[derive(Debug)]
pub enum ContextMenuOutput {
    SelectInstance(usize),
    RenameInstance(usize),
    DeleteInstance(usize),
    MoveToGroupRequest(usize),
    RemoveFromGroup(usize),
    ChangeIconFromFile(usize),
    ApplyDefaultIcon(usize),
    RenameGroup(String),
    DeleteGroup(String),
    ShareInstance(usize),
    AddInstance(Option<String>),
    ImportInstance,
    CreateGroup,
}

pub fn create_instance_popover(
    flat_idx: usize,
    _inst: &Instance,
    is_in_group: bool,
    sender: impl Fn(ContextMenuOutput) + 'static + Clone,
    parent: Option<&impl IsA<gtk::Widget>>,
) -> gtk::Popover {
    let menu = gtk::gio::Menu::new();

    // Main Section
    let main_section = gtk::gio::Menu::new();
    main_section.append(Some("Rename"), Some("pop.rename"));
    menu.append_section(None, &main_section);

    // Icon Submenu
    let icon_menu = gtk::gio::Menu::new();
    icon_menu.append(Some("Choose from File…"), Some("pop.change_icon_file"));
    icon_menu.append(Some("Use Default Icon"), Some("pop.change_icon_default"));
    main_section.append_submenu(Some("Change Icon"), &icon_menu);

    main_section.append(Some("Share…"), Some("pop.share"));

    // Group Section
    let group_section = gtk::gio::Menu::new();
    group_section.append(Some("Move to Group…"), Some("pop.move_group"));
    if is_in_group {
        group_section.append(Some("Remove from Group"), Some("pop.remove_group"));
    }
    menu.append_section(None, &group_section);

    // Delete Section
    let delete_section = gtk::gio::Menu::new();
    delete_section.append(Some("Delete"), Some("pop.delete"));
    menu.append_section(None, &delete_section);

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(true);

    if let Some(p) = parent {
        popover.set_parent(p);
    }

    let action_group = gtk::gio::SimpleActionGroup::new();

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("rename", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::RenameInstance(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("change_icon_file", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::ChangeIconFromFile(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("change_icon_default", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::ApplyDefaultIcon(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("share", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::ShareInstance(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("move_group", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::MoveToGroupRequest(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("remove_group", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::RemoveFromGroup(flat_idx)));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("delete", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::DeleteInstance(flat_idx)));
    action_group.add_action(&act);

    popover.insert_action_group("pop", Some(&action_group));
    popover.upcast::<gtk::Popover>()
}

pub fn create_group_popover(
    group_name: String,
    sender: impl Fn(ContextMenuOutput) + 'static + Clone,
    parent: Option<&impl IsA<gtk::Widget>>,
) -> gtk::Popover {
    let menu = gtk::gio::Menu::new();

    let main_section = gtk::gio::Menu::new();
    main_section.append(Some("Rename Group"), Some("grp.rename"));
    menu.append_section(None, &main_section);

    let delete_section = gtk::gio::Menu::new();
    delete_section.append(Some("Delete Group"), Some("grp.delete"));
    menu.append_section(None, &delete_section);

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(true);

    if let Some(p) = parent {
        popover.set_parent(p);
    }

    let action_group = gtk::gio::SimpleActionGroup::new();

    let s = sender.clone();
    let gn = group_name.clone();
    let act = gtk::gio::SimpleAction::new("rename", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::RenameGroup(gn.clone())));
    action_group.add_action(&act);

    let s = sender.clone();
    let gn = group_name;
    let act = gtk::gio::SimpleAction::new("delete", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::DeleteGroup(gn.clone())));
    action_group.add_action(&act);

    popover.insert_action_group("grp", Some(&action_group));
    popover.upcast::<gtk::Popover>()
}

pub fn create_library_popover(
    target_group: Option<String>,
    sender: impl Fn(ContextMenuOutput) + 'static + Clone,
    parent: Option<&impl IsA<gtk::Widget>>,
) -> gtk::Popover {
    let menu = gtk::gio::Menu::new();
    let main_section = gtk::gio::Menu::new();

    main_section.append(Some("Add Instance"), Some("lib.add_instance"));
    main_section.append(Some("Import Instance"), Some("lib.import_instance"));

    // Only show "Add Group" if not inside a group
    if target_group.is_none() {
        main_section.append(Some("Add Group"), Some("lib.add_group"));
    }

    menu.append_section(None, &main_section);

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(true);

    if let Some(p) = parent {
        popover.set_parent(p);
    }

    let action_group = gtk::gio::SimpleActionGroup::new();

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("add_instance", None);
    let tg = target_group.clone();
    act.connect_activate(move |_, _| s(ContextMenuOutput::AddInstance(tg.clone())));
    action_group.add_action(&act);

    let s = sender.clone();
    let act = gtk::gio::SimpleAction::new("import_instance", None);
    act.connect_activate(move |_, _| s(ContextMenuOutput::ImportInstance));
    action_group.add_action(&act);

    if target_group.is_none() {
        let s = sender.clone();
        let act = gtk::gio::SimpleAction::new("add_group", None);
        act.connect_activate(move |_, _| s(ContextMenuOutput::CreateGroup));
        action_group.add_action(&act);
    }

    popover.insert_action_group("lib", Some(&action_group));
    popover.upcast::<gtk::Popover>()
}
