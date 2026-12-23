use crate::backend::core::image_cache::{fetch_image_with_limit_async, DecodedImage};
use crate::frontend::utils::markdown::{parse_markdown_segments, DescriptionSegment, ImageRef};
use crate::frontend::utils::open_url;
use adw::prelude::*;
use relm4::prelude::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static AUTO_LOAD_EXTERNAL_IMAGES: AtomicBool = AtomicBool::new(false);

pub fn set_auto_load_external_images(enabled: bool) {
    AUTO_LOAD_EXTERNAL_IMAGES.store(enabled, Ordering::Relaxed);
}

pub fn auto_load_external_images() -> bool {
    AUTO_LOAD_EXTERNAL_IMAGES.load(Ordering::Relaxed)
}

/// Maximum pixel dimension (width or height) when decoding and laying out description images.
const MAX_DESCRIPTION_IMAGE_DIM: u32 = 640;
/// Gap between adjacent badges/images in a row.
const IMAGE_ROW_SPACING: i32 = 8;

pub struct DescriptionDialog {
    title: String,
    segments: Vec<DescriptionSegment>,
    images_loaded: bool,
    generation: u64,
    active_generation: Rc<Cell<u64>>,
    content_box: gtk::Box,
    /// Cached fetched results (`Some(img)` on success, `None` on failure) for the current view.
    fetched_images: HashMap<String, Option<DecodedImage>>,
    /// Maps an image URL to its placeholder slots (used for in-place updates when loading finishes).
    image_slots: HashMap<String, Vec<(gtk::Box, ImageRef)>>,
    /// Container widgets for multi-image groups so we can reflow rows cleanly once real widths arrive.
    image_groups: Vec<(gtk::Box, Vec<ImageRef>)>,
}

#[derive(Debug)]
pub enum DescriptionDialogInput {
    Show {
        title: String,
        body: String,
    },
    ImageLinkClicked(ImageRef),
    LoadImages,
    ImageLoaded {
        generation: u64,
        url: String,
        image: Option<DecodedImage>,
    },
    Close,
}

impl DescriptionDialog {
    fn rebuild_content(&mut self, sender: &ComponentSender<Self>) {
        while let Some(child) = self.content_box.first_child() {
            self.content_box.remove(&child);
        }
        self.image_slots.clear();
        self.image_groups.clear();

        let mut urls_to_fetch: Vec<String> = Vec::new();
        let mut seen_urls: HashSet<String> = HashSet::new();
        let mut new_image_slots: HashMap<String, Vec<(gtk::Box, ImageRef)>> = HashMap::new();
        let mut new_image_groups: Vec<(gtk::Box, Vec<ImageRef>)> = Vec::new();

        for segment in &self.segments {
            match segment {
                DescriptionSegment::Markup(markup) => {
                    let label = gtk::Label::builder()
                        .label(markup)
                        .use_markup(true)
                        .wrap(true)
                        .wrap_mode(gtk::pango::WrapMode::WordChar)
                        .halign(gtk::Align::Fill)
                        .valign(gtk::Align::Start)
                        .xalign(0.0)
                        .yalign(0.0)
                        .hexpand(true)
                        .selectable(true)
                        .can_focus(false)
                        .build();

                    label.connect_activate_link(|_lbl, uri| {
                        open_url(uri);
                        gtk::glib::Propagation::Stop
                    });

                    self.content_box.append(&label);
                }
                DescriptionSegment::HorizontalRule => {
                    let sep = gtk::Separator::builder()
                        .orientation(gtk::Orientation::Horizontal)
                        .css_classes(vec!["desc-separator".to_string()])
                        .build();
                    self.content_box.append(&sep);
                }
                DescriptionSegment::Images(images) => {
                    let group_box = gtk::Box::builder()
                        .orientation(gtk::Orientation::Vertical)
                        .spacing(IMAGE_ROW_SPACING)
                        .halign(gtk::Align::Start)
                        .build();

                    self.pack_image_group(
                        &group_box,
                        images,
                        sender,
                        &mut new_image_slots,
                        &mut seen_urls,
                        &mut urls_to_fetch,
                    );

                    if images.len() > 1 {
                        new_image_groups.push((group_box.clone(), images.clone()));
                    }

                    self.content_box.append(&group_box);
                }
            }
        }

        self.image_slots = new_image_slots;
        self.image_groups = new_image_groups;

        if self.images_loaded && !urls_to_fetch.is_empty() {
            let gen = self.generation;
            for url in urls_to_fetch {
                let s = sender.input_sender().clone();
                let url_for_msg = url.clone();
                fetch_image_with_limit_async(url, Some(MAX_DESCRIPTION_IMAGE_DIM), move |image| {
                    let _ = s.send(DescriptionDialogInput::ImageLoaded {
                        generation: gen,
                        url: url_for_msg,
                        image,
                    });
                });
            }
        }
    }

