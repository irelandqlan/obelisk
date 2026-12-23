use crate::backend::playtime::PlaytimeManager;
use adw::prelude::*;
use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use relm4::gtk;
use relm4::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const CHART_DAYS: i64 = 30;

#[derive(Debug)]
pub enum PlaytimeInput {
    UpdateData(PlaytimeManager, Vec<(String, String, u64, bool)>), // manager, (id, name, seconds, is_detected)
    Refresh,
    ResetRefreshing,
    OpenDetails(String), // instance id
    CloseDetails,
    PoppedDetails,
}

#[derive(Debug)]
pub enum PlaytimeOutput {
    Refresh,
    SubpageChanged(Option<String>),
}

#[derive(Debug, Clone)]
pub struct InstancePlaytimeEntry {
    pub id: String,
    pub name: String,
    pub total_seconds: u64,
    pub last_played: Option<DateTime<Utc>>,
    pub first_played: Option<DateTime<Utc>>,
    pub session_count: usize,
    pub longest_session: u64,
    pub last_session_duration: u64,
    pub daily_activity: BTreeMap<String, u64>,
    pub is_detected: bool,
}

pub struct PlaytimeView {
    loading: bool,
    total_seconds: u64,
    instance_data: Vec<InstancePlaytimeEntry>,
    recent_sessions: Vec<(String, u64, DateTime<Utc>)>, // name, duration, end_time
    selected_instance_id: Option<String>,
    selected_instance_name: String,
    sidebar_toggle: gtk::ToggleButton,
    list_box: gtk::ListBox,
    history_list_box: gtk::ListBox,
    nav_view: adw::NavigationView,
    detail_content: gtk::Box,
    chart_data: Rc<RefCell<Vec<(NaiveDate, u64)>>>,
    chart_area: gtk::DrawingArea,
    sender: ComponentSender<Self>,
}

impl PlaytimeView {
    pub fn sidebar_toggle(&self) -> &gtk::ToggleButton {
        &self.sidebar_toggle
    }
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{}h {}m", hours, minutes)
    } else if minutes > 0 {
        format!("{}m {}s", minutes, secs)
    } else {
        format!("{}s", secs)
    }
}

fn format_full_date(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&Local)
        .format("%B %-d, %Y at %-I:%M %p")
        .to_string()
}

fn format_relative_time(dt: DateTime<Utc>) -> String {
    let now = Utc::now();
    let secs = now.signed_duration_since(dt).num_seconds();
    if secs < 60 {
        "Just now".to_string()
    } else if secs < 3600 {
        let mins = secs / 60;
        if mins == 1 {
            "1 minute ago".to_string()
        } else {
            format!("{} minutes ago", mins)
        }
    } else if secs < 86_400 {
        let hrs = secs / 3600;
        if hrs == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{} hours ago", hrs)
        }
    } else {
        let days = secs / 86_400;
        if days == 1 {
            "Yesterday".to_string()
        } else if days < 14 {
            format!("{} days ago", days)
        } else if days < 60 {
            let weeks = days / 7;
            if weeks == 1 {
                "1 week ago".to_string()
            } else {
                format!("{} weeks ago", weeks)
            }
        } else if days < 365 {
            let months = days / 30;
            if months == 1 {
                "1 month ago".to_string()
            } else {
                format!("{} months ago", months)
            }
        } else {
            let years = days / 365;
            if years == 1 {
                "1 year ago".to_string()
            } else {
                format!("{} years ago", years)
            }
        }
    }
}

fn sum_last_days(daily_activity: &BTreeMap<String, u64>, days: i64, today: NaiveDate) -> u64 {
    let cutoff = (today - Duration::days(days - 1))
        .format("%Y-%m-%d")
        .to_string();
    daily_activity
        .iter()
        .filter(|(date, _)| date.as_str() >= cutoff.as_str())
        .map(|(_, secs)| *secs)
        .sum()
}

fn make_stat_row(title: &str, value: &str, value_classes: &[&str]) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_use_markup(false);
    row.set_title(title);
    row.set_title_lines(1);
    let label = gtk::Label::new(Some(value));
    label.set_css_classes(value_classes);
    label.set_halign(gtk::Align::End);
    label.set_valign(gtk::Align::Center);
    row.add_suffix(&label);
    row
}

