use crate::frontend::utils::file::is_safe_http_url;
use crate::frontend::utils::format::escape_pango;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    pub alt: String,
    pub image_url: String,
    pub link_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescriptionSegment {
    /// Balanced Pango markup rendered in a `gtk::Label`.
    Markup(String),
    /// One or more images/badges rendered as clickable placeholders until approved,
    /// then loaded into `gtk::Picture` widgets.
    Images(Vec<ImageRef>),
    /// Horizontal divider rendered as a native `gtk::Separator`.
    HorizontalRule,
}

/// Converts Markdown (with common embedded HTML used by Modrinth project pages)
/// into safe, balanced Pango markup suitable for a `gtk::Label` with `use_markup = true`.
pub fn markdown_to_pango(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut converter = Converter::new(false);
    converter.convert(&normalized);
    converter.finish()
}

/// Converts Markdown/HTML into alternating Pango markup and image segments so the UI
/// can render images separately as click-to-load widgets without breaking Pango markup.
pub fn parse_markdown_segments(input: &str) -> Vec<DescriptionSegment> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut converter = Converter::new(true);
    converter.convert(&normalized);
    converter.finish_segments()
}

#[derive(Clone, Debug)]
struct OpenTag {
    /// Logical tag key used to match opening/closing tags (e.g. "code" vs "heading").
    kind: String,
    /// Actual Pango markup element name to emit on close (e.g. "span", "b", "i", "a").
    pango_name: String,
    /// Raw attributes so reopened overlapping tags keep their styling.
    attrs: String,
}

#[derive(Default)]
struct TagBalancer {
    stack: Vec<OpenTag>,
}

impl TagBalancer {
    fn new() -> Self {
        Self::default()
    }

    fn open(&mut self, kind: &str, pango_name: &str, attrs: &str) -> String {
        // Pango forbids nested <a> tags.
        if pango_name == "a" && self.has_pango_name("a") {
            return String::new();
        }
        self.stack.push(OpenTag {
            kind: kind.to_string(),
            pango_name: pango_name.to_string(),
            attrs: attrs.to_string(),
        });
        if attrs.is_empty() {
            format!("<{}>", pango_name)
        } else {
            format!("<{} {}>", pango_name, attrs)
        }
    }

    fn has_pango_name(&self, name: &str) -> bool {
        self.stack.iter().any(|t| t.pango_name == name)
    }

    fn close(&mut self, kind: &str) -> String {
        let Some(pos) = self.stack.iter().rposition(|t| t.kind == kind) else {
            return String::new();
        };

        let mut out = String::new();
        let mut to_reopen: Vec<OpenTag> = Vec::new();
        while self.stack.len() > pos {
            let tag = self.stack.pop().unwrap();
            out.push_str(&format!("</{}>", tag.pango_name));
            if tag.kind != kind {
                to_reopen.push(tag);
            }
        }
        for tag in to_reopen.into_iter().rev() {
            if tag.attrs.is_empty() {
                out.push_str(&format!("<{}>", tag.pango_name));
            } else {
                out.push_str(&format!("<{} {}>", tag.pango_name, tag.attrs));
            }
            self.stack.push(tag);
        }
        out
    }

    fn close_all(&mut self) -> String {
        let mut out = String::new();
        while let Some(tag) = self.stack.pop() {
            out.push_str(&format!("</{}>", tag.pango_name));
        }
        out
    }
}

#[derive(Clone, Copy, Debug)]
enum ListKind {
    Unordered,
    Ordered(usize),
}

struct Converter {
    out: String,
    balancer: TagBalancer,
    /// Tracks how many <a> tags are logically open (including skipped nested/unsafe ones)
    /// so closing `</a>` pairs properly without prematurely closing an outer link.
    html_link_stack: Vec<bool>,
    /// Tracks the active outer link URL (from Markdown `[...](url)` or HTML `<a href="url">`)
    /// so badge images can keep their click-through target URL.
    link_url_stack: Vec<Option<String>>,
    list_stack: Vec<ListKind>,
    in_pre: bool,
    in_comment: bool,
    skip_until_close: Option<&'static str>,
    in_summary: bool,
    segment_mode: bool,
    flush_count: usize,
    segments: Vec<DescriptionSegment>,
}

impl Converter {
    fn new(segment_mode: bool) -> Self {
        Self {
            out: String::new(),
            balancer: TagBalancer::new(),
            html_link_stack: Vec::new(),
            link_url_stack: Vec::new(),
            list_stack: Vec::new(),
            in_pre: false,
            in_comment: false,
            skip_until_close: None,
            in_summary: false,
            segment_mode,
            flush_count: 0,
            segments: Vec::new(),
        }
    }

    fn convert(&mut self, input: &str) {
        let lines: Vec<&str> = input.split('\n').collect();
        let mut i = 0;

        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();

            // Inside a multi-line HTML comment or <script>/<style> block — scan forward safely.
            if self.in_comment || self.skip_until_close.is_some() {
                self.parse_inline_and_html(line);
                i += 1;
                continue;
            }

            // Inside an HTML <pre> block — emit verbatim until </pre>.
            if self.in_pre {
                self.parse_pre_line(line);
                self.out.push('\n');
                i += 1;
                continue;
            }

            // Fenced code blocks (``` or ~~~)
            if let Some(fence) = parse_fence_marker(trimmed) {
                let mut code_lines = Vec::new();
                i += 1;
                while i < lines.len() {
                    if is_closing_fence(lines[i].trim(), fence) {
                        i += 1;
                        break;
                    }
                    code_lines.push(lines[i]);
                    i += 1;
                }
                self.ensure_block_break(1);
                self.emit_code_block(&code_lines.join("\n"));
                self.out.push('\n');
                continue;
            }

            // Blank line closes inline markdown emphasis? We close dangling block markup only on blank lines
            // when no HTML block formatting spans across paragraphs.
            if trimmed.is_empty() {
                self.ensure_block_break(2);
                i += 1;
                continue;
            }

            // Horizontal rules: ---, ***, ___ (only if no open HTML tag like <b>)
            if is_horizontal_rule(trimmed) {
                self.ensure_block_break(1);
                self.emit_horizontal_rule();
                self.out.push('\n');
                i += 1;
                continue;
            }

            // Markdown headings (# to ######)
            if let Some((level, content)) = parse_md_heading(trimmed) {
                self.ensure_block_break(2);
                self.emit_heading_open(level);
                self.parse_inline_and_html(content);
                self.out.push_str(&self.balancer.close(&format!("h{}", level)));
                self.ensure_block_break(2);
                i += 1;
                continue;
            }

            // Blockquote lines (> ...)
            if let Some(content) = parse_blockquote_line(trimmed) {
                self.ensure_block_break(1);
                self.out.push_str(&self.balancer.open("quote_bar", "span", "alpha=\"50%\""));
                self.out.push_str("▎");
                self.out.push_str(&self.balancer.close("quote_bar"));
                self.out.push(' ');
                self.parse_inline_and_html(content);
                self.out.push('\n');
                i += 1;
                continue;
            }

            // Markdown table detection (header row followed by |---|---| separator)
            if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
                self.ensure_block_break(2);
                let header_cells = split_table_row(trimmed);
                self.emit_table_row(&header_cells, true);
                i += 2; // skip header + separator
                while i < lines.len() {
                    let row_trimmed = lines[i].trim();
                    if row_trimmed.is_empty() || !row_trimmed.contains('|') {
                        break;
                    }
                    let cells = split_table_row(row_trimmed);
                    self.emit_table_row(&cells, false);
                    i += 1;
                }
                self.out.push('\n');
                continue;
            }

