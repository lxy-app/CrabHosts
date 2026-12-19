//! Presentational building blocks shared by the CrabHosts views.
//!
//! Everything here is pure UI: no controller access and no system writes.
//! Colors come from [`crate::theme::Tokens`], so no view spells out a
//! hexadecimal value.

use std::sync::{Arc, OnceLock};

use gpui::{
    Div, ElementId, Hsla, Image, ImageFormat, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, div, img,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon, StyledExt,
    button::{Toggle, ToggleGroup, ToggleVariants},
    label::Label,
};
use gpui_kit_assets::IconName;

use crate::theme::Tokens;

/// Page title.
pub const TITLE_SIZE: Pixels = px(20.);
/// Card and section titles.
pub const SECTION_SIZE: Pixels = px(14.);
/// Body text.
pub const BODY_SIZE: Pixels = px(13.);
/// Supporting text under a title or control.
pub const SECONDARY_SIZE: Pixels = px(12.);
/// Captions, column heads and other quiet text.
pub const CAPTION_SIZE: Pixels = px(11.);
/// Addresses, hostnames and diff bodies.
pub const MONO_SIZE: Pixels = px(12.);

/// Card corner radius.
pub const CARD_RADIUS: Pixels = px(8.);
/// Controls and inset blocks.
pub const CONTROL_RADIUS: Pixels = px(6.);

const APP_ICON: &[u8] = include_bytes!("../assets/app-icon.png");

/// Text that carries an explicit element id.
///
/// [`Label`] derives its id from the call site, so labels built in a loop or
/// through a helper need their own id to stay distinct.
pub fn label(id: impl Into<ElementId>, content: impl Into<SharedString>) -> Label {
    Label::new(content).id(id)
}

/// Keeps one line of text on one line, ending in an ellipsis when it is too
/// long for the space it has.
pub fn truncated<E: Styled>(element: E) -> E {
    element
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
}

/// Page title text.
pub fn title_text(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .text_size(TITLE_SIZE)
        .line_height(px(26.))
        .font_semibold()
        .text_color(tokens.text)
}

/// Card and section title text.
pub fn section_title(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .text_size(SECTION_SIZE)
        .line_height(px(20.))
        .font_semibold()
        .text_color(tokens.text)
}

/// Body text.
pub fn body_text(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .text_size(BODY_SIZE)
        .line_height(px(20.))
        .text_color(tokens.text)
}

/// Supporting text under a title or control.
pub fn secondary_text(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .text_size(SECONDARY_SIZE)
        .line_height(px(18.))
        .text_color(tokens.text_secondary)
}

/// Captions, column heads and other quiet text.
pub fn caption_text(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .text_size(CAPTION_SIZE)
        .line_height(px(16.))
        .text_color(tokens.text_muted)
}

/// Addresses, hostnames and other values that only line up in a fixed-width
/// font.
pub fn mono_text(
    id: impl Into<ElementId>,
    content: impl Into<SharedString>,
    mono_font: &SharedString,
    tokens: &Tokens,
) -> Label {
    label(id, content)
        .font_family(mono_font.clone())
        .text_size(MONO_SIZE)
        .line_height(px(18.))
        .text_color(tokens.text)
}

/// A single-color line icon.
pub fn icon(name: IconName, size: Pixels, color: Hsla) -> Icon {
    Icon::new(name).size(size).text_color(color)
}

/// The CrabHosts app icon, drawn from the embedded bundle.
pub fn app_icon(size: Pixels) -> impl IntoElement {
    static IMAGE: OnceLock<Arc<Image>> = OnceLock::new();
    let image = IMAGE
        .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON.to_vec())))
        .clone();
    img(ImageSource::from(image))
        .size(size)
        .rounded(px(f32::from(size) * 0.22))
}

/// A bordered surface for one group of content.
pub fn card(tokens: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(CARD_RADIUS)
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.surface)
}

/// The icon, title and one-line explanation at the top of a card.
pub fn card_header(
    key: &str,
    icon_name: IconName,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    tokens: &Tokens,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon(icon_name, px(16.), tokens.text_muted))
                .child(section_title(format!("{key}-title"), title, tokens)),
        )
        .child(secondary_text(
            format!("{key}-description"),
            description,
            tokens,
        ))
}