fn draw_activity_bar_chart(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    data: &[(NaiveDate, u64)],
) {
    let w = width as f64;
    let h = height as f64;
    if w <= 8.0 || h <= 8.0 || data.is_empty() {
        return;
    }

    let pad_x = 4.0;
    let pad_top = 8.0;
    let pad_bottom = 6.0;
    let chart_w = (w - pad_x * 2.0).max(1.0);
    let chart_h = (h - pad_top - pad_bottom).max(1.0);

    let max_val = data.iter().map(|(_, v)| *v).max().unwrap_or(0);
    let count = data.len() as f64;
    let slot_w = chart_w / count;
    let gap = (slot_w * 0.28).clamp(1.5, 6.0);
    let bar_w = (slot_w - gap).max(2.0);

    // Subtle baseline
    cr.set_source_rgba(0.55, 0.55, 0.58, 0.25);
    cr.set_line_width(1.0);
    cr.move_to(pad_x, h - pad_bottom);
    cr.line_to(w - pad_x, h - pad_bottom);
    let _ = cr.stroke();

    for (idx, (_date, secs)) in data.iter().enumerate() {
        let x = pad_x + idx as f64 * slot_w + gap * 0.5;
        let baseline_y = h - pad_bottom;

        if *secs == 0 || max_val == 0 {
            let stub_h = 3.0;
            cr.set_source_rgba(0.55, 0.55, 0.58, 0.18);
            cr.rectangle(x, baseline_y - stub_h, bar_w, stub_h);
            let _ = cr.fill();
            continue;
        }

        let frac = (*secs as f64 / max_val as f64).clamp(0.0, 1.0);
        let bar_h = (frac * chart_h).max(4.0);
        let y = baseline_y - bar_h;
        let radius = (bar_w / 2.0).min(4.0).min(bar_h / 2.0);

        // Rounded top bar path (Adwaita accent blue)
        cr.new_sub_path();
        cr.arc(x + radius, y + radius, radius, std::f64::consts::PI, 1.5 * std::f64::consts::PI);
        cr.arc(
            x + bar_w - radius,
            y + radius,
            radius,
            1.5 * std::f64::consts::PI,
            2.0 * std::f64::consts::PI,
        );
        cr.line_to(x + bar_w, baseline_y);
        cr.line_to(x, baseline_y);
        cr.close_path();

        cr.set_source_rgba(0.208, 0.518, 0.894, 0.90);
        let _ = cr.fill();
    }
}

impl PlaytimeView {
    fn rebuild_lists(&mut self) {
        // 1. Rebuild Instance List
        while let Some(child) = self.list_box.first_child() {
            self.list_box.remove(&child);
        }

        for entry in &self.instance_data {
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            if entry.is_detected {
                row.set_title(&entry.name);
            } else {
                row.set_title(&format!("{} (Not Detected)", entry.name));
                row.add_css_class("dim-label");
            }

            let mut subtitle = format_duration(entry.total_seconds);
            if let Some(lp) = entry.last_played {
                subtitle.push_str(" • ");
                subtitle.push_str(&format_relative_time(lp));
            }
            if !entry.is_detected {
                subtitle.push_str(" • Loaded from file");
            }
            row.set_subtitle(&subtitle);

            let percentage = if self.total_seconds > 0 {
                (entry.total_seconds as f64 / self.total_seconds as f64) * 100.0
            } else {
                0.0
            };

            let pct_label = gtk::Label::new(Some(&format!("{:.1}%", percentage)));
            pct_label.set_css_classes(&["dim-label", "numeric"]);
            pct_label.set_valign(gtk::Align::Center);
            row.add_suffix(&pct_label);

            let chevron = gtk::Image::from_icon_name("go-next-symbolic");
            chevron.set_css_classes(&["dim-label"]);
            chevron.set_valign(gtk::Align::Center);
            row.add_suffix(&chevron);

            row.set_activatable(true);
            let id_clone = entry.id.clone();
            let input_sender = self.sender.input_sender().clone();
            row.connect_activated(move |_| {
                let _ = input_sender.send(PlaytimeInput::OpenDetails(id_clone.clone()));
            });

            self.list_box.append(&row);
        }

        // 2. Rebuild History List
        while let Some(child) = self.history_list_box.first_child() {
            self.history_list_box.remove(&child);
        }

        if self.recent_sessions.is_empty() {
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title("No recent activity");
            self.history_list_box.append(&row);
        } else {
            for (name, duration, end_time) in &self.recent_sessions {
                let row = adw::ActionRow::new();
                row.set_use_markup(false);
                row.set_title(name);
                row.set_subtitle(&format!(
                    "{} • {}",
                    format_duration(*duration),
                    end_time.with_timezone(&Local).format("%Y-%m-%d %H:%M")
                ));

                let icon = gtk::Image::from_icon_name("document-open-recent-symbolic");
                icon.set_css_classes(&["dim-label"]);
                row.add_prefix(&icon);

                self.history_list_box.append(&row);
            }
        }
    }