    fn pack_image_group(
        &self,
        group_box: &gtk::Box,
        images: &[ImageRef],
        sender: &ComponentSender<Self>,
        slots: &mut HashMap<String, Vec<(gtk::Box, ImageRef)>>,
        seen_urls: &mut HashSet<String>,
        urls_to_fetch: &mut Vec<String>,
    ) {
        while let Some(child) = group_box.first_child() {
            group_box.remove(&child);
        }

        let max_row_w = MAX_DESCRIPTION_IMAGE_DIM as i32;
        let mut current_row = new_image_row();
        let mut current_row_w = 0i32;

        for img_ref in images {
            let est_w = self.estimate_slot_width(img_ref);
            if current_row_w > 0 && current_row_w + IMAGE_ROW_SPACING + est_w > max_row_w {
                group_box.append(&current_row);
                current_row = new_image_row();
                current_row_w = 0;
            }

            let slot = self.build_image_slot(img_ref, sender);
            current_row.append(&slot);
            current_row_w += if current_row_w == 0 {
                est_w
            } else {
                IMAGE_ROW_SPACING + est_w
            };

            if self.images_loaded && !self.fetched_images.contains_key(&img_ref.image_url) {
                register_image_slot(slots, &slot, img_ref, seen_urls, urls_to_fetch);
            }
        }

        if current_row.first_child().is_some() {
            group_box.append(&current_row);
        }
    }

    fn estimate_slot_width(&self, img_ref: &ImageRef) -> i32 {
        if let Some(Some(decoded)) = self.fetched_images.get(&img_ref.image_url) {
            return scaled_dimensions(decoded.width, decoded.height, img_ref.width, img_ref.height).0;
        }
        // Compact pill width estimate (icon + text + small horizontal padding).
        ((img_ref.alt.chars().count() as i32) * 8 + 46).clamp(80, 320)
    }

