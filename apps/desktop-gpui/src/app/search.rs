//! GPUI search palette, Profile filtering, keyboard navigation and highlighting.

use std::ops::Range;

use crabhosts_desktop_app::SearchEntryView;
use gpui::{AnyElement, ElementId, Focusable, Hsla, Stateful, point};

use super::*;

const GLOBAL_SEARCH_LIMIT: usize = 50;
const RECORDS_ITEM_INDEX: usize = 2;

impl DesktopApp {
    pub(super) fn profile_search_query(&self, cx: &App) -> String {
        self.profile_search_input.read(cx).value().trim().to_owned()
    }

    pub(super) fn visible_entry_views(&self, cx: &App) -> Vec<EntryView> {
        let query = self.profile_search_input.read(cx).value();
        self.controller.filtered_entry_views(&query)
    }

    pub(super) fn profile_search_changed(&mut self, cx: &mut Context<Self>) {
        // Never leave an invisible batch selection armed while the rows change.
        self.selected_entries.clear();
        self.located_entry = None;
        self.entries_scroll.scroll_to_item(0);
        cx.notify();
    }

    pub(super) fn global_search_changed(&mut self, cx: &mut Context<Self>) {
        self.global_search_active = 0;
        self.global_search_scroll.scroll_to_item(0);
        cx.notify();
    }