            // Unordered list items (-, *, +)
            if let Some((indent, content)) = parse_unordered_list_item(line) {
                let level = indent / 2;
                let pad = "  ".repeat(level);
                self.ensure_block_break(1);
                self.out.push_str(&format!("{}• ", pad));
                self.parse_inline_and_html(content);
                self.out.push('\n');
                i += 1;
                continue;
            }

            // Ordered list items (1. , 2) , ...)
            if let Some((indent, marker, content)) = parse_ordered_list_item(line) {
                let level = indent / 2;
                let pad = "  ".repeat(level);
                self.ensure_block_break(1);
                self.out.push_str(&format!("{}{}. ", pad, marker));
                self.parse_inline_and_html(content);
                self.out.push('\n');
                i += 1;
                continue;
            }

            // Regular line (may contain mixed HTML and inline Markdown)
            let before_len = self.out.len();
            let before_flushes = self.flush_count;
            let hard_break_spaces = line.ends_with("  ");
            let hard_break_backslash = line.ends_with('\\') && !line.ends_with("\\\\");
            let hard_break = hard_break_spaces || hard_break_backslash;
            let line_to_parse = if hard_break_backslash {
                &line[..line.len() - 1]
            } else if hard_break_spaces {
                line.trim_end()
            } else {
                line
            };
            let line_to_parse = if self.out.is_empty() || self.out.ends_with('\n') || self.out.ends_with(' ') {
                line_to_parse.trim_start()
            } else {
                line_to_parse
            };

            self.parse_inline_and_html(line_to_parse);