    fn build_image_slot(&self, img_ref: &ImageRef, sender: &ComponentSender<Self>) -> gtk::Box {
        let slot = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();

        if self.images_loaded {
            if let Some(fetched) = self.fetched_images.get(&img_ref.image_url) {
                populate_single_slot(
                    &slot,
                    img_ref,
                    fetched.as_ref(),
                    &self.active_generation,
                    self.generation,
                );
            } else {
                let inner = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(6)
                    .margin_top(2)
                    .margin_bottom(2)
                    .build();

                let spinner = gtk::Spinner::new();
                spinner.start();
                inner.append(&spinner);

                let lbl = gtk::Label::builder()
                    .label(&format!("Loading {}…", img_ref.alt))
                    .css_classes(vec!["dim-label".to_string(), "caption".to_string()])
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(48)
                    .build();
                inner.append(&lbl);

                slot.append(&inner);
            }
        } else {
            let target_url = img_ref
                .link_url
                .as_deref()
                .unwrap_or(&img_ref.image_url);
            let tooltip = if let Some(ref link) = img_ref.link_url {
                format!("Image: {}\nLink: {}\nClick for options", img_ref.image_url, link)
            } else {
                format!("Image: {}\nClick for options", target_url)
            };

            let inner = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(6)
                .build();
            let icon = gtk::Image::from_icon_name("image-x-generic-symbolic");
            icon.set_pixel_size(14);
            inner.append(&icon);
            inner.append(
                &gtk::Label::builder()
                    .label(&img_ref.alt)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(48)
                    .build(),
            );

            let btn = gtk::Button::builder()
                .child(&inner)
                .has_frame(false)
                .tooltip_text(&tooltip)
                .css_classes(vec!["desc-image-link".to_string()])
                .halign(gtk::Align::Start)
                .valign(gtk::Align::Center)
                .build();
            btn.set_cursor_from_name(Some("pointer"));

            let img_clone = img_ref.clone();
            let s = sender.input_sender().clone();
            btn.connect_clicked(move |_| {
                let _ = s.send(DescriptionDialogInput::ImageLinkClicked(img_clone.clone()));
            });

            slot.append(&btn);
        }

        slot
    }

    fn populate_image_slots(
        &mut self,
        url: &str,
        image: Option<DecodedImage>,
        sender: &ComponentSender<Self>,
    ) {
        self.fetched_images.insert(url.to_string(), image.clone());

        if let Some(slots) = self.image_slots.remove(url) {
            for (slot, img_ref) in slots {
                populate_single_slot(
                    &slot,
                    &img_ref,
                    image.as_ref(),
                    &self.active_generation,
                    self.generation,
                );
            }
        }

        // Reflow any multi-image groups containing this URL so badges wrap accurately by real width.
        let groups_to_reflow: Vec<(gtk::Box, Vec<ImageRef>)> = self
            .image_groups
            .iter()
            .filter(|(_, imgs)| imgs.iter().any(|i| i.image_url == url))
            .cloned()
            .collect();

        if !groups_to_reflow.is_empty() {
            let mut dummy_seen = HashSet::new();
            let mut dummy_fetch = Vec::new();
            let mut updated_slots = std::mem::take(&mut self.image_slots);
            for (group_box, imgs) in &groups_to_reflow {
                // Remove stale slot pointers that belonged to this group before repacking.
                updated_slots.retain(|_, list| {
                    list.retain(|(s, _)| !s.is_ancestor(group_box));
                    !list.is_empty()
                });
                self.pack_image_group(
                    group_box,
                    imgs,
                    sender,
                    &mut updated_slots,
                    &mut dummy_seen,
                    &mut dummy_fetch,
                );
            }
            self.image_slots = updated_slots;
        }
    }

    fn show_external_image_dialog(
        &self,
        img_ref: ImageRef,
        sender: &ComponentSender<Self>,
        root: &adw::Dialog,
    ) {
        let open_target = img_ref
            .link_url
            .clone()
            .unwrap_or_else(|| img_ref.image_url.clone());

        let mut url_summary = format!("Image: {}", truncate_chars(&img_ref.image_url, 72));
        if let Some(ref link) = img_ref.link_url {
            if link != &img_ref.image_url {
                url_summary.push_str(&format!("\nLink: {}", truncate_chars(link, 72)));
            }
        }

        let body = format!(
            "External images come from third-party servers that can see your IP address and track views. Opening the link in your browser is safer.\n\n\
            Loaded images are limited to 10 MB (PNG, JPEG, WebP, GIF) over HTTPS.\n\n\
            {}",
            url_summary
        );

        let dialog = adw::AlertDialog::new(Some("External Image"), Some(&body));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("load", "Load Images");
        dialog.add_response("open", "Open Link in Browser");
        dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("open"));
        dialog.set_close_response("cancel");