    pub(super) fn clear_profile_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.profile_search_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.profile_search_changed(cx);
    }

    fn clear_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.global_search_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.global_search_changed(cx);
    }

    pub(crate) fn open_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewer.is_some() {
            return;
        }
        if !self.global_search_open {
            self.global_search_return_focus = window.focused(cx);
        }
        self.global_search_open = true;
        self.global_search_active = 0;
        self.global_search_scroll.scroll_to_item(0);
        self.global_search_input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn focus_profile_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Profiles
            || self.viewer.is_some()
            || self.controller.selected_profile().is_none()
        {
            return;
        }
        if self.global_search_open {
            self.close_global_search(window, cx);
        }
        self.profile_search_input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    fn close_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.global_search_open = false;
        self.global_search_active = 0;
        if let Some(focus) = self.global_search_return_focus.take() {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn open_global_from_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.profile_search_input.read(cx).value();
        self.global_search_input
            .update(cx, |state, cx| state.set_value(query, window, cx));
        self.open_global_search(window, cx);
    }

    /// Returns results in their display order: the best-ranking Profile groups
    /// first, with the selected Profile preferred, and match ranking retained
    /// inside each group. Keyboard selection uses this same order.
    fn global_results(&self, cx: &App) -> Vec<SearchEntryView> {
        let query = self.global_search_input.read(cx).value();
        let results = self.controller.search_entries(&query);
        let mut profile_order: Vec<(String, bool)> = Vec::new();
        for result in &results {
            if !profile_order
                .iter()
                .any(|(profile_id, _)| profile_id == &result.profile_id)
            {
                profile_order.push((result.profile_id.clone(), result.profile_selected));
            }
        }
        profile_order.sort_by_key(|(_, selected)| !*selected);

        let mut grouped = Vec::with_capacity(results.len());
        for (profile_id, _) in profile_order {
            grouped.extend(
                results
                    .iter()
                    .filter(|result| result.profile_id == profile_id)
                    .cloned(),
            );
        }
        grouped.truncate(GLOBAL_SEARCH_LIMIT);
        grouped
    }

    fn move_global_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let results = self.global_results(cx);
        let count = results.len();
        if count == 0 {
            self.global_search_active = 0;
            cx.notify();
            return;
        }
        self.global_search_active = if delta.is_negative() {
            if self.global_search_active == 0 {
                count - 1
            } else {
                self.global_search_active - 1
            }
        } else {
            (self.global_search_active + 1) % count
        };
        let mut groups = 0;
        let mut previous_profile: Option<&str> = None;
        for result in results.iter().take(self.global_search_active + 1) {
            if previous_profile != Some(result.profile_id.as_str()) {
                groups += 1;
                previous_profile = Some(&result.profile_id);
            }
        }
        self.global_search_scroll
            .scroll_to_item(self.global_search_active + groups);
        cx.notify();
    }

    pub(super) fn open_active_global_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(result) = self
            .global_results(cx)
            .get(self.global_search_active)
            .cloned()
        else {
            return;
        };
        self.locate_global_result(result, window, cx);
    }

    fn locate_global_result(
        &mut self,
        result: SearchEntryView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.global_search_input.read(cx).value();
        if let Err(error) = self.controller.select_profile(&result.profile_name) {
            self.set_error(error, cx);
            return;
        }
        self.page = Page::Profiles;
        self.selected_entries.clear();
        let target_index = self
            .controller
            .filtered_entry_views(&query)
            .iter()
            .position(|entry| entry.id == result.entry_id);
        self.located_entry = Some(result.entry_id);
        self.profile_search_input
            .update(cx, |state, cx| state.set_value(query, window, cx));
        self.global_search_open = false;
        self.global_search_active = 0;
        self.global_search_return_focus = None;
        self.profiles_scroll.scroll_to_item(RECORDS_ITEM_INDEX);
        if let Some(target_index) = target_index {
            let row_height = if self.controller.preferences().density == Density::Compact {
                36.
            } else {
                44.
            };
            let target_bottom = (target_index + 1) as f32 * row_height;
            let offset_y = (ENTRY_LIST_MAX_HEIGHT - target_bottom).min(0.);
            self.entries_scroll.set_offset(point(px(0.), px(offset_y)));
        }
        self.profile_search_input
            .update(cx, |state, cx| state.focus(window, cx));
        self.set_status(
            format!(
                "已定位到 Profile「{}」中的匹配记录；系统 hosts 未修改。",
                result.profile_name
            ),
            cx,
        );
    }

    pub(super) fn render_profile_search(
        &self,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("profile-search")
            .w(px(220.))
            .flex_shrink_0()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this.profile_search_query(cx).is_empty() {
                        window.blur(cx);
                    } else {
                        this.clear_profile_search(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                Input::new(&self.profile_search_input)
                    .small()
                    .cleanable(true)
                    .prefix(widgets::icon(IconName::Search, px(14.), tokens.text_muted))
                    .aria_label("在当前 Profile 中按域名或 IP 搜索"),
            )
    }

    pub(super) fn render_profile_search_empty(
        &self,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = self.profile_search_query(cx);
        widgets::empty_state(
            "no-search-results",
            IconName::SearchX,
            "没有匹配的解析记录",
            format!("未在当前 Profile 的域名或 IP 中找到“{query}”。备注不参与搜索。"),
            tokens,
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new("clear-empty-profile-search")
                        .small()
                        .outline()
                        .debug_selector(|| "clear-empty-profile-search".into())
                        .label("清除搜索")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_profile_search(window, cx);
                        })),
                )
                .child(
                    Button::new("search-all-profiles-from-empty")
                        .small()
                        .outline()
                        .icon(IconName::Search)
                        .label("搜索全部 Profile")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_global_from_profile(window, cx);
                        })),
                ),
        )
    }

    pub(super) fn render_global_search(
        &self,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let query = self.global_search_input.read(cx).value().to_string();
        let results = self.global_results(cx);
        let total = self.controller.search_entries(&query).len();
        let mut children: Vec<AnyElement> = Vec::new();
        let mut last_profile: Option<String> = None;

        for (index, result) in results.iter().cloned().enumerate() {
            if last_profile.as_deref() != Some(result.profile_id.as_str()) {
                let profile_label = if result.profile_active {
                    format!("{} · Profile 已启用", result.profile_name)
                } else {
                    format!("{} · Profile 未启用", result.profile_name)
                };
                children.push(
                    div()
                        .flex()
                        .items_center()
                        .h(px(30.))
                        .px(px(10.))
                        .child(
                            widgets::caption_text(
                                format!("global-search-profile-{}", result.profile_id),
                                profile_label,
                                tokens,
                            )
                            .font_semibold(),
                        )
                        .into_any_element(),
                );
                last_profile = Some(result.profile_id.clone());
            }

            let active = index == self.global_search_active;
            let hostnames = result.hostnames.join(" ");
            let comment = if result.comment.is_empty() {
                "无备注".to_owned()
            } else {
                result.comment.clone()
            };
            let result_for_click = result.clone();
            children.push(
                div()
                    .id(format!("global-search-result-{}", result.entry_id))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(widgets::CONTROL_RADIUS)
                    .border_1()
                    .border_color(if active {
                        tokens.border_strong
                    } else {
                        cx.theme().transparent
                    })
                    .bg(if active {
                        tokens.selected
                    } else {
                        cx.theme().transparent
                    })
                    .hover(|this| this.bg(tokens.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.locate_global_result(result_for_click.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(div().w(px(132.)).flex_shrink_0().child(highlighted_mono(
                                &format!("global-result-ip-{}", result.entry_id),
                                &result.ip,
                                &query,
                                &cx.theme().mono_font_family,
                                tokens,
                                tokens.text_secondary,
                            )))
                            .child(div().flex_1().min_w_0().overflow_hidden().child(
                                highlighted_mono(
                                    &format!("global-result-hostnames-{}", result.entry_id),
                                    &hostnames,
                                    &query,
                                    &cx.theme().mono_font_family,
                                    tokens,
                                    tokens.text,
                                ),
                            ))
                            .child(widgets::chip(
                                &format!("global-result-state-{}", result.entry_id),
                                if result.entry_enabled {
                                    "记录已启用"
                                } else {
                                    "记录已禁用"
                                },
                                if result.entry_enabled {
                                    tokens.success
                                } else {
                                    tokens.text_muted
                                },
                                if result.entry_enabled {
                                    tokens.success_soft
                                } else {
                                    tokens.hover
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(div().flex_1().min_w_0().child(widgets::truncated(
                                widgets::caption_text(
                                    format!("global-result-comment-{}", result.entry_id),
                                    comment,
                                    tokens,
                                ),
                            )))
                            .child(widgets::caption_text(
                                format!("global-result-action-{}", result.entry_id),
                                "定位记录",
                                tokens,
                            )),
                    )
                    .into_any_element(),
            );
        }

        let result_body = if query.trim().is_empty() {
            widgets::empty_state(
                "global-search-start",
                IconName::Search,
                "搜索全部 Profile 中的解析",
                "输入 Hostname 连续字符或 IP 片段；多个空格关键词需同时满足。",
                tokens,
            )
            .flex_1()
            .into_any_element()
        } else if results.is_empty() {
            widgets::empty_state(
                "global-search-empty",
                IconName::SearchX,
                format!("没有找到“{}”", query.trim()),
                "可尝试缩短关键词或检查拼写。仅搜索本地域名与 IP，不查询 DNS，备注不参与匹配。",
                tokens,
            )
            .child(
                Button::new("clear-empty-global-search")
                    .small()
                    .outline()
                    .debug_selector(|| "clear-empty-global-search".into())
                    .label("清除搜索")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_global_search(window, cx);
                    })),
            )
            .flex_1()
            .into_any_element()
        } else {
            div()
                .id("global-search-results")
                .flex()
                .flex_col()
                .gap(px(3.))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.global_search_scroll)
                .p(px(8.))
                .children(children)
                .into_any_element()
        };

        let count = if query.trim().is_empty() {
            String::new()
        } else if total > GLOBAL_SEARCH_LIMIT {
            format!("共 {total} 条 · 仅显示前 {GLOBAL_SEARCH_LIMIT} 条")
        } else {
            format!("共 {total} 条匹配")
        };

        div()
            .id("global-search-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(tokens.overlay)
            .occlude()
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_global_search(window, cx);
            }))
            .child(
                div()
                    .id("global-search-panel")
                    .track_focus(&self.global_search_input.read(cx).focus_handle(cx))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                this.close_global_search(window, cx);
                                cx.stop_propagation();
                            }
                            "up" => {
                                this.move_global_selection(-1, cx);
                                cx.stop_propagation();
                            }
                            "down" => {
                                this.move_global_selection(1, cx);
                                cx.stop_propagation();
                            }
                            "tab" => {
                                this.global_search_input.update(cx, |state, cx| {
                                    state.focus(window, cx);
                                });
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(680.))
                    .h_full()
                    .max_h(px(620.))
                    .rounded(widgets::CARD_RADIUS)
                    .border_1()
                    .border_color(tokens.border_strong)
                    .bg(tokens.surface_raised)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_shrink_0()
                            .px(px(16.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(tokens.border)
                            .child(
                                Input::new(&self.global_search_input)
                                    .appearance(false)
                                    .focus_bordered(false)
                                    .cleanable(true)
                                    .prefix(widgets::icon(
                                        IconName::Search,
                                        px(18.),
                                        tokens.text_secondary,
                                    ))
                                    .aria_label("搜索全部 Profile 的域名或 IP"),
                            )
                            .child(
                                Button::new("close-global-search")
                                    .ghost()
                                    .icon(IconName::X)
                                    .tooltip("关闭（Esc）")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_global_search(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_h(px(34.))
                            .flex_shrink_0()
                            .px(px(18.))
                            .border_b_1()
                            .border_color(tokens.border)
                            .bg(tokens.background)
                            .child(widgets::caption_text(
                                "global-search-scope",
                                "全部 Profile · 域名 / IP 连续匹配",
                                tokens,
                            ))
                            .child(div().flex_1())
                            .child(widgets::caption_text("global-search-count", count, tokens)),
                    )
                    .child(result_body)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_h(px(38.))
                            .flex_shrink_0()
                            .px(px(16.))
                            .border_t_1()
                            .border_color(tokens.border)
                            .child(widgets::caption_text(
                                "global-search-keyboard-help",
                                "↑↓ 选择 · Enter 定位 · Esc 关闭",
                                tokens,
                            ))
                            .child(div().flex_1())
                            .child(widgets::caption_text(
                                "global-search-safety",
                                "仅导航与筛选 · 不写入系统",
                                tokens,
                            )),
                    ),
            )
    }
}