            if self.flush_count == before_flushes {
                if let Some(emitted) = self.out.get(before_len..) {
                    if emitted.trim().is_empty() {
                        self.out.truncate(before_len);
                    } else if !self.out.ends_with('\n') {
                        if hard_break {
                            self.out.push('\n');
                        } else if !self.out.ends_with(' ') {
                            self.out.push(' ');
                        }
                    }
                }
            } else if !self.out.trim().is_empty() && !self.out.ends_with('\n') {
                if hard_break {
                    self.out.push('\n');
                } else if !self.out.ends_with(' ') {
                    self.out.push(' ');
                }
            }
            i += 1;
        }
    }

    fn finish(mut self) -> String {
        self.out.push_str(&self.balancer.close_all());
        let cleaned = trim_anchor_whitespace(&self.out);
        collapse_excess_newlines(cleaned.trim_matches(|c| c == '\n' || c == ' '))
    }

    fn finish_segments(mut self) -> Vec<DescriptionSegment> {
        self.flush_markup_segment(false);
        self.segments
    }

    fn current_link_url(&self) -> Option<String> {
        self.link_url_stack.iter().rev().find_map(|u| u.clone())
    }

    /// Closes open tags temporarily, emits the accumulated markup if it has visible content,
    /// and optionally reopens the same tag stack for subsequent text.
    fn flush_markup_segment(&mut self, reopen: bool) {
        self.flush_count = self.flush_count.wrapping_add(1);
        let saved_stack = if reopen {
            self.balancer.stack.clone()
        } else {
            Vec::new()
        };
        let closing = self.balancer.close_all();
        self.out.push_str(&closing);

        let trimmed_anchors = trim_anchor_whitespace(&self.out);
        let cleaned = collapse_excess_newlines(trimmed_anchors.trim_matches(|c| c == '\n' || c == ' '));
        self.out.clear();

        if has_visible_markup_text(&cleaned) {
            self.segments.push(DescriptionSegment::Markup(cleaned));
        }

        if reopen {
            for tag in saved_stack {
                self.out.push_str(&self.balancer.open(&tag.kind, &tag.pango_name, &tag.attrs));
            }
        }
    }

    fn push_image_segment(&mut self, image: ImageRef) {
        let has_pending_text = has_visible_markup_text(&self.out);
        self.flush_markup_segment(true);

        if let Some(DescriptionSegment::Images(ref mut list)) = self.segments.last_mut() {
            if !has_pending_text {
                list.push(image);
                return;
            }
        }
        self.segments.push(DescriptionSegment::Images(vec![image]));
    }

    fn ensure_block_break(&mut self, min_newlines: usize) {
        if self.out.is_empty() {
            return;
        }
        let existing = self.out.chars().rev().take_while(|&c| c == '\n').count();
        if existing < min_newlines {
            for _ in 0..(min_newlines - existing) {
                self.out.push('\n');
            }
        }
    }

    fn emit_horizontal_rule(&mut self) {
        if self.segment_mode {
            self.flush_markup_segment(false);
            self.segments.push(DescriptionSegment::HorizontalRule);
            return;
        }
        self.out.push_str(&self.balancer.open("hr", "span", "alpha=\"35%\""));
        self.out.push_str("────────────────────────────────────────");
        self.out.push_str(&self.balancer.close("hr"));
    }

    fn emit_heading_open(&mut self, level: usize) {
        let attrs = match level {
            1 => "size=\"xx-large\" weight=\"bold\"",
            2 => "size=\"x-large\" weight=\"bold\"",
            3 => "size=\"large\" weight=\"bold\"",
            4 => "weight=\"bold\"",
            5 => "size=\"small\" weight=\"bold\"",
            _ => "size=\"x-small\" weight=\"bold\" alpha=\"85%\"",
        };
        let kind = format!("h{}", level);
        self.out.push_str(&self.balancer.open(&kind, "span", attrs));
    }

    fn emit_code_block(&mut self, code: &str) {
        let trimmed = code.trim_end_matches('\n');
        let escaped = escape_pango(trimmed);
        self.out.push_str(&self.balancer.open(
            "codeblock",
            "span",
            "font_family=\"monospace\" background=\"#888888\" bgalpha=\"14%\"",
        ));
        self.out.push_str(&escaped);
        self.out.push_str(&self.balancer.close("codeblock"));
    }

    fn emit_inline_code(&mut self, code: &str) {
        let escaped = escape_pango(code);
        self.out.push_str(&self.balancer.open(
            "inline_code",
            "span",
            "font_family=\"monospace\" background=\"#888888\" bgalpha=\"18%\"",
        ));
        self.out.push_str(&escaped);
        self.out.push_str(&self.balancer.close("inline_code"));
    }

    fn emit_table_row(&mut self, cells: &[&str], is_header: bool) {
        if is_header {
            self.out.push_str(&self.balancer.open("th", "b", ""));
        }
        for (idx, cell) in cells.iter().enumerate() {
            if idx > 0 {
                self.out.push_str(&self.balancer.open("tsep", "span", "alpha=\"40%\""));
                self.out.push_str("  │  ");
                self.out.push_str(&self.balancer.close("tsep"));
            }
            self.parse_inline_and_html(cell.trim());
        }
        if is_header {
            self.out.push_str(&self.balancer.close("th"));
        }
        self.out.push('\n');
    }

    fn parse_pre_line(&mut self, line: &str) {
        let mut rest = line;
        while let Some(lt) = rest.find('<') {
            let before = &rest[..lt];
            if !before.is_empty() {
                let decoded = decode_html_entities(before);
                self.out.push_str(&escape_pango(&decoded));
            }
            if let Some(gt_rel) = rest[lt..].find('>') {
                let tag = &rest[lt..=lt + gt_rel];
                if let Some((name, is_closing, _)) = parse_html_tag_header(tag) {
                    if name == "pre" && is_closing {
                        self.in_pre = false;
                        self.out.push_str(&self.balancer.close("pre"));
                        let after = &rest[lt + gt_rel + 1..];
                        if !after.is_empty() {
                            self.parse_inline_and_html(after);
                        }
                        return;
                    }
                    if name == "code" {
                        // Already inside monospace <pre>; ignore redundant inner <code> tags.
                        rest = &rest[lt + gt_rel + 1..];
                        continue;
                    }
                }
                let decoded = decode_html_entities(tag);
                self.out.push_str(&escape_pango(&decoded));
                rest = &rest[lt + gt_rel + 1..];
            } else {
                let decoded = decode_html_entities(&rest[lt..]);
                self.out.push_str(&escape_pango(&decoded));
                return;
            }
        }
        if !rest.is_empty() {
            let decoded = decode_html_entities(rest);
            self.out.push_str(&escape_pango(&decoded));
        }
    }

    fn parse_inline_and_html(&mut self, text: &str) {
        let mut pos = 0;
        let bytes = text.as_bytes();

        // Track inline markdown emphasis opened within this call so stray unmatched markers
        // can't leak across lines, while still allowing multi-segment tags across HTML tags.
        let mut open_inline_markers: Vec<&'static str> = Vec::new();

        while pos < text.len() {
            // Inside a multi-line HTML comment <!-- ... -->
            if self.in_comment {
                if let Some(end_rel) = text[pos..].find("-->") {
                    self.in_comment = false;
                    pos += end_rel + 3;
                    continue;
                }
                break;
            }

            // Skipping <script> or <style> contents
            if let Some(target) = self.skip_until_close {
                if let Some(lt_rel) = text[pos..].find('<') {
                    let lt = pos + lt_rel;
                    if let Some(gt_rel) = text[lt..].find('>') {
                        let tag = &text[lt..=lt + gt_rel];
                        if let Some((name, is_closing, _)) = parse_html_tag_header(tag) {
                            if is_closing && name == target {
                                self.skip_until_close = None;
                            }
                        }
                        pos = lt + gt_rel + 1;
                        continue;
                    }
                }
                break;
            }

            let ch = text[pos..].chars().next().unwrap();
            let ch_len = ch.len_utf8();

            // Backslash escape for Markdown punctuation
            if ch == '\\' && pos + 1 < text.len() {
                let next = text[pos + 1..].chars().next().unwrap();
                if matches!(
                    next,
                    '\\' | '*' | '_' | '`' | '[' | ']' | '(' | ')' | '<' | '>' | '~' | '#' | '|' | '!'
                ) {
                    self.out.push_str(&escape_pango(&next.to_string()));
                    pos += 1 + next.len_utf8();
                    continue;
                }
            }

            // HTML comment <!-- ... --> (may span multiple lines)
            if text[pos..].starts_with("<!--") {
                if let Some(end_rel) = text[pos + 4..].find("-->") {
                    pos += 4 + end_rel + 3;
                    continue;
                } else {
                    self.in_comment = true;
                    break;
                }
            }

            // HTML tag <...>
            if ch == '<' {
                if let Some(tag_end) = find_html_tag_end(text, pos) {
                    let tag = &text[pos..=tag_end];
                    if self.handle_html_tag(tag) {
                        pos = tag_end + 1;
                        continue;
                    }
                }
                // Literal '<' (e.g. "x < 5")
                self.out.push_str("&lt;");
                pos += 1;
                continue;
            }

            // Inline code span (`...` or ``...``)
            if ch == '`' {
                let tick_count = text[pos..].bytes().take_while(|&b| b == b'`').count();
                let search_start = pos + tick_count;
                if let Some(close_pos) = find_closing_backticks(text, search_start, tick_count) {
                    let mut code = &text[search_start..close_pos];
                    if code.len() >= 2 && code.starts_with(' ') && code.ends_with(' ') {
                        code = &code[1..code.len() - 1];
                    }
                    self.emit_inline_code(code);
                    pos = close_pos + tick_count;
                    continue;
                }
                for _ in 0..tick_count {
                    self.out.push('`');
                }
                pos += tick_count;
                continue;
            }

            // Markdown image: ![alt](url)
            if ch == '!' && pos + 1 < text.len() && bytes[pos + 1] == b'[' {
                if let Some((alt, url, end_pos)) = parse_md_link_or_image(text, pos + 1) {
                    self.emit_image(&alt, &url, None, None);
                    pos = end_pos;
                    continue;
                }
            }

            // Markdown link: [text](url) — handles badge images [![alt](img)](link) without nesting <a>!
            if ch == '[' {
                if let Some((label, url, end_pos)) = parse_md_link_or_image(text, pos) {
                    let decoded_url = decode_html_entities(&url);
                    let safe_url = is_safe_http_url(&decoded_url).then(|| decoded_url.clone());
                    let opened_link = !self.balancer.has_pango_name("a") && safe_url.is_some();
                    if opened_link {
                        let escaped_url = escape_pango(&decoded_url);
                        self.out.push_str(&self.balancer.open(
                            "md_a",
                            "a",
                            &format!("href=\"{}\"", escaped_url),
                        ));
                    }
                    self.link_url_stack.push(safe_url);
                    self.parse_inline_and_html(&label);
                    self.link_url_stack.pop();
                    if opened_link {
                        self.out.push_str(&self.balancer.close("md_a"));
                    }
                    pos = end_pos;
                    continue;
                }
            }

            // Strikethrough: ~~text~~
            if text[pos..].starts_with("~~") {
                if open_inline_markers.last() == Some(&"md_s") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_s"));
                    pos += 2;
                    continue;
                } else if has_closing_delimiter(&text[pos + 2..], "~~") {
                    open_inline_markers.push("md_s");
                    self.out.push_str(&self.balancer.open("md_s", "s", ""));
                    pos += 2;
                    continue;
                }
            }

            // Bold + Italic: ***text***
            if text[pos..].starts_with("***") {
                if open_inline_markers.last() == Some(&"md_bi") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_bi"));
                    self.out.push_str(&self.balancer.close("md_bb"));
                    pos += 3;
                    continue;
                } else if has_closing_delimiter(&text[pos + 3..], "***") {
                    open_inline_markers.push("md_bi");
                    self.out.push_str(&self.balancer.open("md_bb", "b", ""));
                    self.out.push_str(&self.balancer.open("md_bi", "i", ""));
                    pos += 3;
                    continue;
                }
            }

            // Bold: **text**
            if text[pos..].starts_with("**") {
                if open_inline_markers.last() == Some(&"md_b") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_b"));
                    pos += 2;
                    continue;
                } else if has_closing_delimiter(&text[pos + 2..], "**") {
                    open_inline_markers.push("md_b");
                    self.out.push_str(&self.balancer.open("md_b", "b", ""));
                    pos += 2;
                    continue;
                }
            }

            // Bold: __text__ (word-boundary guarded so snake_case isn't mangled)
            if text[pos..].starts_with("__") {
                let prev_alnum = pos > 0
                    && text[..pos]
                        .chars()
                        .last()
                        .map(|c| c.is_alphanumeric())
                        .unwrap_or(false);
                if open_inline_markers.last() == Some(&"md_ub") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_ub"));
                    pos += 2;
                    continue;
                } else if !prev_alnum && has_closing_underscore_delimiter(&text[pos + 2..], "__") {
                    open_inline_markers.push("md_ub");
                    self.out.push_str(&self.balancer.open("md_ub", "b", ""));
                    pos += 2;
                    continue;
                }
            }

            // Italic: *text*
            if ch == '*' {
                if open_inline_markers.last() == Some(&"md_i") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_i"));
                    pos += 1;
                    continue;
                } else if !text[pos + 1..].starts_with(' ') && has_single_star_close(&text[pos + 1..]) {
                    open_inline_markers.push("md_i");
                    self.out.push_str(&self.balancer.open("md_i", "i", ""));
                    pos += 1;
                    continue;
                }
            }

            // Italic: _text_ (word-boundary guarded so my_mod_name isn't mangled)
            if ch == '_' {
                let prev_alnum = pos > 0
                    && text[..pos]
                        .chars()
                        .last()
                        .map(|c| c.is_alphanumeric())
                        .unwrap_or(false);
                if open_inline_markers.last() == Some(&"md_ui") {
                    open_inline_markers.pop();
                    self.out.push_str(&self.balancer.close("md_ui"));
                    pos += 1;
                    continue;
                } else if !prev_alnum
                    && !text[pos + 1..].starts_with(' ')
                    && has_closing_underscore_delimiter(&text[pos + 1..], "_")
                {
                    open_inline_markers.push("md_ui");
                    self.out.push_str(&self.balancer.open("md_ui", "i", ""));
                    pos += 1;
                    continue;
                }
            }

            // HTML entity (&amp;, &nbsp;, &#39;, etc.)
            if ch == '&' {
                if let Some((decoded, consumed)) = parse_html_entity(&text[pos..]) {
                    self.out.push_str(&escape_pango(&decoded));
                    pos += consumed;
                    continue;
                }
                self.out.push_str("&amp;");
                pos += 1;
                continue;
            }

            // Ordinary character — escape once for Pango.
            self.out.push_str(&escape_pango(&text[pos..pos + ch_len]));
            pos += ch_len;
        }

        while let Some(marker) = open_inline_markers.pop() {
            if marker == "md_bi" {
                self.out.push_str(&self.balancer.close("md_bi"));
                self.out.push_str(&self.balancer.close("md_bb"));
            } else {
                self.out.push_str(&self.balancer.close(marker));
            }
        }
    }

    fn emit_image(&mut self, alt: &str, url: &str, width: Option<u32>, height: Option<u32>) {
        let decoded_alt = decode_html_entities(alt);
        let alt_text = decoded_alt.trim();
        let display = if alt_text.is_empty() {
            "Image"
        } else {
            alt_text
        };

        let decoded_url = decode_html_entities(url);
        if self.segment_mode && is_safe_http_url(&decoded_url) {
            let link_url = self.current_link_url();
            self.push_image_segment(ImageRef {
                alt: display.to_string(),
                image_url: decoded_url,
                link_url,
                width,
                height,
            });
            return;
        }

        // If already inside an <a> (e.g. a badge link [![alt](img)](link)),
        // don't wrap in a nested <a>.
        if !self.balancer.has_pango_name("a") && is_safe_http_url(&decoded_url) {
            let escaped_url = escape_pango(&decoded_url);
            self.out.push_str(&self.balancer.open(
                "img_a",
                "a",
                &format!("href=\"{}\"", escaped_url),
            ));
            self.out.push_str("🖼 ");
            self.out.push_str(&escape_pango(display));
            self.out.push_str(&self.balancer.close("img_a"));
        } else {
            self.out.push_str("🖼 ");
            self.out.push_str(&escape_pango(display));
        }
    }

    /// Handles a recognized HTML tag. Returns `true` if the tag was consumed,
    /// or `false` if `<...>` was not a valid HTML tag (so `<` is treated as literal text).
    fn handle_html_tag(&mut self, tag: &str) -> bool {
        let Some((name, is_closing, attrs)) = parse_html_tag_header(tag) else {
            return false;
        };

        match name.as_str() {
            "script" => {
                if !is_closing {
                    self.skip_until_close = Some("script");
                }
            }
            "style" => {
                if !is_closing {
                    self.skip_until_close = Some("style");
                }
            }
            "br" => {
                self.out.push('\n');
            }
            "hr" => {
                self.ensure_block_break(1);
                self.emit_horizontal_rule();
                self.out.push('\n');
            }
            "p" | "div" | "center" | "section" | "article" | "header" | "footer" => {
                if is_closing {
                    self.ensure_block_break(2);
                } else {
                    self.ensure_block_break(1);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = name[1..].parse::<usize>().unwrap_or(4);
                let kind = format!("h{}", level);
                if is_closing {
                    self.out.push_str(&self.balancer.close(&kind));
                    self.ensure_block_break(2);
                } else {
                    self.ensure_block_break(2);
                    self.emit_heading_open(level);
                }
            }
            "strong" | "b" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_b"));
                } else {
                    self.out.push_str(&self.balancer.open("html_b", "b", ""));
                }
            }
            "em" | "i" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_i"));
                } else {
                    self.out.push_str(&self.balancer.open("html_i", "i", ""));
                }
            }
            "del" | "s" | "strike" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_s"));
                } else {
                    self.out.push_str(&self.balancer.open("html_s", "s", ""));
                }
            }
            "u" | "ins" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_u"));
                } else {
                    self.out.push_str(&self.balancer.open("html_u", "u", ""));
                }
            }
            "sub" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_sub"));
                } else {
                    self.out.push_str(&self.balancer.open("html_sub", "sub", ""));
                }
            }
            "sup" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_sup"));
                } else {
                    self.out.push_str(&self.balancer.open("html_sup", "sup", ""));
                }
            }
            "small" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_small"));
                } else {
                    self.out.push_str(&self.balancer.open("html_small", "small", ""));
                }
            }
            "code" | "kbd" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_code"));
                } else {
                    self.out.push_str(&self.balancer.open(
                        "html_code",
                        "span",
                        "font_family=\"monospace\" background=\"#888888\" bgalpha=\"18%\"",
                    ));
                }
            }
            "pre" => {
                if is_closing {
                    self.in_pre = false;
                    self.out.push_str(&self.balancer.close("pre"));
                    self.ensure_block_break(1);
                } else {
                    self.ensure_block_break(1);
                    self.in_pre = true;
                    self.out.push_str(&self.balancer.open(
                        "pre",
                        "span",
                        "font_family=\"monospace\" background=\"#888888\" bgalpha=\"14%\"",
                    ));
                }
            }
            "blockquote" => {
                if is_closing {
                    self.out.push_str(&self.balancer.close("html_quote"));
                    self.ensure_block_break(2);
                } else {
                    self.ensure_block_break(1);
                    self.out.push_str(&self.balancer.open("quote_bar", "span", "alpha=\"50%\""));
                    self.out.push_str("▎");
                    self.out.push_str(&self.balancer.close("quote_bar"));
                    self.out.push(' ');
                    self.out.push_str(&self.balancer.open("html_quote", "i", ""));
                }
            }
            "ul" => {
                if is_closing {
                    self.list_stack.pop();
                    self.ensure_block_break(1);
                } else {
                    self.ensure_block_break(1);
                    self.list_stack.push(ListKind::Unordered);
                }
            }
            "ol" => {
                if is_closing {
                    self.list_stack.pop();
                    self.ensure_block_break(1);
                } else {
                    self.ensure_block_break(1);
                    let start = get_html_attr(attrs, "start")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1);
                    self.list_stack.push(ListKind::Ordered(start));
                }
            }
            "li" => {
                if is_closing {
                    self.ensure_block_break(1);
                } else {
                    self.ensure_block_break(1);
                    let depth = self.list_stack.len().saturating_sub(1);
                    let pad = "  ".repeat(depth);
                    let prefix = match self.list_stack.last_mut() {
                        Some(ListKind::Ordered(n)) => {
                            let cur = *n;
                            *n += 1;
                            format!("{}{}. ", pad, cur)
                        }
                        _ => format!("{}• ", pad),
                    };
                    self.out.push_str(&prefix);
                }
            }
            "details" => {
                if is_closing {
                    self.ensure_block_break(2);
                } else {
                    self.ensure_block_break(1);
                }
            }
            "summary" => {
                if is_closing {
                    if self.in_summary {
                        self.out.push_str(&self.balancer.close("summary"));
                        self.in_summary = false;
                    }
                    self.ensure_block_break(1);
                } else {
                    self.ensure_block_break(1);
                    self.in_summary = true;
                    self.out.push_str(&self.balancer.open("summary", "b", ""));
                    self.out.push_str("▸ ");
                }
            }
            "a" => {
                if is_closing {
                    if let Some(was_opened) = self.html_link_stack.pop() {
                        self.link_url_stack.pop();
                        if was_opened {
                            self.out.push_str(&self.balancer.close("html_a"));
                        }
                    }
                } else {
                    let href = get_html_attr(attrs, "href")
                        .map(|raw| decode_html_entities(&raw))
                        .filter(|u| is_safe_http_url(u));
                    let can_open = !self.balancer.has_pango_name("a") && href.is_some();
                    if can_open {
                        let escaped_url = escape_pango(href.as_deref().unwrap());
                        self.out.push_str(&self.balancer.open(
                            "html_a",
                            "a",
                            &format!("href=\"{}\"", escaped_url),
                        ));
                        self.html_link_stack.push(true);
                    } else {
                        self.html_link_stack.push(false);
                    }
                    self.link_url_stack.push(href);
                }
            }
            "img" => {
                if !is_closing {
                    let alt = get_html_attr(attrs, "alt").unwrap_or_default();
                    let src = get_html_attr(attrs, "src").unwrap_or_default();
                    let width = parse_html_dim_attr(attrs, "width");
                    let height = parse_html_dim_attr(attrs, "height");
                    // In plain markup mode, avoid emitting noisy "🖼 Image" for empty-alt images inside links.
                    if !self.segment_mode && alt.trim().is_empty() && self.balancer.has_pango_name("a") {
                        return true;
                    }
                    self.emit_image(&alt, &src, width, height);
                }
            }
            "tr" => {
                if is_closing {
                    self.ensure_block_break(1);
                }
            }
            "td" | "th" => {
                if is_closing {
                    self.out.push_str("  ");
                }
            }
            "span" | "font" | "picture" | "source" | "table" | "thead" | "tbody" | "tfoot"
            | "colgroup" | "col" | "figure" | "figcaption" | "iframe" | "video" | "audio"
            | "svg" | "path" | "button" | "label" | "input" | "form" | "meta" | "link" => {
                // Intentionally stripped (inner text is preserved for non-void elements).
            }
            _ => {
                // Unknown angle-bracketed text like `<player>` or `<version>` is safer as literal text.
                return false;
            }
        }

        true
    }
}