/// A small status pill.
pub fn chip(key: &str, content: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(20.))
        .px(px(8.))
        .rounded_full()
        .bg(bg)
        .child(
            label(format!("{key}-chip"), content)
                .text_size(CAPTION_SIZE)
                .line_height(px(16.))
                .text_color(fg),
        )
}

/// A centered message for a region with nothing in it yet.
pub fn empty_state(
    key: &str,
    icon_name: IconName,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    tokens: &Tokens,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .px(px(24.))
        .py(px(40.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(52.))
                .rounded_full()
                .bg(tokens.primary_soft)
                .child(icon(icon_name, px(24.), tokens.primary)),
        )
        .child(
            label(format!("{key}-title"), title)
                .text_size(px(15.))
                .line_height(px(22.))
                .font_semibold()
                .text_color(tokens.text),
        )
        .child(
            secondary_text(format!("{key}-description"), description, tokens)
                .max_w(px(420.))
                .text_center(),
        )
}

/// One choice of a [`segmented`] control.
pub struct Segment {
    pub id: ElementId,
    pub label: SharedString,
    pub icon: Option<IconName>,
    pub selected: bool,
}

impl Segment {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: Option<IconName>,
        selected: bool,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            selected,
        }
    }
}

/// An exclusive choice rendered as one connected control.
///
/// The caller keeps at most one segment selected and reads the new choice
/// from [`ToggleGroup::on_click`]; a click on the selected segment reports
/// no selection at all, which the caller ignores.
pub fn segmented(
    id: impl Into<ElementId>,
    accessible_name: &'static str,
    segments: Vec<Segment>,
) -> ToggleGroup {
    ToggleGroup::new(id)
        .outline()
        .segmented()
        .single()
        .accessibility_label(accessible_name)
        .children(segments.into_iter().map(|segment| {
            let mut toggle = Toggle::new(segment.id)
                .label(segment.label)
                .checked(segment.selected);
            if let Some(name) = segment.icon {
                // No explicit color: the icon follows the toggle's own text
                // color in its normal, hovered and pressed states.
                toggle = toggle.icon(Icon::new(name).size(px(14.)));
            }
            toggle
        }))
}

/// A settings line: title and explanation on the left, control on the right.
pub fn setting_row(
    key: &str,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    tokens: &Tokens,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(24.))
        .py(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                .min_w_0()
                .child(body_text(format!("{key}-title"), title, tokens))
                .when_some(description, |this, description| {
                    this.child(secondary_text(
                        format!("{key}-description"),
                        description,
                        tokens,
                    ))
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

/// How a unified diff line should be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    FileHeader,
    Hunk,
    Added,
    Removed,
    Context,
}

/// One diff line with the line number it carries in the file it belongs to.
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub number: Option<usize>,
    pub text: SharedString,
}

/// The first lines of a diff plus the totals of the whole diff.
pub struct DiffSummary {
    pub lines: Vec<DiffLine>,
    pub total: usize,
    pub added: usize,
    pub removed: usize,
}

/// Reads a unified diff, keeping at most `limit` lines for display.
pub fn summarize_diff(diff: &str, limit: usize) -> DiffSummary {
    let mut lines = Vec::new();
    let mut old_line = None;
    let mut new_line = None;
    let (mut added, mut removed, mut total) = (0usize, 0usize, 0usize);

    for raw in diff.lines() {
        total += 1;
        let kind = if raw.starts_with("+++") || raw.starts_with("---") {
            DiffLineKind::FileHeader
        } else if raw.starts_with("@@") {
            if let Some((old, new)) = hunk_starts(raw) {
                old_line = Some(old);
                new_line = Some(new);
            }
            DiffLineKind::Hunk
        } else if raw.starts_with('+') {
            added += 1;
            DiffLineKind::Added
        } else if raw.starts_with('-') {
            removed += 1;
            DiffLineKind::Removed
        } else {
            DiffLineKind::Context
        };

        let number = match kind {
            DiffLineKind::Added => take(&mut new_line),
            DiffLineKind::Removed => take(&mut old_line),
            DiffLineKind::Context => {
                take(&mut old_line);
                take(&mut new_line)
            }
            DiffLineKind::FileHeader | DiffLineKind::Hunk => None,
        };

        if lines.len() < limit {
            lines.push(DiffLine {
                kind,
                number,
                text: raw.to_owned().into(),
            });
        }
    }

    DiffSummary {
        lines,
        total,
        added,
        removed,
    }
}

fn take(line: &mut Option<usize>) -> Option<usize> {
    let current = *line;
    *line = line.map(|value| value + 1);
    current
}

/// The first line number of each side of a `@@ -a,b +c,d @@` hunk header.
fn hunk_starts(line: &str) -> Option<(usize, usize)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "@@" {
        return None;
    }
    let old = fields.next()?.strip_prefix('-')?;
    let new = fields.next()?.strip_prefix('+')?;
    Some((first_number(old)?, first_number(new)?))
}

