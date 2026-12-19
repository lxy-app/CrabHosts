use std::cell::Cell;
use std::rc::Rc;

use crabhosts_desktop_app::{
    ApplyAuthorization, ApplyConfirmation, CloseAction, ColorTheme, DesktopController, EntryView,
    LoginItemStatus, MotionPreference, PlanPreview, PreferenceOutcome,
};
use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants},
    input::{Input, InputEvent, InputState},
    switch::Switch,
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;

use crate::theme::Tokens;
use crate::{native, runtime, theme, widgets};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Profiles,
    Settings,
}

/// How the status line should present the latest message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusKind {
    Info,
    Warning,
    Error,
}

const MOTION_CHOICES: [(MotionPreference, &str); 3] = [
    (MotionPreference::System, "跟随系统"),
    (MotionPreference::Always, "开启"),
    (MotionPreference::Never, "关闭"),
];

/// Lines of a diff shown inline before the note about the rest.
const PREVIEW_LINES: usize = 12;

/// Position of the diff preview among the children of the Profiles page:
/// header, add form, record table, preview.
const PREVIEW_ITEM_INDEX: usize = 3;

// Fixed columns of the record table; the hostname column takes what is left.
const IP_COLUMN: Pixels = px(132.);
const COMMENT_COLUMN: Pixels = px(140.);
const STATE_COLUMN: Pixels = px(44.);
const ACTION_COLUMN: Pixels = px(28.);

pub struct PrototypeApp {
    controller: DesktopController,
    page: Page,
    preview: Option<PlanPreview>,
    status: SharedString,
    status_kind: StatusKind,
    profiles_scroll: ScrollHandle,
    profile_name_input: Entity<InputState>,
    ip_input: Entity<InputState>,
    hostnames_input: Entity<InputState>,
    comment_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl PrototypeApp {
    pub fn new(controller: DesktopController, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let profile_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如：local-dev"));
        let ip_input = cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1"));
        let hostnames_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("api.local admin.local"));
        let comment_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("本地开发（可选）"));