// ---------------------------------------------------------------------------
// Block & Inline Helpers
// ---------------------------------------------------------------------------

fn parse_fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, (fence_char, min_len): (char, usize)) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker = None;
    let mut count = 0;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => marker = Some(ch),
                Some(m) if m != ch => return false,
                _ => {}
            }
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

fn parse_md_heading(trimmed: &str) -> Option<(usize, &str)> {
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&level) {
        let rest = &trimmed[level..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let mut content = rest.trim();
            // Strip optional closing ATX hashes: `## Title ##`
            if let Some(without_hashes) = content.strip_suffix('#') {
                let candidate = without_hashes.trim_end_matches('#');
                if candidate.ends_with(' ') || candidate.ends_with('\t') {
                    content = candidate.trim_end();
                }
            }
            return Some((level, content));
        }
    }
    None
}

fn parse_blockquote_line(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn parse_unordered_list_item(line: &str) -> Option<(usize, &str)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    let trimmed = &line[indent..];
    for prefix in ["- ", "* ", "+ "] {
        if let Some(content) = trimmed.strip_prefix(prefix) {
            return Some((indent, content));
        }
    }
    None
}

fn parse_ordered_list_item(line: &str) -> Option<(usize, &str, &str)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    let trimmed = &line[indent..];
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > 6 {
        return None;
    }
    let after_digits = &trimmed[digits..];
    if let Some(content) = after_digits.strip_prefix(". ").or_else(|| after_digits.strip_prefix(") ")) {
        return Some((indent, &trimmed[..digits], content));
    }
    None
}