fn first_number(field: &str) -> Option<usize> {
    field.split(',').next()?.parse().ok()
}

/// A read-only code block of diff lines, colored by what each line does.
pub fn diff_block(
    key: &str,
    lines: &[DiffLine],
    mono_font: &SharedString,
    tokens: &Tokens,
) -> impl IntoElement {
    div()
        .id(format!("{key}-scroll"))
        .flex()
        .flex_col()
        .max_h(px(280.))
        .overflow_scroll()
        .rounded(CONTROL_RADIUS)
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.background)
        .py(px(4.))
        .children(lines.iter().enumerate().map(|(index, line)| {
            let (bg, fg) = match line.kind {
                DiffLineKind::Added => (tokens.diff_add_bg, tokens.diff_add_text),
                DiffLineKind::Removed => (tokens.diff_remove_bg, tokens.diff_remove_text),
                DiffLineKind::Hunk => (tokens.primary_soft, tokens.primary),
                DiffLineKind::FileHeader => (tokens.background, tokens.text_muted),
                DiffLineKind::Context => (tokens.background, tokens.text),
            };
            let number = line
                .number
                .map(|value| value.to_string())
                .unwrap_or_default();
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(px(20.))
                .px(px(8.))
                .bg(bg)
                .font_family(mono_font.clone())
                .text_size(MONO_SIZE)
                .child(
                    div()
                        .w(px(40.))
                        .flex_shrink_0()
                        .pr(px(12.))
                        .text_right()
                        .child(
                            label(format!("{key}-number-{index}"), number)
                                .line_height(px(18.))
                                .text_color(tokens.text_muted),
                        ),
                )
                .child(
                    div().flex_1().whitespace_nowrap().child(
                        label(format!("{key}-text-{index}"), line.text.clone())
                            .line_height(px(18.))
                            .text_color(fg),
                    ),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "--- current-hosts\n+++ crabhosts-profiles\n@@ -1,3 +1,5 @@\n 127.0.0.1\tlocalhost\n-10.0.0.9\told.local\n+10.0.0.9\tnew.local\n+# note\n";

    #[test]
    fn diff_summary_counts_changes_and_numbers_lines() {
        let summary = summarize_diff(DIFF, 100);
        assert_eq!(summary.total, 7);
        assert_eq!(summary.added, 2);
        assert_eq!(summary.removed, 1);

        let kinds: Vec<_> = summary.lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            [
                DiffLineKind::FileHeader,
                DiffLineKind::FileHeader,
                DiffLineKind::Hunk,
                DiffLineKind::Context,
                DiffLineKind::Removed,
                DiffLineKind::Added,
                DiffLineKind::Added,
            ]
        );

        let numbers: Vec<_> = summary.lines.iter().map(|line| line.number).collect();
        assert_eq!(
            numbers,
            [None, None, None, Some(1), Some(2), Some(2), Some(3)]
        );
    }

    #[test]
    fn diff_summary_keeps_totals_when_lines_are_truncated() {
        let summary = summarize_diff(DIFF, 3);
        assert_eq!(summary.lines.len(), 3);
        assert_eq!(summary.total, 7);
        assert_eq!(summary.added, 2);
        assert_eq!(summary.removed, 1);
    }

    #[test]
    fn hunk_headers_without_counts_still_parse() {
        assert_eq!(hunk_starts("@@ -7 +9 @@"), Some((7, 9)));
        assert_eq!(hunk_starts("@@ bogus @@"), None);
    }
}