        let s = sender.input_sender().clone();
        dialog.connect_response(None, move |_dlg, response| match response {
            "open" => open_url(&open_target),
            "load" => {
                let _ = s.send(DescriptionDialogInput::LoadImages);
            }
            _ => {}
        });

        dialog.present(Some(root));
    }
}

fn new_image_row() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(IMAGE_ROW_SPACING)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .build()
}

fn scaled_dimensions(
    width: i32,
    height: i32,
    hint_w: Option<u32>,
    hint_h: Option<u32>,
) -> (i32, i32) {
    let max_w = MAX_DESCRIPTION_IMAGE_DIM as f64;
    if width <= 0 || height <= 0 {
        return (1, 1);
    }
    let wf = width as f64;
    let hf = height as f64;
    let (mut target_w, mut target_h) = match (hint_w, hint_h) {
        (Some(hw), Some(hh)) => {
            let scale = (hw as f64 / wf).min(hh as f64 / hf).min(1.0);
            (wf * scale, hf * scale)
        }
        (Some(hw), None) => {
            let scale = (hw as f64 / wf).min(1.0);
            (wf * scale, hf * scale)
        }
        (None, Some(hh)) => {
            let scale = (hh as f64 / hf).min(1.0);
            (wf * scale, hf * scale)
        }
        (None, None) => (wf, hf),
    };
    if target_w > max_w {
        let scale = max_w / target_w;
        target_w *= scale;
        target_h *= scale;
    }
    (target_w.round().max(1.0) as i32, target_h.round().max(1.0) as i32)
}

fn populate_single_slot(
    slot: &gtk::Box,
    img_ref: &ImageRef,
    image: Option<&DecodedImage>,
    active_generation: &Rc<Cell<u64>>,
    generation: u64,
) {
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }

    if let Some(decoded) = image {
        let texture = decoded.to_texture();
        let (target_w, target_h) =
            scaled_dimensions(decoded.width, decoded.height, img_ref.width, img_ref.height);

        let picture = gtk::Picture::builder()
            .paintable(&texture)
            .can_shrink(true)
            .content_fit(gtk::ContentFit::Contain)
            .alternative_text(&img_ref.alt)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();
        picture.set_size_request(target_w, target_h);

        if let Some(anim_frames) = decoded.to_animation_textures() {
            start_gif_animation(
                &picture,
                Rc::new(anim_frames),
                Rc::clone(active_generation),
                generation,
            );
        }

        let target_url = img_ref
            .link_url
            .clone()
            .unwrap_or_else(|| img_ref.image_url.clone());
        let btn = gtk::Button::builder()
            .child(&picture)
            .has_frame(false)
            .tooltip_text(&format!("{}\nClick to open in browser", target_url))
            .css_classes(vec!["desc-image-btn".to_string()])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();
        btn.set_cursor_from_name(Some("pointer"));
        btn.connect_clicked(move |_| {
            open_url(&target_url);
        });

        slot.append(&btn);
    } else {
        let target_url = img_ref
            .link_url
            .clone()
            .unwrap_or_else(|| img_ref.image_url.clone());

        let inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .build();
        let icon = gtk::Image::from_icon_name("image-missing-symbolic");
        icon.set_pixel_size(14);
        inner.append(&icon);
        inner.append(
            &gtk::Label::builder()
                .label(&format!("{} (unavailable)", img_ref.alt))
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(48)
                .build(),
        );

        let btn = gtk::Button::builder()
            .child(&inner)
            .has_frame(false)
            .tooltip_text(&format!(
                "Could not load image (unsupported format, blocked, or failed to fetch).\nClick to open in browser: {}",
                target_url
            ))
            .css_classes(vec!["desc-image-link".to_string()])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();
        btn.set_cursor_from_name(Some("pointer"));
        btn.connect_clicked(move |_| {
            open_url(&target_url);
        });

        slot.append(&btn);
    }
}