fn is_table_separator(trimmed: &str) -> bool {
    let stripped = trimmed.trim_matches('|').trim();
    if stripped.is_empty() || !stripped.contains('-') {
        return false;
    }
    stripped.split('|').all(|cell| {
        let c = cell.trim().trim_start_matches(':').trim_end_matches(':');
        !c.is_empty() && c.bytes().all(|b| b == b'-')
    })
}

fn split_table_row(trimmed: &str) -> Vec<&str> {
    trimmed
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .collect()
}

fn find_closing_backticks(text: &str, start: usize, count: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if run == count {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// Parses `[label](url)` or `[label](url "title")` starting at `[`.
fn parse_md_link_or_image(text: &str, open_bracket: usize) -> Option<(String, String, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(open_bracket) != Some(&b'[') {
        return None;
    }

    let mut depth = 1usize;
    let mut i = open_bracket + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if depth != 0 || bytes.get(i + 1) != Some(&b'(') {
        return None;
    }

    let label = text[open_bracket + 1..i].to_string();
    let url_start = i + 2;
    let mut paren_depth = 1usize;
    let mut j = url_start;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'(' => {
                paren_depth += 1;
                j += 1;
            }
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    break;
                }
                j += 1;
            }
            _ => j += 1,
        }
    }
    if paren_depth != 0 {
        return None;
    }

    let raw_target = text[url_start..j].trim();
    // Strip optional title after whitespace: `url "title"` or `url 'title'`
    let url = if let Some(stripped) = raw_target.strip_prefix('<') {
        stripped.split('>').next().unwrap_or(raw_target)
    } else {
        raw_target.split_whitespace().next().unwrap_or(raw_target)
    };

    Some((label, url.to_string(), j + 1))
}

fn has_closing_delimiter(rest: &str, delim: &str) -> bool {
    if rest.starts_with(' ') || rest.is_empty() {
        return false;
    }
    let mut i = 0;
    while i < rest.len() {
        let ch = rest[i..].chars().next().unwrap();
        if ch == '\\' {
            i += 1 + rest[i + 1..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            continue;
        }
        if rest[i..].starts_with(delim) {
            return i > 0;
        }
        i += ch.len_utf8();
    }
    false
}

fn has_closing_underscore_delimiter(rest: &str, delim: &str) -> bool {
    if rest.is_empty() {
        return false;
    }
    let mut i = 0;
    while i < rest.len() {
        let ch = rest[i..].chars().next().unwrap();
        if ch == '\\' {
            i += 1 + rest[i + 1..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            continue;
        }
        if rest[i..].starts_with(delim) && i > 0 {
            let after = i + delim.len();
            let next_alnum = rest[after..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
            let prev_space = rest[..i]
                .chars()
                .last()
                .map(|c| c.is_whitespace())
                .unwrap_or(false);
            if !next_alnum && !prev_space {
                return true;
            }
        }
        i += ch.len_utf8();
    }
    false
}

fn has_single_star_close(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'*' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'*').count();
            if run == 1 && i > 0 {
                let prev = rest[..i].chars().last().unwrap_or(' ');
                if !prev.is_whitespace() {
                    return true;
                }
            }
            i += run;
            continue;
        }
        i += 1;
    }
    false
}

// ---------------------------------------------------------------------------
// HTML Tag & Entity Helpers
// ---------------------------------------------------------------------------

/// Finds the closing `>` of an HTML tag starting at `start`, ignoring `>` inside quotes.
fn find_html_tag_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
        i += 1;
    }
    None
}

/// Parses an HTML tag like `<a href="...">` or `</strong>` into `(lowercased_name, is_closing, raw_attrs)`.
fn parse_html_tag_header(tag: &str) -> Option<(String, bool, &str)> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
        return None;
    }
    let (is_closing, rest) = if let Some(after_slash) = inner.strip_prefix('/') {
        (true, after_slash.trim_start())
    } else {
        (false, inner)
    };
    let name_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if name_len == 0 {
        return None;
    }
    let name = rest[..name_len].to_ascii_lowercase();
    let after_name = &rest[name_len..];
    if let Some(first) = after_name.chars().next() {
        if !first.is_whitespace() && first != '/' {
            return None;
        }
    }
    let attrs = after_name.trim_end_matches('/').trim();
    Some((name, is_closing, attrs))
}