    fn rebuild_details(&mut self, entry: &InstancePlaytimeEntry) {
        // Detach chart_area before clearing container so the DrawingArea survives rebuilds
        if let Some(parent) = self.chart_area.parent() {
            if let Some(parent_box) = parent.downcast_ref::<gtk::Box>() {
                parent_box.remove(&self.chart_area);
            }
        }
        while let Some(child) = self.detail_content.first_child() {
            self.detail_content.remove(&child);
        }

        let today = Local::now().date_naive();
        let percentage = if self.total_seconds > 0 {
            (entry.total_seconds as f64 / self.total_seconds as f64) * 100.0
        } else {
            0.0
        };
        let last_7_days = sum_last_days(&entry.daily_activity, 7, today);
        let last_30_days = sum_last_days(&entry.daily_activity, 30, today);

        // 1. Summary card (matches overview page's calm style)
        let hero_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["card"])
            .build();
        let hero_inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();

        hero_inner.append(
            &gtk::Label::builder()
                .label("Total Playtime")
                .css_classes(["heading"])
                .halign(gtk::Align::Start)
                .build(),
        );

        let total_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .build();
        let total_lbl = gtk::Label::builder()
            .label(&format_duration(entry.total_seconds))
            .css_classes(["title-1", "numeric"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Baseline)
            .build();
        let share_lbl = gtk::Label::builder()
            .label(&format!("{:.1}% of total playtime", percentage))
            .css_classes(["dim-label", "numeric"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Baseline)
            .build();
        total_box.append(&total_lbl);
        total_box.append(&share_lbl);
        hero_inner.append(&total_box);

        if !entry.is_detected {
            hero_inner.append(
                &gtk::Label::builder()
                    .label("Not detected on disk • Loaded from playtime history")
                    .css_classes(["caption", "dim-label"])
                    .halign(gtk::Align::Start)
                    .margin_top(4)
                    .build(),
            );
        }

        hero_card.append(&hero_inner);
        self.detail_content.append(&hero_card);

        // 2. Recent Activity Chart (Last 30 Days)
        let chart_heading = gtk::Label::builder()
            .label("Activity (Last 30 Days)")
            .css_classes(["heading"])
            .halign(gtk::Align::Start)
            .margin_start(4)
            .margin_top(4)
            .build();
        self.detail_content.append(&chart_heading);

        let mut points = Vec::with_capacity(CHART_DAYS as usize);
        let mut max_day_secs = 0u64;
        for offset in (0..CHART_DAYS).rev() {
            let date = today - Duration::days(offset);
            let key = date.format("%Y-%m-%d").to_string();
            let secs = entry.daily_activity.get(&key).copied().unwrap_or(0);
            max_day_secs = max_day_secs.max(secs);
            points.push((date, secs));
        }
        *self.chart_data.borrow_mut() = points;
        self.chart_area.queue_draw();

        let chart_card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["card"])
            .build();
        let chart_inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(14)
            .margin_bottom(12)
            .margin_start(16)
            .margin_end(16)
            .build();

        let chart_meta = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        let rolling_summary = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .halign(gtk::Align::Start)
            .build();
        if max_day_secs > 0 {
            rolling_summary.append(
                &gtk::Label::builder()
                    .label(&format!("7d: {}", format_duration(last_7_days)))
                    .css_classes(["caption", "dim-label", "numeric"])
                    .build(),
            );
            rolling_summary.append(
                &gtk::Label::builder()
                    .label(&format!("30d: {}", format_duration(last_30_days)))
                    .css_classes(["caption", "dim-label", "numeric"])
                    .build(),
            );
        } else {
            rolling_summary.append(
                &gtk::Label::builder()
                    .label("No daily activity recorded yet")
                    .css_classes(["caption", "dim-label"])
                    .build(),
            );
        }
        chart_meta.append(&rolling_summary);

        let active_days = self
            .chart_data
            .borrow()
            .iter()
            .filter(|(_, s)| *s > 0)
            .count();
        if max_day_secs > 0 {
            chart_meta.append(
                &gtk::Label::builder()
                    .label(&format!(
                        "Peak: {} • {} active {}",
                        format_duration(max_day_secs),
                        active_days,
                        if active_days == 1 { "day" } else { "days" }
                    ))
                    .css_classes(["caption", "dim-label", "numeric"])
                    .halign(gtk::Align::End)
                    .build(),
            );
        }
        chart_inner.append(&chart_meta);

        chart_inner.append(&self.chart_area);

        let axis_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();
        axis_row.append(
            &gtk::Label::builder()
                .label("30d ago")
                .css_classes(["caption", "dim-label"])
                .halign(gtk::Align::Start)
                .hexpand(true)
                .build(),
        );
        axis_row.append(
            &gtk::Label::builder()
                .label("Today")
                .css_classes(["caption", "dim-label"])
                .halign(gtk::Align::End)
                .build(),
        );
        chart_inner.append(&axis_row);

        chart_card.append(&chart_inner);
        self.detail_content.append(&chart_card);

        // 3. Session Insights list
        let insights_heading = gtk::Label::builder()
            .label("Session Insights")
            .css_classes(["heading"])
            .halign(gtk::Align::Start)
            .margin_start(4)
            .margin_top(4)
            .build();
        self.detail_content.append(&insights_heading);

        let insights_list = gtk::ListBox::new();
        insights_list.set_css_classes(&["boxed-list"]);
        insights_list.set_selection_mode(gtk::SelectionMode::None);

        insights_list.append(&make_stat_row(
            "Total Sessions",
            &entry.session_count.to_string(),
            &["numeric"],
        ));

        let avg_str = if entry.session_count > 0 {
            format_duration(entry.total_seconds / entry.session_count as u64)
        } else {
            "—".to_string()
        };
        insights_list.append(&make_stat_row(
            "Average Session",
            &avg_str,
            if entry.session_count > 0 {
                &["numeric"]
            } else {
                &["dim-label"]
            },
        ));

        let longest_str = if entry.longest_session > 0 {
            format_duration(entry.longest_session)
        } else {
            "—".to_string()
        };
        insights_list.append(&make_stat_row(
            "Longest Session",
            &longest_str,
            if entry.longest_session > 0 {
                &["numeric"]
            } else {
                &["dim-label"]
            },
        ));

        let last_dur_str = if entry.last_session_duration > 0 {
            format_duration(entry.last_session_duration)
        } else {
            "—".to_string()
        };
        insights_list.append(&make_stat_row(
            "Last Session",
            &last_dur_str,
            if entry.last_session_duration > 0 {
                &["numeric"]
            } else {
                &["dim-label"]
            },
        ));

        self.detail_content.append(&insights_list);

        // 4. Timeline list
        let timeline_heading = gtk::Label::builder()
            .label("Timeline")
            .css_classes(["heading"])
            .halign(gtk::Align::Start)
            .margin_start(4)
            .margin_top(4)
            .build();
        self.detail_content.append(&timeline_heading);

        let timeline_list = gtk::ListBox::new();
        timeline_list.set_css_classes(&["boxed-list"]);
        timeline_list.set_selection_mode(gtk::SelectionMode::None);

        let first_row = adw::ActionRow::new();
        first_row.set_use_markup(false);
        first_row.set_title("First Played");
        first_row.set_title_lines(1);
        if let Some(fp) = entry.first_played {
            first_row.set_subtitle(&format_full_date(fp));
            let rel = gtk::Label::new(Some(&format_relative_time(fp)));
            rel.set_css_classes(&["dim-label"]);
            rel.set_valign(gtk::Align::Center);
            first_row.add_suffix(&rel);
        } else {
            let na = gtk::Label::new(Some("Not recorded"));
            na.set_css_classes(&["dim-label"]);
            na.set_valign(gtk::Align::Center);
            first_row.add_suffix(&na);
        }
        timeline_list.append(&first_row);

        let last_row = adw::ActionRow::new();
        last_row.set_use_markup(false);
        last_row.set_title("Last Played");
        last_row.set_title_lines(1);
        if let Some(lp) = entry.last_played {
            last_row.set_subtitle(&format_full_date(lp));
            let rel = gtk::Label::new(Some(&format_relative_time(lp)));
            rel.set_css_classes(&["dim-label"]);
            rel.set_valign(gtk::Align::Center);
            last_row.add_suffix(&rel);
        } else {
            let na = gtk::Label::new(Some("Not recorded"));
            na.set_css_classes(&["dim-label"]);
            na.set_valign(gtk::Align::Center);
            last_row.add_suffix(&na);
        }
        timeline_list.append(&last_row);

        self.detail_content.append(&timeline_list);

        if entry.total_seconds > 0 && entry.session_count == 0 {
            let note = gtk::Label::builder()
                .label("Session breakdown wasn't recorded for pre-v2.0 or unsaved runs. Future sessions will populate these insights.")
                .css_classes(["caption", "dim-label"])
                .halign(gtk::Align::Start)
                .xalign(0.0)
                .wrap(true)
                .margin_start(4)
                .build();
            self.detail_content.append(&note);
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for PlaytimeView {
    type Init = ();
    type Input = PlaytimeInput;
    type Output = PlaytimeOutput;

    view! {
        adw::Bin {
            #[local_ref]
            nav_view_ref -> adw::NavigationView {
                add = &adw::NavigationPage {
                    set_tag: Some("overview"),
                    set_title: "Playtime Analytics",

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
                                set_title: "Playtime Analytics",
                            },
                            pack_end = &gtk::Button {
                                set_icon_name: "view-refresh-symbolic",
                                set_tooltip_text: Some("Refresh Playtime data"),
                                connect_clicked => PlaytimeInput::Refresh,
                            },
                        },

                        #[wrap(Some)]
                        set_content = &gtk::Stack {
                            set_vexpand: true,

                            add_named[Some("loading")] = &gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_halign: gtk::Align::Center,
                                set_valign: gtk::Align::Center,
                                set_spacing: 16,

                                adw::Spinner {
                                    set_width_request: 64,
                                    set_height_request: 64,
                                },

                                gtk::Label {
                                    set_label: "Refreshing playtime data...",
                                    set_css_classes: &["dim-label"],
                                }
                            },

                            add_named[Some("content")] = &gtk::ScrolledWindow {
                                set_hscrollbar_policy: gtk::PolicyType::Never,
                                set_vexpand: true,

                                adw::Clamp {
                                    set_maximum_size: 1024,
                                    set_tightening_threshold: 400,

                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                        set_orientation: gtk::Orientation::Vertical,
                                        set_margin_all: 16,
                                        set_spacing: 16,

                                        // Summary / info card
                                        gtk::Box {
                                            set_orientation: gtk::Orientation::Vertical,
                                            set_css_classes: &["card"],

                                            gtk::Box {
                                                set_orientation: gtk::Orientation::Horizontal,
                                                set_margin_all: 16,
                                                set_spacing: 8,

                                                gtk::Box {
                                                    set_orientation: gtk::Orientation::Vertical,
                                                    set_hexpand: true,
                                                    set_spacing: 2,

                                                    gtk::Label {
                                                        set_label: "Total Playtime",
                                                        set_css_classes: &["heading"],
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                    gtk::Label {
                                                        #[watch]
                                                        set_label: &format_duration(model.total_seconds),
                                                        set_css_classes: &["title-1", "numeric"],
                                                        set_halign: gtk::Align::Start,
                                                    },
                                                },
                                            },
                                        },

                                        // History list
                                        gtk::Label {
                                            set_label: "Recent Activity",
                                            set_css_classes: &["heading"],
                                            set_halign: gtk::Align::Start,
                                            set_margin_start: 4,
                                            set_margin_top: 8,
                                        },

                                        #[local_ref]
                                        history_list_box_ref -> gtk::ListBox {
                                            set_css_classes: &["boxed-list"],
                                            set_selection_mode: gtk::SelectionMode::None,
                                        },

                                        // Instance list
                                        gtk::Label {
                                            set_label: "All Instances",
                                            set_css_classes: &["heading"],
                                            set_halign: gtk::Align::Start,
                                            set_margin_start: 4,
                                            set_margin_top: 8,
                                        },

                                        #[local_ref]
                                        list_box_ref -> gtk::ListBox {
                                            set_css_classes: &["boxed-list"],
                                            set_selection_mode: gtk::SelectionMode::None,
                                        }
                                    },
                                },
                            },

                            // Must come after add_named so children exist on first render
                            #[watch]
                            set_visible_child_name: if model.loading { "loading" } else { "content" },
                        },
                    },
                },

                add = &adw::NavigationPage {
                    set_tag: Some("details"),
                    #[watch]
                    set_title: if model.selected_instance_name.is_empty() {
                        "Instance Details"
                    } else {
                        &model.selected_instance_name
                    },

                    #[wrap(Some)]
                    set_child = &adw::ToolbarView {
                        add_top_bar = &adw::HeaderBar {
                            #[wrap(Some)]
                            set_title_widget = &adw::WindowTitle {
                                #[watch]
                                set_title: if model.selected_instance_name.is_empty() {
                                    "Instance Details"
                                } else {
                                    &model.selected_instance_name
                                },
                                set_subtitle: "Playtime Details",
                            },
                        },

                        #[wrap(Some)]
                        set_content = &gtk::ScrolledWindow {
                            set_hscrollbar_policy: gtk::PolicyType::Never,
                            set_vexpand: true,

                            adw::Clamp {
                                set_maximum_size: 800,
                                set_tightening_threshold: 400,

                                #[local_ref]
                                #[wrap(Some)]
                                set_child = detail_content_ref -> gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_margin_all: 16,
                                    set_spacing: 16,
                                },
                            },
                        },
                    },
                },
            },
        }
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let history_list_box = gtk::ListBox::new();
        history_list_box.set_css_classes(&["boxed-list"]);
        history_list_box.set_selection_mode(gtk::SelectionMode::None);

        let list_box = gtk::ListBox::new();
        list_box.set_css_classes(&["boxed-list"]);
        list_box.set_selection_mode(gtk::SelectionMode::None);

        let nav_view = adw::NavigationView::new();
        let sidebar_toggle = gtk::ToggleButton::new();
        let detail_content = gtk::Box::new(gtk::Orientation::Vertical, 16);
        detail_content.set_margin_top(16);
        detail_content.set_margin_bottom(16);
        detail_content.set_margin_start(16);
        detail_content.set_margin_end(16);

        let chart_data: Rc<RefCell<Vec<(NaiveDate, u64)>>> = Rc::new(RefCell::new(Vec::new()));
        let chart_area = gtk::DrawingArea::new();
        chart_area.set_content_height(120);
        chart_area.set_hexpand(true);

        let chart_data_clone = chart_data.clone();
        chart_area.set_draw_func(move |_area, cr, width, height| {
            let data = chart_data_clone.borrow();
            draw_activity_bar_chart(cr, width, height, &data);
        });

        let input_sender = sender.input_sender().clone();
        nav_view.connect_popped(move |_, page| {
            if page.tag().as_deref() == Some("details") {
                let _ = input_sender.send(PlaytimeInput::PoppedDetails);
            }
        });

        let model = PlaytimeView {
            loading: false,
            total_seconds: 0,
            instance_data: Vec::new(),
            recent_sessions: Vec::new(),
            selected_instance_id: None,
            selected_instance_name: String::new(),
            sidebar_toggle,
            list_box,
            history_list_box,
            nav_view,
            detail_content,
            chart_data,
            chart_area,
            sender: sender.clone(),
        };

        let list_box_ref = &model.list_box;
        let history_list_box_ref = &model.history_list_box;
        let nav_view_ref = &model.nav_view;
        let detail_content_ref = &model.detail_content;
        let sidebar_toggle_ref = &model.sidebar_toggle;

        let widgets = view_output!();

        sender.input(PlaytimeInput::Refresh);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            PlaytimeInput::UpdateData(manager, data) => {
                use std::collections::HashMap;
                let name_map: HashMap<String, String> = data
                    .iter()
                    .map(|(id, name, _, _)| (id.clone(), name.clone()))
                    .collect();

                self.instance_data = data
                    .into_iter()
                    .map(|(id, name, seconds, is_detected)| {
                        let stored = manager.instances.get(&id);
                        let stored_last_played = stored.and_then(|d| d.last_played);
                        let first_played = stored.and_then(|d| d.first_played);
                        let session_count = stored.map(|d| d.session_count).unwrap_or(0);
                        let longest_session = stored.map(|d| d.longest_session).unwrap_or(0);
                        let last_session_duration =
                            stored.map(|d| d.last_session_duration).unwrap_or(0);
                        let daily_activity = stored
                            .map(|d| d.daily_activity.clone())
                            .unwrap_or_default();

                        let last_played = stored_last_played.or_else(|| {
                            manager
                                .sessions
                                .iter()
                                .filter(|s| s.instance_id == id)
                                .map(|s| s.end_time)
                                .max()
                        });

                        InstancePlaytimeEntry {
                            id,
                            name,
                            total_seconds: seconds,
                            last_played,
                            first_played,
                            session_count,
                            longest_session,
                            last_session_duration,
                            daily_activity,
                            is_detected,
                        }
                    })
                    .collect();

                // Calculate recent sessions (last 5)
                let mut all_sessions = manager.sessions.clone();
                all_sessions.sort_by_key(|b| std::cmp::Reverse(b.end_time));

                self.recent_sessions = all_sessions
                    .into_iter()
                    .take(5)
                    .map(|s| {
                        let name = name_map
                            .get(&s.instance_id)
                            .cloned()
                            .unwrap_or_else(|| "Unknown Instance".to_string());
                        (name, s.duration_seconds, s.end_time)
                    })
                    .collect();

                self.total_seconds = self.instance_data.iter().map(|e| e.total_seconds).sum();
                self.instance_data
                    .sort_by_key(|b| std::cmp::Reverse(b.total_seconds));

                self.rebuild_lists();

                // Keep details view in sync if an instance subpage is currently open
                if let Some(selected_id) = self.selected_instance_id.clone() {
                    if let Some(entry) = self
                        .instance_data
                        .iter()
                        .find(|e| e.id == selected_id)
                        .cloned()
                    {
                        self.selected_instance_name = entry.name.clone();
                        self.rebuild_details(&entry);
                        let _ = sender.output(PlaytimeOutput::SubpageChanged(Some(entry.name)));
                    } else {
                        self.selected_instance_id = None;
                        self.selected_instance_name.clear();
                        self.nav_view.pop_to_tag("overview");
                        let _ = sender.output(PlaytimeOutput::SubpageChanged(None));
                    }
                }

                let sender = sender.clone();
                relm4::spawn_local(async move {
                    gtk::glib::timeout_future(std::time::Duration::from_millis(500)).await;
                    sender.input(PlaytimeInput::ResetRefreshing);
                });
            }
            PlaytimeInput::Refresh => {
                self.loading = true;
                let _ = sender.output(PlaytimeOutput::Refresh);
            }
            PlaytimeInput::ResetRefreshing => {
                self.loading = false;
            }
            PlaytimeInput::OpenDetails(id) => {
                if let Some(entry) = self.instance_data.iter().find(|e| e.id == id).cloned() {
                    self.selected_instance_id = Some(entry.id.clone());
                    self.selected_instance_name = entry.name.clone();
                    self.rebuild_details(&entry);
                    if self
                        .nav_view
                        .visible_page()
                        .and_then(|p| p.tag())
                        .as_deref()
                        != Some("details")
                    {
                        self.nav_view.push_by_tag("details");
                    }
                    let _ = sender.output(PlaytimeOutput::SubpageChanged(Some(entry.name)));
                }
            }
            PlaytimeInput::CloseDetails => {
                if self
                    .nav_view
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    == Some("details")
                {
                    self.nav_view.pop_to_tag("overview");
                }
                self.selected_instance_id = None;
                self.selected_instance_name.clear();
                let _ = sender.output(PlaytimeOutput::SubpageChanged(None));
            }
            PlaytimeInput::PoppedDetails => {
                self.selected_instance_id = None;
                self.selected_instance_name.clear();
                let _ = sender.output(PlaytimeOutput::SubpageChanged(None));
            }
        }
    }
}