fn highlight_ranges(value: &str, query: &str) -> Vec<Range<usize>> {
    let lowercase = value.to_ascii_lowercase();
    let mut ranges = Vec::new();
    for term in query.split_whitespace().map(str::to_ascii_lowercase) {
        for (start, _) in lowercase.match_indices(&term) {
            ranges.push(start..start + term.len());
        }
    }
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

pub(super) fn highlighted_mono(
    id: &str,
    value: &str,
    query: &str,
    mono: &SharedString,
    tokens: &Tokens,
    color: Hsla,
) -> Stateful<Div> {
    let ranges = highlight_ranges(value, query);
    let mut row = div()
        .id(ElementId::from(id.to_owned()))
        .flex()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap();
    if ranges.is_empty() {
        return row.child(
            widgets::mono_text(format!("{id}-plain"), value.to_owned(), mono, tokens)
                .text_color(color),
        );
    }

    let mut cursor = 0;
    let mut segment = 0;
    for range in ranges {
        if cursor < range.start {
            row = row.child(
                widgets::mono_text(
                    format!("{id}-segment-{segment}"),
                    value[cursor..range.start].to_owned(),
                    mono,
                    tokens,
                )
                .text_color(color)
                .flex_shrink_0(),
            );
            segment += 1;
        }
        row = row.child(
            div().bg(tokens.primary_soft).rounded(px(2.)).child(
                widgets::mono_text(
                    format!("{id}-segment-{segment}"),
                    value[range.clone()].to_owned(),
                    mono,
                    tokens,
                )
                .text_color(tokens.primary),
            ),
        );
        segment += 1;
        cursor = range.end;
    }
    if cursor < value.len() {
        row = row.child(
            widgets::mono_text(
                format!("{id}-segment-{segment}"),
                value[cursor..].to_owned(),
                mono,
                tokens,
            )
            .text_color(color)
            .flex_shrink_0(),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::highlight_ranges;

    #[test]
    fn highlighting_merges_overlapping_terms_and_preserves_byte_ranges() {
        assert_eq!(
            highlight_ranges("API.api.local", "api local"),
            vec![0..3, 4..7, 8..13]
        );
        assert_eq!(highlight_ranges("api.local", "api api.local"), vec![0..9]);
        assert!(highlight_ranges("api.local", "missing").is_empty());
    }
}