/// Extracts an HTML attribute value (quoted with `"`, `'`, or unquoted) case-insensitively.
fn get_html_attr(attrs: &str, target: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = &attrs[name_start..i];

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1; // skip '='
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = &attrs[val_start..i];
            if i < bytes.len() {
                i += 1; // skip closing quote
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &attrs[val_start..i]
        };

        if name.eq_ignore_ascii_case(target) {
            return Some(value.to_string());
        }
    }

    None
}

fn parse_html_entity(s: &str) -> Option<(String, usize)> {
    let rest = s.strip_prefix('&')?;
    let semi = rest.find(';')?;
    if semi == 0 || semi > 12 {
        return None;
    }
    let entity = &rest[..semi];
    let decoded = if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        char::from_u32(code)?.to_string()
    } else if let Some(dec) = entity.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        char::from_u32(code)?.to_string()
    } else {
        match entity {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => " ",
            "ndash" => "–",
            "mdash" => "—",
            "hellip" => "…",
            "copy" => "©",
            "reg" => "®",
            "trade" => "™",
            "bull" => "•",
            "middot" => "·",
            "times" => "×",
            "laquo" => "«",
            "raquo" => "»",
            "lsquo" => "‘",
            "rsquo" => "’",
            "ldquo" => "“",
            "rdquo" => "”",
            _ => return None,
        }
        .to_string()
    };
    Some((decoded, semi + 2))
}

fn decode_html_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        if text.as_bytes()[pos] == b'&' {
            if let Some((decoded, consumed)) = parse_html_entity(&text[pos..]) {
                out.push_str(&decoded);
                pos += consumed;
                continue;
            }
        }
        let ch = text[pos..].chars().next().unwrap();
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

fn parse_html_dim_attr(attrs: &str, name: &str) -> Option<u32> {
    let raw = get_html_attr(attrs, name)?;
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.ends_with('%') {
        return None;
    }
    let num_str = trimmed.strip_suffix("px").unwrap_or(&trimmed).trim();
    let val = num_str.parse::<u32>().ok()?;
    if val == 0 || val > 4096 {
        None
    } else {
        Some(val)
    }
}

/// Moves leading/trailing whitespace outside `<a ...>...</a>` tags and drops empty
/// whitespace-only anchors so GTK does not render stray green underline dashes.
fn trim_anchor_whitespace(markup: &str) -> String {
    if !markup.contains("<a ") {
        return markup.to_string();
    }
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;

    while let Some(open_start) = rest.find("<a ") {
        out.push_str(&rest[..open_start]);
        let after_open = &rest[open_start..];
        let Some(open_end) = after_open.find('>') else {
            out.push_str(after_open);
            return out;
        };
        let open_tag = &after_open[..=open_end];
        let inner_start = &after_open[open_end + 1..];
        let Some(close_pos) = inner_start.find("</a>") else {
            out.push_str(after_open);
            return out;
        };
        let inner = &inner_start[..close_pos];
        let after_close = &inner_start[close_pos + 4..];

        let leading_len = inner
            .char_indices()
            .find(|&(_, c)| !c.is_whitespace())
            .map(|(i, _)| i)
            .unwrap_or(inner.len());
        let leading = &inner[..leading_len];
        let after_leading = &inner[leading_len..];

        if after_leading.is_empty() {
            // Pure whitespace inside <a>...</a> — drop the anchor tags, preserve newlines only.
            for ch in leading.chars() {
                if ch == '\n' {
                    out.push('\n');
                }
            }
        } else {
            let trimmed_inner = after_leading.trim_end();
            let trailing = &after_leading[trimmed_inner.len()..];
            out.push_str(leading);
            out.push_str(open_tag);
            out.push_str(trimmed_inner);
            out.push_str("</a>");
            out.push_str(trailing);
        }

        rest = after_close;
    }

    out.push_str(rest);
    out
}

fn has_visible_markup_text(markup: &str) -> bool {
    let mut in_tag = false;
    for ch in markup.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag && !c.is_whitespace() => return true,
            _ => {}
        }
    }
    false
}