        let mut subscriptions = Vec::new();
        for input in [&ip_input, &hostnames_input, &comment_input] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |_this: &mut Self,
                 _state: &Entity<InputState>,
                 event: &InputEvent,
                 _window: &mut Window,
                 cx: &mut Context<Self>| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ));
        }
        subscriptions.push(cx.observe_window_appearance(window, |this, _window, cx| {
            if this.controller.preferences().theme == ColorTheme::System {
                theme::apply(ColorTheme::System, cx);
                cx.notify();
            }
        }));

        let mut status = if let Some(error) = controller.activation_load_error() {
            error.to_owned()
        } else if let Some(warning) = controller.preference_warning() {
            warning
        } else {
            format!(
                "已加载 {} 个 Profile。",
                controller.document().profiles.len()
            )
        };
        let mut status_kind = if controller.activation_load_error().is_some() {
            StatusKind::Error
        } else if controller.preference_warning().is_some() {
            StatusKind::Warning
        } else {
            StatusKind::Info
        };
        if let Some(error) = controller.activation_load_error()
            && !status.contains(error)
        {
            status = error.to_owned();
            status_kind = StatusKind::Error;
        }

        Self {
            controller,
            page: Page::Profiles,
            preview: None,
            status: status.into(),
            status_kind,
            profiles_scroll: ScrollHandle::new(),
            profile_name_input,
            ip_input,
            hostnames_input,
            comment_input,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn helper_busy(&self) -> bool {
        self.controller.helper_busy()
    }

    pub(crate) fn should_quit_on_window_close(&self) -> bool {
        let preferences = self.controller.preferences();
        !(preferences.show_tray && preferences.close_action == CloseAction::Tray)
    }

    pub(crate) fn show_settings(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Settings;
        cx.notify();
    }

    pub(crate) fn report_exit_blocked(&mut self, cx: &mut Context<Self>) {
        self.status = "系统写入仍在进行，完成前无法退出；请稍后核对结果。".into();
        cx.notify();
    }

    pub fn form_valid(&self, cx: &App) -> bool {
        !self.ip_input.read(cx).value().trim().is_empty()
            && !self.hostnames_input.read(cx).value().trim().is_empty()
    }

    fn set_status(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status_kind = StatusKind::Info;
        self.status = message.into();
        cx.notify();
    }

    fn set_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status_kind = StatusKind::Error;
        self.status = message.into();
        cx.notify();
    }

    /// Shows a diff preview and brings its card into view.
    fn show_preview(&mut self, preview: PlanPreview) {
        self.preview = Some(preview);
        self.profiles_scroll.scroll_to_item(PREVIEW_ITEM_INDEX);
    }

    fn refresh_from_disk(&mut self, cx: &mut Context<Self>) {
        match self.controller.refresh() {
            Ok(()) => {
                self.preview = None;
                let profile_count = self.controller.document().profiles.len();
                self.set_status(format!("已重新加载 {profile_count} 个 Profile。"), cx);
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn select_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.controller.select_profile(name) {
            Ok(()) => {
                self.set_status(format!("当前编辑 Profile：{name}"), cx);
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn toggle_profile_active(&mut self, profile_id: &str, active: bool, cx: &mut Context<Self>) {
        match self.controller.set_profile_active(profile_id, active) {
            Ok(changed) => {
                if changed {
                    self.preview = None;
                }
                self.set_status(
                    format!(
                        "已{} Profile；启用组合只保存在本机，等待预览与确认后才会写入系统 hosts。",
                        if active { "启用" } else { "停用" }
                    ),
                    cx,
                );
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn create_profile_from_name(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        match self.controller.create_profile(name, false) {
            Ok(report) => {
                self.preview = None;
                self.set_status(
                    format!(
                        "已创建 Profile {:?}（{} 条记录）。Profile 编辑不会自动修改系统 hosts。",
                        report.name, report.imported
                    ),
                    cx,
                );
                true
            }
            Err(error) => {
                self.set_error(error, cx);
                false
            }
        }
    }

    fn open_create_profile_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.profile_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        let input = self.profile_name_input.clone();
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let input = input.clone();
            let weak = weak.clone();
            alert
                .title("新建 Profile")
                .description("Profile 是设备本地的记录集合；创建后不会自动写入系统 hosts。")
                .child(Input::new(&input).aria_label("Profile 名称"))
                .confirm()
                .ok_text("创建")
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, window, cx| {
                    let name = input.read(cx).value().trim().to_owned();
                    let success = Rc::new(Cell::new(false));
                    let success_for_update = Rc::clone(&success);
                    weak.update(cx, |this, cx| {
                        success_for_update.set(this.create_profile_from_name(&name, cx));
                    })
                    .ok();
                    if success.get() {
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    success.get()
                })
        });
    }

    fn add_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ip = self.ip_input.read(cx).value().trim().to_owned();
        let hostnames = self.hostnames_input.read(cx).value().trim().to_owned();
        let comment = self.comment_input.read(cx).value().trim().to_owned();
        match self.controller.add_entry(&ip, &hostnames, &comment) {
            Ok(name) => {
                self.ip_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.hostnames_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.comment_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.preview = None;
                self.set_status(format!("已更新 Profile {name:?}；系统 hosts 未修改。"), cx);
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn set_entry_enabled(&mut self, entry_id: &str, enabled: bool, cx: &mut Context<Self>) {
        match self.controller.set_entry_enabled(entry_id, enabled) {
            Ok(changed) => {
                if changed {
                    self.preview = None;
                }
                self.set_status(
                    format!(
                        "已{}该记录；系统 hosts 未修改。",
                        if enabled { "启用" } else { "禁用" }
                    ),
                    cx,
                );
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn open_delete_entry_dialog(
        &mut self,
        entry: &EntryView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = entry.id.clone();
        let label = format!("{} → {}", entry.address, entry.hostnames);
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let id = id.clone();
            let label = label.clone();
            let weak = weak.clone();
            alert
                .title("删除记录")
                .description(format!("确认从当前 Profile 删除 {label}？系统 hosts 与备份不会修改。"))
                .confirm()
                .ok_text("删除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    weak.update(cx, |this, cx| {
                        match this.controller.remove_entries(std::slice::from_ref(&id)) {
                            Ok(removed) => {
                                this.preview = None;
                                this.set_status(
                                    format!("已从 Profile 删除 {removed} 条记录；系统 hosts 与备份未修改。"),
                                    cx,
                                );
                            }
                            Err(error) => this.set_error(error, cx),
                        }
                    })
                    .ok();
                    true
                })
        });
    }

    fn preview_active(&mut self, cx: &mut Context<Self>) {
        let preview = self.controller.preview_active();
        let message = match &preview.conflict_notice {
            Some(notice) => format!("{} {}", preview.message, notice),
            None => preview.message.clone(),
        };
        self.show_preview(preview);
        self.set_status(message, cx);
    }

    fn request_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.controller.request_apply();
        self.show_preview(request.preview.clone());
        if let Some(confirmation) = request.confirmation {
            self.set_status(request.preview.message, cx);
            self.open_apply_confirmation(confirmation, window, cx);
        } else {
            let message = match &request.preview.conflict_notice {
                Some(notice) => format!("{} {}", request.preview.message, notice),
                None => request.preview.message.clone(),
            };
            self.set_status(message, cx);
        }
    }

    fn open_apply_confirmation(
        &mut self,
        confirmation: ApplyConfirmation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = if confirmation.profile_names.is_empty() {
            "无".to_owned()
        } else {
            confirmation.profile_names.join("、")
        };
        let description = format!(
            "将应用启用组合（{}），共 {} 条启用记录。确认后会修改系统 hosts；写入前会创建备份，随后按设置清理旧备份。",
            names, confirmation.enabled_count
        );
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak_ok = weak.clone();
            let weak_cancel = weak.clone();
            let description = description.clone();
            alert
                .title("确认应用启用组合")
                .description(description)
                .confirm()
                .ok_text("确认应用")
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    weak_ok.update(cx, |this, cx| this.confirm_apply(cx)).ok();
                    true
                })
                .on_cancel(move |_, _, cx| {
                    weak_cancel
                        .update(cx, |this, cx| {
                            this.controller.cancel_apply_confirmation();
                            this.set_status("已取消应用；启用组合和系统 hosts 均未改变。", cx);
                        })
                        .ok();
                    true
                })
        });
    }

    fn confirm_apply(&mut self, cx: &mut Context<Self>) {
        match self.controller.begin_apply() {
            ApplyAuthorization::Ready(apply) => {
                native::set_helper_busy(true);
                self.set_status("正在应用启用组合，请勿重复提交或退出。", cx);
                let executor = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let result = executor.spawn(async move { apply.execute() }).await;
                    this.update(cx, |this, cx| {
                        native::set_helper_busy(false);
                        let message = this.controller.finish_apply(result);
                        let preview = this.controller.preview_active();
                        this.show_preview(preview);
                        this.set_status(message, cx);
                    })
                    .ok();
                })
                .detach();
            }
            ApplyAuthorization::NoConfirmation => {
                self.set_status("请先通过“应用启用组合…”生成最新预览并确认。", cx)
            }
            ApplyAuthorization::Busy => {
                self.set_status("系统写入仍在进行，完成前不能重复提交。", cx)
            }
            ApplyAuthorization::StateChanged { preview, message } => {
                self.preview = Some(preview);
                self.set_error(message, cx);
            }
            ApplyAuthorization::Failed { message } => self.set_error(message, cx),
        }
    }

    fn apply_preference(
        &mut self,
        window: &mut Window,
        key: &'static str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        match self.controller.change_preference(key, value) {
            PreferenceOutcome::Applied { message } => {
                if key == "theme" {
                    theme::apply(self.controller.preferences().theme, cx);
                }
                self.sync_platform_preferences(cx);
                self.set_status(message, cx);
            }
            PreferenceOutcome::Rejected { message } => self.set_error(message, cx),
            PreferenceOutcome::ConfirmationRequired { from, to } => {
                self.open_backup_retention_confirmation(from, to, window, cx);
            }
        }
    }

    fn sync_platform_preferences(&self, cx: &mut Context<Self>) {
        let preferences = self.controller.preferences();
        runtime::sync_platform_preferences(
            cx,
            preferences.show_tray,
            preferences
                .reduce_motion
                .is_enabled(native::system_reduce_motion()),
        );
    }

    fn open_backup_retention_confirmation(
        &mut self,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak_ok = weak.clone();
            let weak_cancel = weak.clone();
            alert
                .title("降低备份保留数量")
                .description(format!(
                    "备份保留将从最多 {from} 份降为最多 {to} 份。当前备份不会立即删除；下次成功应用后才会清理更旧的备份。"
                ))
                .confirm()
                .ok_text("确认降低")
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    weak_ok.update(cx, |this, cx| {
                        match this.controller.confirm_backup_retention_change() {
                            PreferenceOutcome::Applied { message } => {
                                this.set_status(message, cx);
                            }
                            PreferenceOutcome::Rejected { message } => {
                                this.set_error(message, cx);
                            }
                            PreferenceOutcome::ConfirmationRequired { .. } => {}
                        }
                    })
                    .ok();
                    true
                })
                .on_cancel(move |_, _, cx| {
                    weak_cancel.update(cx, |this, cx| {
                        this.controller.cancel_backup_retention_change();
                        this.set_status("已取消备份保留调整。", cx);
                    })
                    .ok();
                    true
                })
        });
    }

    fn refresh_button(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        Button::new("refresh")
            .ghost()
            .icon(widgets::icon(
                IconName::RefreshCw,
                px(16.),
                tokens.text_secondary,
            ))
            .tooltip("重新读取磁盘")
            .on_click(cx.listener(|this, _, _, cx| {
                this.refresh_from_disk(cx);
            }))
    }

    fn page_header(
        &self,
        tokens: &Tokens,
        title: impl IntoElement,
        subtitle: impl Into<SharedString>,
        actions: impl IntoElement,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .child(title)
                    .child(widgets::secondary_text("page-subtitle", subtitle, tokens)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(actions),
            )
    }

    fn field(
        &self,
        tokens: &Tokens,
        label: &'static str,
        input: &Entity<InputState>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(widgets::secondary_text(
                format!("field-label-{label}"),
                label,
                tokens,
            ))
            .child(Input::new(input).aria_label(label))
    }

    fn render_sidebar(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let profiles = self.controller.profile_views();
        let current_theme = self.controller.preferences().theme;
        let theme_icon = match current_theme {
            ColorTheme::System => IconName::Monitor,
            ColorTheme::Light => IconName::Sun,
            ColorTheme::Dark => IconName::Moon,
        };
        let on_settings = self.page == Page::Settings;

        div()
            .flex()
            .flex_col()
            .w(px(248.))
            .h_full()
            .flex_shrink_0()
            .bg(tokens.sidebar)
            .border_r_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(60.))
                    .px(px(16.))
                    .child(widgets::app_icon(px(30.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                widgets::label("brand-name", "CrabHosts")
                                    .text_size(px(15.))
                                    .line_height(px(20.))
                                    .font_semibold()
                                    .text_color(tokens.text),
                            )
                            .child(widgets::caption_text("brand-tag", "GPUI 原型", tokens)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(36.))
                    .px(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                widgets::caption_text("profiles-heading", "Profiles", tokens)
                                    .font_semibold(),
                            )
                            .child(widgets::caption_text(
                                "profiles-count",
                                profiles.len().to_string(),
                                tokens,
                            )),
                    )
                    .child(
                        Button::new("create-profile")
                            .small()
                            .ghost()
                            .icon(widgets::icon(
                                IconName::Plus,
                                px(14.),
                                tokens.text_secondary,
                            ))
                            .tooltip("新建 Profile")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_create_profile_dialog(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("profile-list")
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(8.))
                    .children(profiles.into_iter().map(|profile| {
                        let profile_id = profile.id;
                        let profile_name = profile.name;
                        let select_name = profile_name.clone();
                        let activate_id = profile_id.clone();
                        let selected = profile.selected;
                        let accent = if selected {
                            tokens.primary
                        } else {
                            tokens.text_muted
                        };
                        let transparent = cx.theme().transparent;
                        // The row paints the selection and hover background so
                        // that it spans the name and the switch; the button
                        // itself stays transparent.
                        let row_variant = ButtonCustomVariant::new(cx)
                            .color(transparent)
                            .foreground(tokens.text)
                            .hover_foreground(tokens.text)
                            .hover(transparent)
                            .active(transparent);
                        div()
                            .id(format!("profile-row-{profile_id}"))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .pr(px(6.))
                            .rounded(widgets::CONTROL_RADIUS)
                            .bg(if selected {
                                tokens.selected
                            } else {
                                transparent
                            })
                            .hover(|this| {
                                this.bg(if selected {
                                    tokens.selected
                                } else {
                                    tokens.hover
                                })
                            })
                            .child(
                                Button::new(format!("select-profile-{profile_id}"))
                                    .custom(row_variant)
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.))
                                    .aria_selected(selected)
                                    .children([
                                        widgets::icon(IconName::Layers, px(16.), accent)
                                            .into_any_element(),
                                        widgets::truncated(
                                            widgets::body_text(
                                                format!("profile-name-{profile_id}"),
                                                profile_name,
                                                tokens,
                                            )
                                            .flex_1()
                                            .min_w_0(),
                                        )
                                        .into_any_element(),
                                        widgets::caption_text(
                                            format!("profile-count-{profile_id}"),
                                            format!("{} 条", profile.entry_count),
                                            tokens,
                                        )
                                        .text_color(accent)
                                        .into_any_element(),
                                    ])
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        // The profile list is the navigation:
                                        // choosing a profile shows its records.
                                        this.page = Page::Profiles;
                                        this.select_profile(&select_name, cx);
                                    })),
                            )
                            .child(
                                Switch::new(format!("activate-profile-{profile_id}"))
                                    .small()
                                    .checked(profile.active)
                                    .accessibility_label(format!("启用 Profile {}", profile_id))
                                    .on_change(cx.listener(move |this, checked, _, cx| {
                                        this.toggle_profile_active(&activate_id, *checked, cx);
                                    })),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                Button::new("nav-settings")
                                    .ghost()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.))
                                    .selected(on_settings)
                                    .children([
                                        widgets::icon(
                                            IconName::Settings,
                                            px(16.),
                                            if on_settings {
                                                tokens.primary
                                            } else {
                                                tokens.text_muted
                                            },
                                        )
                                        .into_any_element(),
                                        widgets::body_text("nav-settings-label", "设置", tokens)
                                            .into_any_element(),
                                        div().flex_1().into_any_element(),
                                    ])
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.page = Page::Settings;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("quick-theme")
                                    .ghost()
                                    .icon(widgets::icon(theme_icon, px(16.), tokens.text_secondary))
                                    .tooltip(format!("主题：{}", theme::label(current_theme)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let next = match this.controller.preferences().theme {
                                            ColorTheme::System => ColorTheme::Light,
                                            ColorTheme::Light => ColorTheme::Dark,
                                            ColorTheme::Dark => ColorTheme::System,
                                        };
                                        this.apply_preference(window, "theme", next.as_str(), cx);
                                    })),
                            ),
                    )
                    .child(
                        widgets::caption_text(
                            "sidebar-version",
                            format!("v{} · GPUI 0.3 · 组件 1.0", env!("CARGO_PKG_VERSION")),
                            tokens,
                        )
                        .px(px(8.)),
                    ),
            )
    }

    fn render_profiles(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let profiles = self.controller.profile_views();
        let selected = profiles.iter().find(|profile| profile.selected).cloned();
        let entries = self.controller.entry_views();
        let can_add = self.form_valid(cx);
        let can_apply =
            !self.controller.helper_busy() && self.controller.activation_load_error().is_none();
        let mono = cx.theme().mono_font_family.clone();

        let (title, subtitle, badge) = match &selected {
            Some(profile) => (
                profile.name.clone(),
                format!(
                    "{} 条记录 · {} 条启用 · 编辑不会修改系统 hosts",
                    profile.entry_count, profile.enabled_count
                ),
                Some(if profile.active {
                    widgets::chip(
                        "profile-state",
                        "已启用",
                        tokens.success,
                        tokens.success_soft,
                    )
                } else {
                    widgets::chip("profile-state", "未启用", tokens.text_muted, tokens.hover)
                }),
            ),
            None => (
                "Profiles".to_owned(),
                "新建 Profile 后开始管理 hosts 记录".to_owned(),
                None,
            ),
        };
        let title_row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_w_0()
            .child(widgets::title_text("page-title", title, tokens))
            .children(badge);
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.refresh_button(tokens, cx))
            .when(selected.is_some(), |this| {
                this.child(
                    Button::new("preview-active")
                        .outline()
                        .icon(IconName::Eye)
                        .label("生成预览")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preview_active(cx);
                        })),
                )
                .child(
                    Button::new("request-apply")
                        .primary()
                        .icon(IconName::CircleCheck)
                        .label("应用启用组合…")
                        .disabled(!can_apply)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_apply(window, cx);
                        })),
                )
            });

        let mut page = div()
            .id("profiles-scroll")
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.profiles_scroll)
            .child(self.page_header(tokens, title_row, subtitle, actions));

        if selected.is_none() {
            page = page.child(
                widgets::card(tokens)
                    .flex_grow(1.)
                    .flex_shrink(0.)
                    .items_center()
                    .justify_center()
                    .gap(px(16.))
                    .child(widgets::empty_state(
                        "no-profiles",
                        IconName::Layers,
                        "还没有 Profile",
                        "Profile 是一组 hosts 记录；创建和编辑都不会自动修改系统 hosts。",
                        tokens,
                    ))
                    .child(
                        Button::new("empty-create-profile")
                            .primary()
                            .icon(IconName::Plus)
                            .label("新建 Profile")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_create_profile_dialog(window, cx);
                            })),
                    ),
            );
        } else {
            let entry_count = entries.len();
            let enabled_count = entries.iter().filter(|entry| entry.enabled).count();

            // Grows into the empty space below it, but never shrinks below
            // its rows when the preview makes the page scroll.
            let mut records = widgets::card(tokens)
                .gap_0()
                .p_0()
                .overflow_hidden()
                .flex_grow(1.)
                .flex_shrink(0.);
            records = records.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(widgets::icon(IconName::List, px(16.), tokens.text_muted))
                            .child(widgets::section_title("records-title", "记录", tokens))
                            .child(widgets::chip(
                                "records-count",
                                format!("{entry_count} 条"),
                                tokens.text_secondary,
                                tokens.hover,
                            )),
                    )
                    .child(widgets::caption_text(
                        "records-enabled",
                        format!("{enabled_count} 条启用"),
                        tokens,
                    )),
            );

            if entries.is_empty() {
                records = records.child(div().border_t_1().border_color(tokens.border).child(
                    widgets::empty_state(
                        "no-entries",
                        IconName::Inbox,
                        "这个 Profile 还没有记录",
                        "在上方填写 IP 和 Hostname，添加第一条记录。",
                        tokens,
                    ),
                ));
            } else {
                records = records
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(30.))
                            .px(px(16.))
                            .bg(tokens.background)
                            .border_t_1()
                            .border_b_1()
                            .border_color(tokens.border)
                            .child(
                                div()
                                    .w(IP_COLUMN)
                                    .flex_shrink_0()
                                    .child(widgets::caption_text("column-ip", "IP 地址", tokens)),
                            )
                            .child(div().flex_1().min_w_0().child(widgets::caption_text(
                                "column-hostnames",
                                "Hostname",
                                tokens,
                            )))
                            .child(
                                div()
                                    .w(COMMENT_COLUMN)
                                    .flex_shrink_0()
                                    .child(widgets::caption_text("column-comment", "备注", tokens)),
                            )
                            .child(
                                div()
                                    .w(STATE_COLUMN)
                                    .flex_shrink_0()
                                    .text_center()
                                    .child(widgets::caption_text("column-state", "启用", tokens)),
                            )
                            .child(div().w(ACTION_COLUMN).flex_shrink_0()),
                    )
                    .children(entries.into_iter().enumerate().map(|(index, entry)| {
                        let entry_id = entry.id.clone();
                        let toggle_id = entry.id.clone();
                        let delete_entry = entry.clone();
                        let row_group = format!("entry-row-{entry_id}");
                        let is_last = index + 1 == entry_count;
                        let value_color = if entry.enabled {
                            tokens.text
                        } else {
                            tokens.text_muted
                        };
                        let hostnames = entry.hostnames.clone();
                        let comment = if entry.comment.is_empty() {
                            "—".to_owned()
                        } else {
                            entry.comment.clone()
                        };
                        let comment_tooltip = entry.comment.clone();

                        div()
                            .id(row_group.clone())
                            .group(row_group.clone())
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(44.))
                            .px(px(16.))
                            .when(!is_last, |this| {
                                this.border_b_1().border_color(tokens.border)
                            })
                            .hover(|this| this.bg(tokens.hover))
                            .child(
                                div().w(IP_COLUMN).flex_shrink_0().child(
                                    widgets::mono_text(
                                        format!("entry-ip-{entry_id}"),
                                        entry.address.clone(),
                                        &mono,
                                        tokens,
                                    )
                                    .text_color(value_color),
                                ),
                            )
                            .child(
                                div()
                                    .id(format!("entry-hostnames-cell-{entry_id}"))
                                    .flex_1()
                                    .min_w_0()
                                    .when(hostnames.chars().count() > 40, |this| {
                                        this.tooltip(move |window, cx| {
                                            Tooltip::new(hostnames.clone()).build(window, cx)
                                        })
                                    })
                                    .child(widgets::truncated(
                                        widgets::mono_text(
                                            format!("entry-hostnames-{entry_id}"),
                                            entry.hostnames.clone(),
                                            &mono,
                                            tokens,
                                        )
                                        .text_color(value_color),
                                    )),
                            )
                            .child(
                                div()
                                    .id(format!("entry-comment-cell-{entry_id}"))
                                    .w(COMMENT_COLUMN)
                                    .flex_shrink_0()
                                    .min_w_0()
                                    .when(comment_tooltip.chars().count() > 10, |this| {
                                        this.tooltip(move |window, cx| {
                                            Tooltip::new(comment_tooltip.clone()).build(window, cx)
                                        })
                                    })
                                    .child(widgets::truncated(widgets::secondary_text(
                                        format!("entry-comment-{entry_id}"),
                                        comment,
                                        tokens,
                                    ))),
                            )
                            .child(
                                div()
                                    .w(STATE_COLUMN)
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        Switch::new(format!("entry-enabled-{entry_id}"))
                                            .small()
                                            .checked(entry.enabled)
                                            .accessibility_label(format!(
                                                "启用记录 {} {}",
                                                entry.address, entry.hostnames
                                            ))
                                            .on_change(cx.listener(move |this, checked, _, cx| {
                                                this.set_entry_enabled(&toggle_id, *checked, cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .w(ACTION_COLUMN)
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_end()
                                    .child(
                                        Button::new(format!("delete-entry-{entry_id}"))
                                            .small()
                                            .ghost()
                                            .icon(Icon::new(IconName::Trash).size(px(14.)))
                                            .group_hover(row_group, |style| {
                                                style.text_color(tokens.danger)
                                            })
                                            .tooltip("删除记录")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_delete_entry_dialog(
                                                    &delete_entry,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                    }));
            }

            page = page
                .child(
                    widgets::card(tokens)
                        .child(widgets::card_header(
                            "add-entry",
                            IconName::CirclePlus,
                            "添加记录",
                            "只写入当前 Profile；提交前校验 IP 与 Hostname，多个 Hostname 用空格分隔。",
                            tokens,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap(px(12.))
                                .child(
                                    div().w(px(150.)).flex_shrink_0().child(self.field(
                                        tokens,
                                        "IP 地址",
                                        &self.ip_input,
                                    )),
                                )
                                .child(
                                    div().flex_1().min_w(px(200.)).child(self.field(
                                        tokens,
                                        "Hostname（空格分隔）",
                                        &self.hostnames_input,
                                    )),
                                )
                                .child(
                                    div().w(px(180.)).flex_shrink_0().child(self.field(
                                        tokens,
                                        "备注（可选）",
                                        &self.comment_input,
                                    )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(110.))
                                        .flex()
                                        .justify_end()
                                        .child(
                                            Button::new("add-entry")
                                                .primary()
                                                .icon(IconName::Plus)
                                                .label("添加记录")
                                                .disabled(!can_add)
                                                .on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.add_entry(window, cx);
                                                    },
                                                )),
                                        ),
                                ),
                        ),
                )
                .child(records);

            if let Some(preview) = &self.preview {
                page = page.child(self.render_preview(tokens, preview, &mono));
            }
        }

        page
    }

    fn render_preview(
        &self,
        tokens: &Tokens,
        preview: &PlanPreview,
        mono: &SharedString,
    ) -> impl IntoElement {
        let summary = preview
            .plan
            .as_ref()
            .map(|plan| widgets::summarize_diff(&plan.diff, PREVIEW_LINES));

        let mut card = widgets::card(tokens).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(widgets::icon(
                            IconName::FileDiff,
                            px(16.),
                            tokens.text_muted,
                        ))
                        .child(widgets::section_title("preview-title", "差异预览", tokens))
                        .child(widgets::chip(
                            "preview-readonly",
                            "只读",
                            tokens.text_secondary,
                            tokens.hover,
                        )),
                )
                .when_some(summary.as_ref(), |this, summary| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .font_family(mono.clone())
                            .text_size(widgets::SECONDARY_SIZE)
                            .child(
                                widgets::label("preview-added", format!("+{}", summary.added))
                                    .text_color(if summary.added > 0 {
                                        tokens.success
                                    } else {
                                        tokens.text_muted
                                    }),
                            )
                            .child(
                                widgets::label("preview-removed", format!("−{}", summary.removed))
                                    .text_color(if summary.removed > 0 {
                                        tokens.danger
                                    } else {
                                        tokens.text_muted
                                    }),
                            ),
                    )
                }),
        );

        card = card.child(widgets::secondary_text(
            "preview-message",
            preview.message.clone(),
            tokens,
        ));

        if let Some(notice) = &preview.conflict_notice {
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .p(px(10.))
                    .rounded(widgets::CONTROL_RADIUS)
                    .bg(tokens.warning_soft)
                    .child(widgets::icon(
                        IconName::TriangleAlert,
                        px(16.),
                        tokens.warning,
                    ))
                    .child(widgets::secondary_text(
                        "preview-conflict",
                        notice.clone(),
                        tokens,
                    )),
            );
        }

        match summary {
            Some(summary) if summary.lines.is_empty() => {
                card = card.child(
                    div()
                        .rounded(widgets::CONTROL_RADIUS)
                        .border_1()
                        .border_color(tokens.border)
                        .bg(tokens.background)
                        .child(widgets::empty_state(
                            "no-diff",
                            IconName::CircleCheck,
                            "没有差异",
                            "启用组合与当前系统 hosts 一致，无需应用。",
                            tokens,
                        )),
                );
            }
            Some(summary) => {
                card = card.child(widgets::diff_block(
                    "inline-diff",
                    &summary.lines,
                    mono,
                    tokens,
                ));
                if summary.total > summary.lines.len() {
                    card = card.child(widgets::caption_text(
                        "preview-truncated",
                        format!(
                            "共 {} 行 · 仅显示前 {} 行",
                            summary.total,
                            summary.lines.len()
                        ),
                        tokens,
                    ));
                }
            }
            None => {
                card = card.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .p(px(10.))
                        .rounded(widgets::CONTROL_RADIUS)
                        .bg(tokens.danger_soft)
                        .child(widgets::icon(IconName::CircleAlert, px(16.), tokens.danger))
                        .child(
                            widgets::secondary_text(
                                "preview-error",
                                "无法生成差异预览；请查看底部状态栏了解原因。",
                                tokens,
                            )
                            .text_color(tokens.danger),
                        ),
                );
            }
        }

        card
    }

    /// Applies the choice a segmented control reports, or only redraws when
    /// the click left nothing selected.
    fn apply_segment(
        weak: &gpui::WeakEntity<Self>,
        checks: &[bool],
        window: &mut Window,
        cx: &mut App,
        apply: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        weak.update(cx, |this, cx| {
            if checks.iter().any(|checked| *checked) {
                apply(this, window, cx);
            }
            cx.notify();
        })
        .ok();
    }

    fn theme_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.controller.preferences().theme;
        let weak = cx.entity().downgrade();
        widgets::segmented(
            "theme-choice",
            "主题",
            theme::ALL_THEMES
                .into_iter()
                .map(|choice| {
                    widgets::Segment::new(
                        format!("theme-{}", theme::label(choice)),
                        theme::label(choice),
                        Some(match choice {
                            ColorTheme::System => IconName::Monitor,
                            ColorTheme::Light => IconName::Sun,
                            ColorTheme::Dark => IconName::Moon,
                        }),
                        current == choice,
                    )
                })
                .collect(),
        )
        .on_click(move |checks, window, cx| {
            let choice = checks
                .iter()
                .position(|checked| *checked)
                .and_then(|index| theme::ALL_THEMES.get(index).copied());
            Self::apply_segment(&weak, checks, window, cx, move |this, window, cx| {
                if let Some(choice) = choice {
                    this.apply_preference(window, "theme", choice.as_str(), cx);
                }
            });
        })
    }

    fn motion_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.controller.preferences().reduce_motion;
        let weak = cx.entity().downgrade();
        widgets::segmented(
            "motion-choice",
            "减少动态效果",
            MOTION_CHOICES
                .into_iter()
                .map(|(choice, label)| {
                    widgets::Segment::new(format!("motion-{label}"), label, None, current == choice)
                })
                .collect(),
        )
        .on_click(move |checks, window, cx| {
            let choice = checks
                .iter()
                .position(|checked| *checked)
                .and_then(|index| MOTION_CHOICES.get(index).copied());
            Self::apply_segment(&weak, checks, window, cx, move |this, window, cx| {
                if let Some((choice, _)) = choice {
                    this.apply_preference(window, "reduce-motion", choice.as_str(), cx);
                }
            });
        })
    }

    fn backup_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const COUNTS: [usize; 3] = [10, 20, 50];
        let current = self.controller.preferences().backup_retention;
        let weak = cx.entity().downgrade();
        widgets::segmented(
            "backup-retention-choice",
            "自动备份保留数量",
            COUNTS
                .into_iter()
                .map(|count| {
                    widgets::Segment::new(
                        format!("backup-retention-{count}"),
                        format!("{count} 份"),
                        None,
                        current == count,
                    )
                })
                .collect(),
        )
        .on_click(move |checks, window, cx| {
            let count = checks
                .iter()
                .position(|checked| *checked)
                .and_then(|index| COUNTS.get(index).copied());
            Self::apply_segment(&weak, checks, window, cx, move |this, window, cx| {
                if let Some(count) = count {
                    this.apply_preference(window, "backup-retention", &count.to_string(), cx);
                }
            });
        })
    }

    fn settings_section(
        key: &str,
        icon_name: IconName,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        rows: Vec<Div>,
        tokens: &Tokens,
    ) -> Div {
        let mut section = widgets::card(tokens).gap_0().p_0().overflow_hidden();
        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(16.))
                .pt(px(14.))
                .pb(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(widgets::icon(icon_name, px(16.), tokens.text_muted))
                        .child(widgets::section_title(
                            format!("{key}-title"),
                            title,
                            tokens,
                        )),
                )
                .child(widgets::secondary_text(
                    format!("{key}-description"),
                    description,
                    tokens,
                )),
        );
        for row in rows {
            section = section.child(
                div()
                    .px(px(16.))
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(row),
            );
        }
        section
    }

    fn render_settings(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let preferences = self.controller.preferences().clone();
        let show_tray = preferences.show_tray;
        let close_action = preferences.close_action;
        let mono = cx.theme().mono_font_family.clone();

        let appearance = Self::settings_section(
            "appearance",
            IconName::Palette,
            "外观",
            "浅色与暗黑使用中性灰表面、蓝色主操作；绿色只表示成功。",
            vec![
                widgets::setting_row(
                    "setting-theme",
                    "主题",
                    Some("跟随系统时随 macOS 的浅色/暗黑外观自动切换。".into()),
                    self.theme_control(cx),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-motion",
                    "减少动态效果",
                    Some("跟随系统时按 macOS 的“减少动态效果”设置。".into()),
                    self.motion_control(cx),
                    tokens,
                ),
            ],
            tokens,
        );

        let general = Self::settings_section(
            "general",
            IconName::SlidersHorizontal,
            "通用",
            "只影响本机上的 CrabHosts 行为。",
            vec![
                widgets::setting_row(
                    "setting-launch-at-login",
                    "登录时启动 CrabHosts",
                    Some(
                        format!(
                            "登录项状态：{}",
                            login_item_label(self.controller.login_item_status())
                        )
                        .into(),
                    ),
                    Switch::new("launch-at-login")
                        .checked(preferences.launch_at_login)
                        .on_change(cx.listener(|this, checked, window, cx| {
                            this.apply_preference(
                                window,
                                "launch-at-login",
                                if *checked { "true" } else { "false" },
                                cx,
                            );
                        })),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-show-tray",
                    "显示菜单栏图标",
                    Some("在菜单栏提供 CrabHosts 图标和快捷菜单。".into()),
                    Switch::new("show-tray")
                        .checked(show_tray)
                        .on_change(cx.listener(|this, checked, window, cx| {
                            this.apply_preference(
                                window,
                                "show-tray",
                                if *checked { "true" } else { "false" },
                                cx,
                            );
                        })),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-close-action",
                    "关闭窗口时隐藏到菜单栏",
                    Some("关闭后从菜单栏图标重新打开；关闭此项则关闭窗口即退出。".into()),
                    Switch::new("close-action-tray")
                        .checked(close_action == CloseAction::Tray)
                        .disabled(!show_tray)
                        .on_change(cx.listener(|this, checked, window, cx| {
                            this.apply_preference(
                                window,
                                "close-action",
                                if *checked { "tray" } else { "quit" },
                                cx,
                            );
                        })),
                    tokens,
                ),
            ],
            tokens,
        );

        let backup = Self::settings_section(
            "backup",
            IconName::Archive,
            "备份",
            "每次成功应用前都会创建备份；这里只决定保留多少份。",
            vec![widgets::setting_row(
                "setting-backup-retention",
                "自动备份保留数量",
                Some("降低上限不会立即删除文件，下次成功应用后才清理更旧的备份。".into()),
                self.backup_control(cx),
                tokens,
            )],
            tokens,
        );

        let preferences_path =
            crabhosts_desktop_app::DesktopPreferences::path(self.controller.storage().paths())
                .display()
                .to_string();
        let preferences_tooltip = preferences_path.clone();
        let about = Self::settings_section(
            "about",
            IconName::Info,
            "关于",
            "CrabHosts · GPUI 迁移原型",
            vec![
                widgets::setting_row(
                    "about-version",
                    "版本",
                    None,
                    widgets::secondary_text(
                        "about-version-value",
                        format!("{}（GPUI 0.3 · 组件 1.0）", env!("CARGO_PKG_VERSION")),
                        tokens,
                    ),
                    tokens,
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(12.))
                    .child(widgets::body_text(
                        "about-preferences-title",
                        "偏好文件",
                        tokens,
                    ))
                    .child(
                        div()
                            .id("about-preferences-path")
                            .tooltip(move |window, cx| {
                                Tooltip::new(preferences_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                widgets::mono_text(
                                    "about-preferences-value",
                                    preferences_path.clone(),
                                    &mono,
                                    tokens,
                                )
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_middle(),
                            ),
                    ),
            ],
            tokens,
        );

        let mut sections = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .max_w(px(860.))
            .child(appearance)
            .child(general)
            .child(backup)
            .child(about);

        #[cfg(debug_assertions)]
        {
            let busy = self.controller.helper_busy();
            sections = sections.child(Self::settings_section(
                "debug",
                IconName::Wrench,
                "开发验证",
                "仅调试构建可见；用于验证 Helper 忙碌时的退出与重复应用保护。",
                vec![widgets::setting_row(
                    "debug-helper-busy",
                    "模拟 Helper 忙碌",
                    None,
                    Switch::new("debug-helper-busy")
                        .checked(busy)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.controller.set_helper_busy(*checked);
                            native::set_helper_busy(*checked);
                            this.set_status(
                                if *checked {
                                    "已模拟 Helper 忙碌；完成前不能退出或重复应用。"
                                } else {
                                    "已结束模拟 Helper 忙碌。"
                                },
                                cx,
                            );
                        })),
                    tokens,
                )],
                tokens,
            ));
        }

        div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .size_full()
            .overflow_y_scroll()
            .child(self.page_header(
                tokens,
                widgets::title_text("page-title", "设置", tokens),
                "偏好只保存在本机；不会进入 Profile 同步文档",
                self.refresh_button(tokens, cx),
            ))
            .child(sections)
    }

    fn render_status(&self, tokens: &Tokens, cx: &App) -> impl IntoElement {
        let (color, glyph) = match self.status_kind {
            StatusKind::Info => (tokens.primary, None),
            StatusKind::Warning => (tokens.warning, Some(IconName::TriangleAlert)),
            StatusKind::Error => (tokens.danger, Some(IconName::CircleAlert)),
        };
        let message_color = match self.status_kind {
            StatusKind::Error => tokens.danger,
            StatusKind::Info | StatusKind::Warning => tokens.text_secondary,
        };
        let hosts_path = self
            .controller
            .storage()
            .paths()
            .hosts_file
            .display()
            .to_string();
        let hosts_tooltip = hosts_path.clone();

        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(36.))
            .px(px(24.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(tokens.border)
            .bg(tokens.surface)
            .child(match glyph {
                Some(name) => widgets::icon(name, px(14.), color).into_any_element(),
                None => div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
            })
            .child(
                div().flex_1().min_w_0().child(widgets::truncated(
                    widgets::label("status-message", self.status.clone())
                        .text_size(widgets::SECONDARY_SIZE)
                        .line_height(px(18.))
                        .text_color(message_color),
                )),
            )
            .child(
                div()
                    .id("status-hosts")
                    .max_w(px(300.))
                    .min_w_0()
                    .tooltip(move |window, cx| {
                        Tooltip::new(hosts_tooltip.clone()).build(window, cx)
                    })
                    .child(
                        widgets::label("status-hosts-value", format!("系统 hosts：{hosts_path}"))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(widgets::CAPTION_SIZE)
                            .line_height(px(16.))
                            .text_color(tokens.text_muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle(),
                    ),
            )
    }
}

fn login_item_label(status: LoginItemStatus) -> &'static str {
    match status {
        LoginItemStatus::Enabled => "已启用",
        LoginItemStatus::RequiresApproval => "等待系统批准",
        LoginItemStatus::NotInstalled => "未启用",
        LoginItemStatus::Unavailable => "当前不可用",
    }
}

impl Render for PrototypeApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = theme::tokens(cx);
        let content = match self.page {
            Page::Profiles => self.render_profiles(&tokens, cx).into_any_element(),
            Page::Settings => self.render_settings(&tokens, cx).into_any_element(),
        };

        div()
            .flex()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.text)
            .child(self.render_sidebar(&tokens, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(div().flex().flex_1().min_h_0().child(content))
                    .child(self.render_status(&tokens, cx)),
            )
    }
}
