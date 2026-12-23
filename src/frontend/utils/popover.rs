use adw::prelude::*;
use relm4::gtk;

fn estimate_menu_height(model: &gtk::gio::MenuModel) -> f64 {
    let mut items = 0usize;
    let mut sections = 0usize;

    for i in 0..model.n_items() {
        if let Some(sub) = model.item_link(i, "section") {
            sections += 1;
            items += sub.n_items().max(0) as usize;
        } else {
            items += 1;
        }
    }

    let sep_count = sections.saturating_sub(1);
    // Approximate Adwaita popover menu height (~36px/item, ~13px/separator, ~16px padding).
    (items as f64) * 36.0 + (sep_count as f64) * 13.0 + 16.0
}

pub fn configure_and_show_popover(
    popover: &gtk::Popover,
    source_widget: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
) {
    let (local_x, local_y) = if let Some(parent) = popover.parent() {
        if let Some(pt) = source_widget.compute_point(
            &parent,
            &gtk::graphene::Point::new(x as f32, y as f32),
        ) {
            (pt.x() as f64, pt.y() as f64)
        } else {
            (x, y)
        }
    } else {
        (x, y)
    };

    popover.set_has_arrow(false);
    popover.set_offset(0, 0);

    // Measure against the enclosing dialog (if any) or window so popovers only flip
    // when they would actually overflow, and never shrink unnecessarily into a scrollbar.
    let bounds_widget: Option<gtk::Widget> = source_widget
        .ancestor(adw::Dialog::static_type())
        .or_else(|| source_widget.root().map(|r| r.upcast::<gtk::Widget>()));

    let (position, halign) = if let Some(bounds) = bounds_widget {
        let bounds_w = bounds.width() as f64;
        let bounds_h = bounds.height() as f64;
        let (bounds_x, bounds_y) = if let Some(pt) = source_widget.compute_point(
            &bounds,
            &gtk::graphene::Point::new(x as f32, y as f32),
        ) {
            (pt.x() as f64, pt.y() as f64)
        } else {
            (x, y)
        };

        let (_, nat_w, _, _) = popover.measure(gtk::Orientation::Horizontal, -1);
        let menu_w = (nat_w as f64).max(160.0);
        let (_, nat_h, _, _) = popover.measure(gtk::Orientation::Vertical, menu_w as i32);
        let est_h = popover
            .downcast_ref::<gtk::PopoverMenu>()
            .and_then(|pm| pm.menu_model())
            .map(|m| estimate_menu_height(&m))
            .unwrap_or(80.0);
        let menu_h = (nat_h as f64).max(est_h);
        let margin = 12.0;

        let space_below = bounds_h - margin - bounds_y;
        let space_above = bounds_y - margin;
        let position = if space_below >= menu_h {
            gtk::PositionType::Bottom
        } else if space_above >= menu_h || space_above > space_below {
            gtk::PositionType::Top
        } else {
            gtk::PositionType::Bottom
        };

        let space_right = bounds_w - margin - bounds_x;
        let space_left = bounds_x - margin;
        let halign = if space_right >= menu_w {
            gtk::Align::Start
        } else if space_left >= menu_w || space_left > space_right {
            gtk::Align::End
        } else {
            gtk::Align::Start
        };

        (position, halign)
    } else {
        (gtk::PositionType::Bottom, gtk::Align::Start)
    };

    popover.set_position(position);
    popover.set_halign(halign);
    popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
        local_x.round() as i32,
        local_y.round() as i32,
        1,
        1,
    )));

    popover.popup();
}
