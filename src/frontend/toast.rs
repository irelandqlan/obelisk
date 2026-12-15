use adw::prelude::*;
use std::cell::RefCell;
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_SECS: u32 = 3;
const RAPID_TIMEOUT_SECS: u32 = 1;
const IMPORTANT_TIMEOUT_SECS: u32 = 6;
const RAPID_BURST_WINDOW: Duration = Duration::from_secs(2);
const MIN_DISPLAY_BEFORE_REPLACE: Duration = Duration::from_secs(1);

struct ActiveToast {
    id: u64,
    toast: adw::Toast,
    title: String,
    is_protected: bool,
    shown_at: Instant,
}

#[derive(Default)]
struct ToastState {
    next_id: u64,
    active: Option<ActiveToast>,
    last_shown_at: Option<Instant>,
}

thread_local! {
    static TOAST_STATE: RefCell<ToastState> = RefCell::new(ToastState::default());
}

/// Find the innermost / topmost visible `adw::ToastOverlay` currently on screen.
pub fn find_foremost_toast_overlay(start: &gtk::Widget) -> Option<adw::ToastOverlay> {
    let mut overlays = Vec::new();

    // 1. Check all visible top-level windows
    for toplevel in gtk::Window::list_toplevels() {
        if toplevel.is_visible() {
            collect_visible_toast_overlays(toplevel.upcast_ref(), &mut overlays);
        }
    }

    // 2. Traversal starting from the specified target widget if top-levels didn't find any
    if overlays.is_empty() {
        collect_visible_toast_overlays(start, &mut overlays);
    }

    overlays.pop() // Return the last (innermost / topmost) visible ToastOverlay
}

fn collect_visible_toast_overlays(widget: &gtk::Widget, overlays: &mut Vec<adw::ToastOverlay>) {
    if !widget.is_visible() {
        return;
    }
    if let Some(overlay) = widget.downcast_ref::<adw::ToastOverlay>() {
        overlays.push(overlay.clone());
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        collect_visible_toast_overlays(&c, overlays);
        child = c.next_sibling();
    }
}

/// Display a routine toast message on the foremost visible `adw::ToastOverlay`.
///
/// - Standalone toasts stay for 3s.
/// - Rapid or repeated toasts speed up to 1s and dismiss stale routine toasts
///   so queues never pile up during quick user actions.
/// - Active important or action toasts are never covered or dismissed early.
pub fn show_toast<W: IsA<gtk::Widget>>(start: &W, message: impl Into<String>) {
    let message = message.into();
    let widget: &gtk::Widget = start.upcast_ref();
    let Some(overlay) = find_foremost_toast_overlay(widget) else {
        return;
    };

    let now = Instant::now();
    let (timeout_secs, toast_id, dismiss_prev) = TOAST_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        let is_rapid = state
            .last_shown_at
            .is_some_and(|prev| now.duration_since(prev) <= RAPID_BURST_WINDOW);

        let mut dismiss_prev: Option<(adw::Toast, Duration)> = None;
        let mut timeout = if is_rapid {
            RAPID_TIMEOUT_SECS
        } else {
            DEFAULT_TIMEOUT_SECS
        };

        if let Some(active) = &state.active {
            if !active.is_protected {
                timeout = RAPID_TIMEOUT_SECS;
                if active.title == message {
                    // Replace duplicate routine toast immediately so it doesn't queue up.
                    dismiss_prev = Some((active.toast.clone(), Duration::ZERO));
                } else {
                    let elapsed = now.duration_since(active.shown_at);
                    let remaining = MIN_DISPLAY_BEFORE_REPLACE.saturating_sub(elapsed);
                    dismiss_prev = Some((active.toast.clone(), remaining));
                }
            }
        }

        state.next_id += 1;
        state.last_shown_at = Some(now);
        (timeout, state.next_id, dismiss_prev)
    });

    if let Some((prev_toast, delay)) = dismiss_prev {
        if delay.is_zero() {
            prev_toast.dismiss();
        } else {
            gtk::glib::timeout_add_local_once(delay, move || {
                prev_toast.dismiss();
            });
        }
    }

    let toast = adw::Toast::builder()
        .title(&message)
        .use_markup(false)
        .timeout(timeout_secs)
        .priority(adw::ToastPriority::Normal)
        .build();

    track_toast(&toast, toast_id, message, false, now);
    overlay.add_toast(toast);
}

/// Display an important toast (e.g. errors or warnings) that will not be
/// covered or shortened by routine toasts.
pub fn show_important_toast<W: IsA<gtk::Widget>>(start: &W, message: impl Into<String>) {
    let message = message.into();
    let widget: &gtk::Widget = start.upcast_ref();
    let Some(overlay) = find_foremost_toast_overlay(widget) else {
        return;
    };

    let now = Instant::now();
    let toast_id = TOAST_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        state.next_id += 1;
        state.last_shown_at = Some(now);
        state.next_id
    });

    let toast = adw::Toast::builder()
        .title(&message)
        .use_markup(false)
        .timeout(IMPORTANT_TIMEOUT_SECS)
        .priority(adw::ToastPriority::High)
        .build();

    track_toast(&toast, toast_id, message, true, now);
    overlay.add_toast(toast);
}

/// Display a toast with an interactive action button. Protected from being
/// covered or shortened by routine toasts.
#[allow(dead_code)]
pub fn show_action_toast<W, F>(
    start: &W,
    message: impl Into<String>,
    button_label: impl Into<String>,
    on_clicked: F,
) where
    W: IsA<gtk::Widget>,
    F: Fn() + 'static,
{
    let message = message.into();
    let button_label = button_label.into();
    let widget: &gtk::Widget = start.upcast_ref();
    let Some(overlay) = find_foremost_toast_overlay(widget) else {
        return;
    };

    let now = Instant::now();
    let toast_id = TOAST_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        state.next_id += 1;
        state.last_shown_at = Some(now);
        state.next_id
    });

    let toast = adw::Toast::builder()
        .title(&message)
        .use_markup(false)
        .button_label(&button_label)
        .timeout(IMPORTANT_TIMEOUT_SECS)
        .priority(adw::ToastPriority::High)
        .build();

    toast.connect_button_clicked(move |_| {
        on_clicked();
    });

    track_toast(&toast, toast_id, message, true, now);
    overlay.add_toast(toast);
}

fn track_toast(
    toast: &adw::Toast,
    toast_id: u64,
    title: String,
    is_protected: bool,
    shown_at: Instant,
) {
    TOAST_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        // Don't overwrite tracking of a currently active protected toast with a queued normal one.
        let keep_existing_protected = state
            .active
            .as_ref()
            .is_some_and(|a| a.is_protected && !is_protected);
        if !keep_existing_protected {
            state.active = Some(ActiveToast {
                id: toast_id,
                toast: toast.clone(),
                title,
                is_protected,
                shown_at,
            });
        }
    });

    toast.connect_dismissed(move |_| {
        TOAST_STATE.with(|cell| {
            let mut state = cell.borrow_mut();
            if state.active.as_ref().is_some_and(|a| a.id == toast_id) {
                state.active = None;
            }
        });
    });
}