fn collapse_excess_newlines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut newlines = 0;
    for ch in s.chars() {
        if ch == '\n' {
            while out.ends_with(' ') {
                out.pop();
            }
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
        } else {
            newlines = 0;
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_preserve_span_markup() {
        let out = markdown_to_pango("# Title\n## Subtitle\n### Small");
        assert!(out.contains("<span size=\"xx-large\" weight=\"bold\">Title</span>"));
        assert!(out.contains("<span size=\"x-large\" weight=\"bold\">Subtitle</span>"));
        assert!(out.contains("<span size=\"large\" weight=\"bold\">Small</span>"));
    }

    #[test]
    fn html_closing_tags_properly_close() {
        let out = markdown_to_pango("<strong>Bold</strong> and <em>Italic</em> and <code>Code</code> plain");
        assert!(out.contains("<b>Bold</b>"));
        assert!(out.contains("<i>Italic</i>"));
        assert!(out.contains("font_family=\"monospace\""));
        assert!(out.ends_with("</span> plain"));
    }

    #[test]
    fn tag_matching_does_not_confuse_prefixes() {
        let out = markdown_to_pango("<blockquote>Quote</blockquote><p>Para</p><pre>Pre</pre>");
        assert!(!out.contains("<b>Quote"));
        assert!(out.contains("▎"));
        assert!(out.contains("<i>Quote</i>"));
        assert!(out.contains("font_family=\"monospace\""));
        assert!(out.contains("Pre</span>"));
    }

    #[test]
    fn code_blocks_are_not_double_escaped_or_stripped() {
        let out = markdown_to_pango("```xml\n<tag attr=\"1\">a & b</tag>\n```");
        assert!(out.contains("font_family=\"monospace\""));
        assert!(out.contains("&lt;tag attr=&quot;1&quot;&gt;a &amp; b&lt;/tag&gt;"));
        assert!(!out.contains("&amp;lt;"));
        assert!(!out.contains("&amp;amp;"));
    }

    #[test]
    fn links_and_query_params_are_escaped_once() {
        let out = markdown_to_pango("[Mod & More](https://example.com/?a=1&b=2)");
        assert_eq!(
            out,
            "<a href=\"https://example.com/?a=1&amp;b=2\">Mod &amp; More</a>"
        );
    }

    #[test]
    fn badges_do_not_produce_nested_anchors() {
        let out = markdown_to_pango("[![Discord](https://img.shields.io/badge/discord-chat)](https://discord.gg/abc)");
        assert_eq!(out.matches("<a ").count(), 1);
        assert_eq!(out.matches("</a>").count(), 1);
        assert!(out.contains("href=\"https://discord.gg/abc\""));
        assert!(out.contains("Discord"));
    }

    #[test]
    fn unsafe_urls_do_not_become_links() {
        let out = markdown_to_pango("[Bad](javascript:alert(1)) <a href=\"file:///etc/passwd\">No</a>");
        assert!(!out.contains("<a "));
        assert!(out.contains("Bad"));
        assert!(out.contains("No"));
    }

    #[test]
    fn html_entities_decoded_then_escaped_once() {
        let out = markdown_to_pango("A &amp; B &nbsp; &lt;C&gt;");
        assert_eq!(out, "A &amp; B   &lt;C&gt;");
    }

    #[test]
    fn snake_case_is_not_italicized() {
        let out = markdown_to_pango("mod_loader_version and _italic_");
        assert!(out.contains("mod_loader_version"));
        assert!(out.contains("<i>italic</i>"));
    }

    #[test]
    fn markdown_table_and_lists_render() {
        let out = markdown_to_pango("- Item 1\n- Item 2\n\n1. First\n2. Second\n\n| A | B |\n|---|---|\n| 1 | 2 |");
        assert!(out.contains("• Item 1"));
        assert!(out.contains("1. First"));
        assert!(out.contains("<b>A"));
        assert!(out.contains("│"));
    }

    #[test]
    fn horizontal_rule_keeps_span() {
        let out = markdown_to_pango("Above\n\n---\n\nBelow");
        assert!(out.contains("<span alpha=\"35%\">"));
        assert!(out.contains("───"));
    }

    /// Helper for tests: `gtk::Label` supports `<a href="...">...</a>` on top of Pango markup,
    /// while bare `gtk::pango::parse_markup` does not know the `<a>` element.
    fn assert_valid_gtk_label_markup(markup: &str) {
        let mut normalized = String::with_capacity(markup.len());
        let mut rest = markup;
        let mut open_links = 0usize;
        while let Some(lt) = rest.find('<') {
            normalized.push_str(&rest[..lt]);
            let after_lt = &rest[lt..];
            if let Some(gt) = after_lt.find('>') {
                let tag = &after_lt[..=gt];
                if tag.starts_with("<a ") {
                    open_links += 1;
                    assert_eq!(open_links, 1, "Nested <a> tag in markup:\n{}", markup);
                    normalized.push_str("<u>");
                } else if tag == "</a>" {
                    assert!(open_links > 0, "Unmatched </a> tag in markup:\n{}", markup);
                    open_links -= 1;
                    normalized.push_str("</u>");
                } else {
                    normalized.push_str(tag);
                }
                rest = &after_lt[gt + 1..];
            } else {
                normalized.push_str(after_lt);
                rest = "";
            }
        }
        normalized.push_str(rest);
        assert_eq!(open_links, 0, "Unclosed <a> tag in markup:\n{}", markup);
        let res = gtk::pango::parse_markup(&normalized, '\0');
        assert!(
            res.is_ok(),
            "Generated invalid Pango markup:\n{}\nError: {:?}",
            markup,
            res.err()
        );
    }

    #[test]
    fn complex_modrinth_document_is_valid_pango() {
        let sample = r#"
<div align="center">
  <h1>My Awesome Mod &amp; Pack</h1>
  <a href="https://discord.gg/example"><img src="https://img.shields.io/badge/discord-join-blue" alt="Discord"></a>
  [![GitHub](https://img.shields.io/badge/github-repo)](https://github.com/example/repo?a=1&b=2)
</div>

<p>Works with <strong>Fabric</strong>, <em>Quilt</em>, and <code>mod_loader_name</code> — no <script>alert(1)</script> allowed!</p>

## Features &amp; Setup

- **Fast** and *lightweight* with ***zero*** overhead
- ~~Old feature~~ replaced with <u>new feature</u>
  1. Download from [Modrinth](https://modrinth.com/mod/example?v=1&l=fabric "Modrinth page")
  2. Use `<player>` placeholder in config

> Tip: check `a < b && c > d` in your config file.

<details>
<summary>Changelog</summary>
<ul>
<li>Fixed <b>bold</b> tag bleeding into plain text</li>
<li>Added <del>strike</del> and <sup>sup</sup></li>
</ul>
</details>

```toml
[general]
enabled = true # <test> & "quotes"
```

| Loader | Version |
| :--- | ---: |
| Fabric | 1.21.4 |
| NeoForge | 1.21.4 |

---
<!-- trailing comment -->
Footer with stray * asterisk and x < 5 and & raw ampersand.
"#;
        let out = markdown_to_pango(sample);
        assert_valid_gtk_label_markup(&out);
        assert!(!out.contains("alert(1)"));
        assert!(!out.contains("trailing comment"));
        assert!(out.contains("&lt;player&gt;"));
        assert!(out.contains("<b>bold</b> tag bleeding"));
        assert!(out.contains("▸ "));
        assert!(out.contains("• Fixed <b>bold</b> tag bleeding into plain text\n• Added <s>strike</s>"));
    }

    #[test]
    fn overlapping_html_tags_produce_valid_pango() {
        let out = markdown_to_pango("<b><i>bold and italic</b> just italic</i>");
        assert_valid_gtk_label_markup(&out);
    }

    #[test]
    fn unclosed_html_tags_and_multiline_comments_are_valid_pango() {
        let out = markdown_to_pango("<b>unclosed bold\n<!-- multi\nline -->\n<a href=\"https://example.com\">link");
        assert_valid_gtk_label_markup(&out);
        assert!(!out.contains("multi"));
        assert!(!out.contains("line"));
    }

    #[test]
    fn parse_markdown_segments_groups_badges_and_keeps_valid_markup() {
        let md = r#"# Header

[![Discord](https://img.shields.io/badge/discord-chat)](https://discord.gg/abc)
<a href="https://github.com/org/repo"><img src="https://img.shields.io/badge/github-repo" alt="GitHub"></a>

Before ![Banner](https://cdn.modrinth.com/banner.png) After
<a href="https://example.com"><img src="https://cdn.modrinth.com/icon.png" alt="Icon"> Click here</a>"#;

        let segments = parse_markdown_segments(md);
        assert_eq!(segments.len(), 7, "Unexpected segments: {:#?}", segments);

        match &segments[0] {
            DescriptionSegment::Markup(m) => {
                assert_valid_gtk_label_markup(m);
                assert!(m.contains("Header"));
            }
            other => panic!("Expected Markup, got {:?}", other),
        }
        match &segments[1] {
            DescriptionSegment::Images(imgs) => {
                assert_eq!(imgs.len(), 2);
                assert_eq!(imgs[0].alt, "Discord");
                assert_eq!(imgs[0].link_url.as_deref(), Some("https://discord.gg/abc"));
                assert_eq!(imgs[1].alt, "GitHub");
                assert_eq!(imgs[1].link_url.as_deref(), Some("https://github.com/org/repo"));
            }
            other => panic!("Expected Images group, got {:?}", other),
        }
        match &segments[2] {
            DescriptionSegment::Markup(m) => {
                assert_valid_gtk_label_markup(m);
                assert!(m.contains("Before"));
            }
            other => panic!("Expected Markup, got {:?}", other),
        }
        match &segments[3] {
            DescriptionSegment::Images(imgs) => {
                assert_eq!(imgs.len(), 1);
                assert_eq!(imgs[0].alt, "Banner");
                assert_eq!(imgs[0].link_url, None);
            }
            other => panic!("Expected single Image, got {:?}", other),
        }
        match &segments[4] {
            DescriptionSegment::Markup(m) => {
                assert_valid_gtk_label_markup(m);
                assert!(m.contains("After"));
            }
            other => panic!("Expected Markup, got {:?}", other),
        }
        match &segments[5] {
            DescriptionSegment::Images(imgs) => {
                assert_eq!(imgs.len(), 1);
                assert_eq!(imgs[0].alt, "Icon");
                assert_eq!(imgs[0].link_url.as_deref(), Some("https://example.com"));
            }
            other => panic!("Expected Icon Image, got {:?}", other),
        }
        match &segments[6] {
            DescriptionSegment::Markup(m) => {
                assert_valid_gtk_label_markup(m);
                assert!(m.contains("<a href=\"https://example.com\">"));
                assert!(m.contains("Click here</a>"));
            }
            other => panic!("Expected Markup with reopened link, got {:?}", other),
        }
    }

    #[test]
    fn sodium_modrinth_body_parses_without_panic_and_is_valid_pango() {
        let sodium = "**This mod is the result of thousands of hours of development, and is made possible thanks to players like you.** If you would like to show a token of your appreciation for my work, and help support the development of Sodium in the process, then consider [buying me a coffee](https://caffeinemc.net/donate).\n\n[![Buy me a coffee](https://cdn.modrinth.com/data/cached_images/b888841adf2a7d4d76c5274d634c205ee88e9e20.png)](https://caffeinemc.net/donate)\n[![Join us on Discord](https://cdn.modrinth.com/data/cached_images/de7f2f606702569cd98fc1f6a0b29dbf817dd870.png)](https://caffeinemc.net/discord)\n\n---\n\n<center>\n <img src=\"https://cdn.modrinth.com/data/AANobbMI/images/5ca2e8f6c72f3d543dd3dc95b706964c5678d80e.png\" alt=\"Sodium 0.4 Comparison\"></img>\n <p>\n   <!-- This paragraph is load bearing, and ensures a margin is added before the following Markdown -->\n </p>\n</center>\n\nSodium is a powerful optimization mod for the Minecraft client, which greatly improves frame rates and micro-stutter, while fixing many graphical issues in Minecraft.\n\nUnlike other rendering-focused mods, it boasts wide compatibility with the wider modding ecosystem. And it does so without compromising on how the game looks, giving you that authentic block game feel.\n\n[![Available on Fabric](https://cdn.modrinth.com/data/cached_images/513035d1231a86dff137c74e04a5e64633593f10.png)](https://modrinth.com/mod/sodium/versions?l=fabric)\n[![Available on Quilt](https://cdn.modrinth.com/data/cached_images/a9ee492fd1a5fcbcc14d4105aa27be63f2518529.png)](https://modrinth.com/mod/sodium/versions?l=quilt)\n[![Available on NeoForge](https://cdn.modrinth.com/data/cached_images/b9ae07fbc26c08220b4856cb244f86904d0c172c.png)](https://modrinth.com/mod/sodium/versions?l=neoforge)\n\n<h1 id=\"installation\">📥 Installation Guide</h1>\n\nSodium is available for multiple mod loaders, but we recommend using [Fabric Loader](https://fabricmc.net/use) for the most simple and lightweight experience. If you are using a third-party launcher, it probably has built-in functionality to automatically install mod loaders. Once you have installed your mod loader, you can simply place Sodium into your _mods folder_ like anything else.\n\n**Not sure if you installed the mod correctly?** Check your _Video Settings_ screen in Minecraft, which should show our new and improved user interface for changing settings.\n\n**Not sure how to configure the mod?** Don't worry, you probably don't need to. By default, Sodium will enable all optimizations which are supported on your system, giving you the best experience possible. You should generally only change video settings related to performance and other advanced features if you are experiencing issues.\n\n**Need even more performance?** By design, Sodium only optimizes the rendering code of Minecraft. You should also install our other mods, such as [Lithium](https://modrinth.com/mod/lithium) (for MC 1.15+) and [Phosphor](https://modrinth.com/mod/phosphor) (for MC <1.19), to optimize the other parts of your game. This is done so that players can pick and choose which mods they want to use, but we generally recommend using [our entire collection](https://modrinth.com/user/jellysquid3).\n\n<h1 id=\"hardware-compatibility\">✅ Hardware Compatibility</h1>\n\n**Android devices (and some Windows-on-ARM devices) which use OpenGL translation layers (such as GL4ES, ANGLE, GLonD3D12 etc) are not supported and will have severe performance issues.**\n\nWe only provide official support for desktop graphics cards which have up-to-date drivers compatible with OpenGL 4.5 or newer. Most graphics cards released in the past 12 years will meet these requirements, including the following:\n\n- INTEL HD Graphics 500 Series (Skylake) or newer\n- NVIDIA GeForce 400 Series (Fermi) or newer\n- AMD Radeon HD 7000 Series (GCN 1) or newer\n\n**Nearly all desktop graphics cards that are already compatible with Minecraft (which requires OpenGL 3.3) should also work with Sodium.** But our team cannot ensure compatibility or provide support for older graphics cards, and they may not work with future versions of Sodium.\n\n**If you are running into problems, you should [make sure that your graphics drivers are up-to-date](https://github.com/CaffeineMC/sodium/wiki/Driver-Compatibility).** Out-of-date graphics drivers are often the reason for most crashes, rendering bugs, and performance issues.\n\n# 🐛 How to Report Issues\n\nPlease use the [issue tracker](https://github.com/CaffeineMC/sodium/issues) linked at the top of the page to report bugs, crashes, and other issues. Make sure you include information about the mods you are using, and attach any crash/log files you have.\n\n---\n\n_**Note:** The level of performance you see while using the Sodium mod will vary depending on exact hardware and software configuration. For all performance comparisons provided on this page, we used a computer with integrated graphics which we believe to be representative of the casual player._\n\n<sup>_**Hardware configuration:** Intel Core i7-1165G7 (4c/8t, up to 4.70 GHz) with Intel Xe Graphics (96 EUs, up to 1.30 GHz), 2x16 GB DDR4-3200._</sup>\n<sup>_**Software configuration:** Fedora 41, Linux 6.12.4, Mesa 24.3.4, Prism Launcher 9.1, OpenJDK 21.0.7 runtime (as packaged by distribution), Fabric Loader 0.16.10._</sup>\n\n---\n\n<img src=\"https://cdn.modrinth.com/data/cached_images/e40ae9edc74c6d5b07fd33b61aeeec4b2defd6b9_0.webp\" height=\"42\"></img>";

        let segments = parse_markdown_segments(sodium);
        assert!(!segments.is_empty());
        let mut image_count = 0usize;
        for seg in &segments {
            match seg {
                DescriptionSegment::Markup(m) => assert_valid_gtk_label_markup(m),
                DescriptionSegment::Images(imgs) => image_count += imgs.len(),
                DescriptionSegment::HorizontalRule => {}
            }
        }
        assert_eq!(image_count, 7);
    }

    #[test]
    fn soft_line_breaks_join_horizontally_and_hard_breaks_stay() {
        let md = "[Modrinth](https://modrinth.com)\n|\n[Wiki](https://example.com/wiki)\n|\n[FAQ](https://example.com/faq)\n\nFirst line  \nSecond line\nThird line<br>Fourth line";
        let out = markdown_to_pango(md);
        assert_valid_gtk_label_markup(&out);
        assert!(out.contains("</a> | <a "), "Expected horizontal nav bar, got:\n{}", out);
        assert!(out.contains("First line\nSecond line Third line\nFourth line"), "Unexpected breaks:\n{}", out);
    }

    #[test]
    fn anchor_whitespace_is_trimmed_and_img_dims_are_parsed() {
        let md = "<a href=\"https://discord.gg/x\">\n  <img src=\"https://cdn.modrinth.com/d.png\" alt=\"Discord\" width=\"200\" height=\"60\">\n  <br>\n  <em>Join us!</em>\n</a>";
        let segs = parse_markdown_segments(md);
        assert_eq!(segs.len(), 2, "Unexpected segments: {:#?}", segs);
        match &segs[0] {
            DescriptionSegment::Images(imgs) => {
                assert_eq!(imgs[0].width, Some(200));
                assert_eq!(imgs[0].height, Some(60));
                assert_eq!(imgs[0].link_url.as_deref(), Some("https://discord.gg/x"));
            }
            other => panic!("Expected Images, got {:?}", other),
        }
        match &segs[1] {
            DescriptionSegment::Markup(m) => {
                assert_valid_gtk_label_markup(m);
                assert!(!m.contains("<a href=\"https://discord.gg/x\"> "), "Leading space inside <a>: {}", m);
                assert!(m.contains("<a href=\"https://discord.gg/x\"><i>Join us!</i></a>"), "Unexpected: {}", m);
            }
            other => panic!("Expected Markup, got {:?}", other),
        }
    }
}