fn start_gif_animation(
    picture: &gtk::Picture,
    frames: Rc<Vec<(gtk::gdk::Texture, u32)>>,
    active_generation: Rc<Cell<u64>>,
    generation: u64,
) {
    fn schedule_next(
        pic_weak: gtk::glib::WeakRef<gtk::Picture>,
        frames: Rc<Vec<(gtk::gdk::Texture, u32)>>,
        idx: usize,
        active_generation: Rc<Cell<u64>>,
        generation: u64,
    ) {
        let delay = frames[idx].1;
        gtk::glib::timeout_add_local_once(Duration::from_millis(delay as u64), move || {
            if active_generation.get() != generation {
                return;
            }
            let Some(pic) = pic_weak.upgrade() else {
                return;
            };
            let next_idx = (idx + 1) % frames.len();
            pic.set_paintable(Some(&frames[next_idx].0));
            schedule_next(pic_weak, frames, next_idx, active_generation, generation);
        });
    }

    schedule_next(picture.downgrade(), frames, 0, active_generation, generation);
}

fn register_image_slot(
    slots: &mut HashMap<String, Vec<(gtk::Box, ImageRef)>>,
    slot: &gtk::Box,
    img_ref: &ImageRef,
    seen_urls: &mut HashSet<String>,
    urls_to_fetch: &mut Vec<String>,
) {
    slots
        .entry(img_ref.image_url.clone())
        .or_default()
        .push((slot.clone(), img_ref.clone()));
    if seen_urls.insert(img_ref.image_url.clone()) {
        urls_to_fetch.push(img_ref.image_url.clone());
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", prefix)
    } else {
        prefix
    }
}

#[relm4::component(pub)]
impl Component for DescriptionDialog {
    type Init = ();
    type Input = DescriptionDialogInput;
    type Output = ();
    type CommandOutput = ();

    view! {
        adw::Dialog {
            #[watch]
            set_title: &model.title,
            set_content_width: 700,
            set_content_height: 550,
            set_can_close: true,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    #[wrap(Some)]
                    set_title_widget = &adw::WindowTitle {
                        #[watch]
                        set_title: &model.title,
                        set_subtitle: "Detailed Description",
                    },
                },

                #[wrap(Some)]
                set_content = &gtk::ScrolledWindow {
                    set_hscrollbar_policy: gtk::PolicyType::Never,
                    set_vscrollbar_policy: gtk::PolicyType::Automatic,

                    #[local_ref]
                    content_box -> gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 10,
                        set_margin_all: 20,
                    }
                }
            }
        }
    }

    fn init(_init: (), root: Self::Root, _sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let content_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let model = DescriptionDialog {
            title: String::new(),
            segments: Vec::new(),
            images_loaded: false,
            generation: 0,
            active_generation: Rc::new(Cell::new(0)),
            content_box: content_box.clone(),
            fetched_images: HashMap::new(),
            image_slots: HashMap::new(),
            image_groups: Vec::new(),
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            DescriptionDialogInput::Show { title, body } => {
                self.generation = self.generation.wrapping_add(1);
                self.active_generation.set(self.generation);
                self.title = title;
                self.segments = parse_markdown_segments(&body);
                self.images_loaded = auto_load_external_images();
                self.fetched_images.clear();
                self.rebuild_content(&sender);
            }
            DescriptionDialogInput::ImageLinkClicked(img_ref) => {
                self.show_external_image_dialog(img_ref, &sender, root);
            }
            DescriptionDialogInput::LoadImages => {
                if !self.images_loaded {
                    self.images_loaded = true;
                    self.rebuild_content(&sender);
                }
            }
            DescriptionDialogInput::ImageLoaded {
                generation,
                url,
                image,
            } => {
                if generation == self.generation {
                    self.populate_image_slots(&url, image, &sender);
                }
            }
            DescriptionDialogInput::Close => {
                self.generation = self.generation.wrapping_add(1);
                self.active_generation.set(self.generation);
                root.close();
            }
        }
    }
}
