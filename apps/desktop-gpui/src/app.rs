use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use crabhosts_desktop_app::helper;
use crabhosts_desktop_app::{
    ApplyAuthorization, ApplyConfirmation, CloseAction, ColorTheme, Density, DesktopController,
    EntryEdit, EntryView, HelperAction, HelperState, LoginItemStatus, MotionPreference,
    PlanPreview, PreferenceOutcome,
};
use gpui::{
    App, AppContext, ClipboardItem, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants},
    checkbox::Checkbox,
    dialog::DialogFooter,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;

use crate::theme::Tokens;
use crate::{native, runtime, theme, widgets};

mod search;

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

const DENSITY_CHOICES: [(Density, &str); 2] =
    [(Density::Comfortable, "舒适"), (Density::Compact, "紧凑")];

/// Lines of a diff shown inline before the note about the rest.
const PREVIEW_LINES: usize = 12;

/// Position of the diff preview among the children of the Profiles page:
/// header, add form, record table, preview.
const PREVIEW_ITEM_INDEX: usize = 3;

// Fixed columns of the record table; the hostname column takes what is left.
const SELECT_COLUMN: Pixels = px(26.);
const IP_COLUMN: Pixels = px(132.);
const COMMENT_COLUMN: Pixels = px(140.);
const STATE_COLUMN: Pixels = px(44.);
const ACTION_COLUMN: Pixels = px(56.);
const ENTRY_LIST_MAX_HEIGHT: f32 = 360.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewerTab {
    Diff,
    SystemHosts,
}

/// The full-screen, read-only preview viewer. Wrap and line numbers are
/// session-only state and never enter DesktopPreferences.
struct PreviewViewer {
    tab: ViewerTab,
    wrap: bool,
    gutter: bool,
    diff: String,
    hosts: Result<String, String>,
    scroll: ScrollHandle,
}

#[derive(Clone)]
struct DeleteProfileTarget {
    name: String,
    entry_count: usize,
    enabled_count: usize,
    is_active: bool,
}

pub struct DesktopApp {
    controller: DesktopController,
    page: Page,
    preview: Option<PlanPreview>,
    status: SharedString,
    status_kind: StatusKind,
    profiles_scroll: ScrollHandle,
    entries_scroll: ScrollHandle,
    profile_name_input: Entity<InputState>,
    ip_input: Entity<InputState>,
    hostnames_input: Entity<InputState>,
    comment_input: Entity<InputState>,
    profile_search_input: Entity<InputState>,
    global_search_input: Entity<InputState>,
    edit_ip_input: Entity<InputState>,
    edit_hostnames_input: Entity<InputState>,
    edit_comment_input: Entity<InputState>,
    delete_confirm_input: Entity<InputState>,
    edit_target: Option<EntryEdit>,
    edit_error: Option<String>,
    delete_target: Option<DeleteProfileTarget>,
    delete_error: Option<String>,
    selected_entries: HashSet<String>,
    global_search_open: bool,
    global_search_active: usize,
    global_search_scroll: ScrollHandle,
    global_search_return_focus: Option<FocusHandle>,
    located_entry: Option<String>,
    viewer: Option<PreviewViewer>,
    viewer_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl DesktopApp {
    pub fn new(controller: DesktopController, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let profile_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如：local-dev"));
        let ip_input = cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1"));
        let hostnames_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("api.local admin.local"));
        let comment_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("本地开发（可选）"));
        let profile_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索当前 Profile 的域名或 IP"));
        let global_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入域名或 IP，搜索全部 Profile"));
        let edit_ip_input = cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1"));
        let edit_hostnames_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("api.local web.local"));
        let edit_comment_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("用途说明（可选）"));
        let delete_confirm_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入要删除的 Profile 名称"));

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
        for input in [&edit_ip_input, &edit_hostnames_input, &edit_comment_input] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this: &mut Self,
                 _state: &Entity<InputState>,
                 event: &InputEvent,
                 window: &mut Window,
                 cx: &mut Context<Self>| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } if this.submit_edit_entry(cx) => {
                        window.close_dialog(cx);
                    }
                    _ => {}
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &profile_search_input,
            window,
            |this: &mut Self,
             _state: &Entity<InputState>,
             event: &InputEvent,
             _window: &mut Window,
             cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    this.profile_search_changed(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &global_search_input,
            window,
            |this: &mut Self,
             _state: &Entity<InputState>,
             event: &InputEvent,
             window: &mut Window,
             cx: &mut Context<Self>| match event {
                InputEvent::Change => this.global_search_changed(cx),
                InputEvent::PressEnter { .. } => this.open_active_global_result(window, cx),
                _ => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &delete_confirm_input,
            window,
            |this: &mut Self,
             _state: &Entity<InputState>,
             event: &InputEvent,
             window: &mut Window,
             cx: &mut Context<Self>| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } if this.submit_delete_profile(cx) => {
                    window.close_dialog(cx);
                }
                _ => {}
            },
        ));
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

        let mut app = Self {
            controller,
            page: Page::Profiles,
            preview: None,
            status: status.into(),
            status_kind,
            profiles_scroll: ScrollHandle::new(),
            entries_scroll: ScrollHandle::new(),
            profile_name_input,
            ip_input,
            hostnames_input,
            comment_input,
            profile_search_input,
            global_search_input,
            edit_ip_input,
            edit_hostnames_input,
            edit_comment_input,
            delete_confirm_input,
            edit_target: None,
            edit_error: None,
            delete_target: None,
            delete_error: None,
            selected_entries: HashSet::new(),
            global_search_open: false,
            global_search_active: 0,
            global_search_scroll: ScrollHandle::new(),
            global_search_return_focus: None,
            located_entry: None,
            viewer: None,
            viewer_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        if app.controller.helper_state() == HelperState::Checking {
            app.spawn_helper_check(cx);
        }
        app
    }

    pub(crate) fn helper_busy(&self) -> bool {
        self.controller.helper_busy()
    }

    pub(crate) fn tray_menu_state(&self) -> native::TrayMenuState {
        let profiles = self.controller.profile_views();
        let active_count = profiles.iter().filter(|profile| profile.active).count();
        let names = self.controller.active_profile_names();
        native::TrayMenuState {
            active_count,
            active_profile_names: if names.is_empty() {
                "无".to_owned()
            } else {
                names.join("、")
            },
            in_sync: self.controller.active_set_in_sync(),
            activation_loaded: self.controller.activation_load_error().is_none(),
            profiles: profiles
                .into_iter()
                .map(|profile| native::TrayProfile {
                    id: profile.id,
                    name: profile.name,
                    entry_count: profile.entry_count,
                    selected: profile.selected,
                    active: profile.active,
                })
                .collect(),
        }
    }

    pub(crate) fn select_profile_from_tray(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .controller
            .document()
            .profiles
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.name.clone())
        else {
            return;
        };
        self.page = Page::Profiles;
        self.select_profile(&name, window, cx);
    }

    pub(crate) fn request_apply_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_apply(window, cx);
    }

    /// Probes the Helper once on a worker thread. The state machine itself
    /// stays in the controller; this only delivers the blocking result back
    /// to the UI thread.
    fn spawn_helper_check(&mut self, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = executor.spawn(async { helper::check_helper() }).await;
            this.update(cx, |this, cx| {
                let message = status.message.clone();
                this.controller.set_helper_status(status);
                this.set_status(message, cx);
            })
            .ok();
        })
        .detach();
    }

    fn start_helper_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.controller.begin_helper_action() else {
            return;
        };
        native::set_helper_busy(true);
        self.set_status(
            match action {
                HelperAction::Recheck => "正在重新检查 Helper 授权状态…",
                HelperAction::Register => "正在注册 Helper，请按 macOS 提示完成授权…",
            },
            cx,
        );
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = executor
                .spawn(async move { helper::register_helper(action == HelperAction::Recheck) })
                .await;
            this.update(cx, |this, cx| {
                native::set_helper_busy(false);
                this.controller.finish_helper_action(status);
                let message = this.controller.helper_status().message.clone();
                this.set_status(message, cx);
            })
            .ok();
        })
        .detach();
    }

    fn open_helper_install_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.controller.helper_state();
        let title = if state == HelperState::NotInstalled {
            "安装系统写入 Helper？"
        } else {
            "安装或更新系统写入 Helper？"
        };
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            alert
                .title(title)
                .description(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            "CrabHosts 将通过系统安装或更新最小权限写入 Helper。macOS 会请求一次管理员授权。",
                        )
                        .child("· 此操作只安装或更新 Helper，不会修改系统 hosts。")
                        .child("· 日常应用仍需确认差异和备份，但不再重复询问管理员密码。")
                        .child("· 不会在应用启动或点击应用时自动安装 Helper。"),
                )
                .confirm()
                .ok_text("安装/更新 Helper")
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    weak.update(cx, |this, cx| this.start_helper_action(cx))
                        .ok();
                    true
                })
        });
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
                self.selected_entries.clear();
                self.located_entry = None;
                self.entries_scroll.scroll_to_item(0);
                let profile_count = self.controller.document().profiles.len();
                self.set_status(format!("已重新加载 {profile_count} 个 Profile。"), cx);
            }
            Err(error) => self.set_error(error, cx),
        }
    }

    fn select_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_entries.clear();
        self.clear_profile_search(window, cx);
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

    fn create_profile_from_name(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.controller.create_profile(name, false) {
            Ok(report) => {
                self.preview = None;
                self.selected_entries.clear();
                self.clear_profile_search(window, cx);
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
                        success_for_update.set(this.create_profile_from_name(&name, window, cx));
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
                self.selected_entries.clear();
                self.clear_profile_search(window, cx);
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
                                this.selected_entries.remove(&id);
                                if this.located_entry.as_deref() == Some(id.as_str()) {
                                    this.located_entry = None;
                                }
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

    fn open_edit_entry_dialog(
        &mut self,
        entry: &EntryView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = match self.controller.begin_edit_entry(&entry.id) {
            Ok(edit) => edit,
            Err(error) => {
                self.set_error(error, cx);
                return;
            }
        };
        self.edit_ip_input.update(cx, |state, cx| {
            state.set_value(edit.original.ip.clone(), window, cx)
        });
        self.edit_hostnames_input.update(cx, |state, cx| {
            state.set_value(edit.original.hostnames.join(" "), window, cx)
        });
        self.edit_comment_input.update(cx, |state, cx| {
            state.set_value(
                edit.original.comment.clone().unwrap_or_default(),
                window,
                cx,
            )
        });
        self.edit_error = None;
        let profile_name = edit.profile_name.clone();
        self.edit_target = Some(edit);

        let ip_input = self.edit_ip_input.clone();
        let hostnames_input = self.edit_hostnames_input.clone();
        let comment_input = self.edit_comment_input.clone();
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let tokens = theme::tokens(cx);
            let ip = ip_input.read(cx).value().to_string();
            let hostnames = hostnames_input.read(cx).value().to_string();
            let comment = comment_input.read(cx).value().to_string();
            let valid = crabhosts_desktop_app::draft_entry(&ip, &hostnames, &comment).is_ok();
            let error = weak
                .upgrade()
                .and_then(|entity| entity.read(cx).edit_error.clone());
            let weak_cancel = weak.clone();
            let weak_save = weak.clone();

            alert
                .title("编辑 Hosts 记录")
                .description(format!(
                    "Profile「{profile_name}」· 仅保存到 Profile，不会修改系统 hosts。"
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(widgets::secondary_text("edit-ip-label", "IP 地址", &tokens))
                        .child(Input::new(&ip_input).aria_label("编辑 IP 地址"))
                        .child(widgets::secondary_text(
                            "edit-hostnames-label",
                            "Hostname（多个使用空格分隔）",
                            &tokens,
                        ))
                        .child(Input::new(&hostnames_input).aria_label("编辑 Hostname"))
                        .child(widgets::secondary_text(
                            "edit-comment-label",
                            "备注（可选）",
                            &tokens,
                        ))
                        .child(Input::new(&comment_input).aria_label("编辑备注"))
                        .when_some(error, |this, error| {
                            this.child(
                                widgets::secondary_text("edit-entry-error", error, &tokens)
                                    .text_color(tokens.danger),
                            )
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(Button::new("edit-entry-cancel").label("取消").on_click(
                            move |_, window, cx| {
                                weak_cancel
                                    .update(cx, |this, cx| {
                                        this.edit_target = None;
                                        this.edit_error = None;
                                        this.set_status("已取消编辑记录。", cx);
                                    })
                                    .ok();
                                window.close_dialog(cx);
                            },
                        ))
                        .child(
                            Button::new("edit-entry-save")
                                .primary()
                                .label("保存修改")
                                .disabled(!valid)
                                .on_click(move |_, window, cx| {
                                    let saved = weak_save
                                        .update(cx, |this, cx| this.submit_edit_entry(cx))
                                        .unwrap_or(false);
                                    if saved {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
                .on_ok({
                    let weak = weak.clone();
                    move |_, _, cx| {
                        weak.update(cx, |this, cx| this.submit_edit_entry(cx))
                            .unwrap_or(false)
                    }
                })
        });
    }

    fn submit_edit_entry(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.edit_target.clone() else {
            return false;
        };
        let ip = self.edit_ip_input.read(cx).value().trim().to_owned();
        let hostnames = self.edit_hostnames_input.read(cx).value().trim().to_owned();
        let comment = self.edit_comment_input.read(cx).value().trim().to_owned();
        match self
            .controller
            .commit_edit_entry(&edit, &ip, &hostnames, &comment)
        {
            Ok(()) => {
                self.edit_target = None;
                self.edit_error = None;
                self.selected_entries.clear();
                self.located_entry = None;
                self.entries_scroll.scroll_to_item(0);
                self.preview = None;
                self.set_status(
                    format!(
                        "已保存记录修改；系统 hosts 未修改。{}",
                        if self.controller.activation_load_error().is_some() {
                            "启用状态加载失败，暂不能预览或应用。"
                        } else {
                            ""
                        }
                    ),
                    cx,
                );
                true
            }
            Err(error) => {
                self.edit_error = Some(error.clone());
                self.set_error(error, cx);
                false
            }
        }
    }

    fn open_delete_profile_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .controller
            .profile_views()
            .into_iter()
            .find(|profile| profile.selected)
        else {
            return;
        };
        let is_last = self.controller.profile_views().len() == 1;
        let target = DeleteProfileTarget {
            name: profile.name.clone(),
            entry_count: profile.entry_count,
            enabled_count: profile.enabled_count,
            is_active: profile.active,
        };
        self.delete_error = None;
        self.delete_target = Some(target.clone());
        self.delete_confirm_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        let confirm_input = self.delete_confirm_input.clone();
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let tokens = theme::tokens(cx);
            let confirmation = confirm_input.read(cx).value().to_string();
            let can_delete = confirmation == target.name;
            let error = weak
                .upgrade()
                .and_then(|entity| entity.read(cx).delete_error.clone());
            let weak_cancel = weak.clone();
            let weak_delete = weak.clone();

            alert
                .title("删除这个 Profile？")
                .description(format!(
                    "Profile「{}」· {} 条记录 · {} 条已启用。输入完全一致的名称后才能永久删除。",
                    target.name, target.entry_count, target.enabled_count
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(widgets::secondary_text(
                            "delete-profile-warning",
                            "删除后无法撤销：Profile 及其全部记录将从 CrabHosts 配置中永久移除。",
                            &tokens,
                        )
                        .text_color(tokens.danger))
                        .child(widgets::secondary_text(
                            "delete-profile-system",
                            if target.is_active {
                                "该 Profile 当前已启用；删除只更新 Profile 和本机启用状态，系统 hosts 保持现状，后续应用才会移除其贡献。"
                            } else {
                                "不会修改系统 hosts 或其现有托管内容。"
                            },
                            &tokens,
                        ))
                        .child(widgets::secondary_text(
                            "delete-profile-backups",
                            "不会删除已经生成的备份。",
                            &tokens,
                        ))
                        .when(is_last, |this| {
                            this.child(widgets::secondary_text(
                                "delete-profile-last",
                                "这是最后一个 Profile；删除后列表将为空，可重新新建。",
                                &tokens,
                            ))
                        })
                        .child(widgets::secondary_text(
                            "delete-profile-prompt",
                            format!("请输入 Profile 名称「{}」以确认", target.name),
                            &tokens,
                        ))
                        .child(
                            Input::new(&confirm_input).aria_label("确认删除 Profile 名称"),
                        )
                        .child(widgets::secondary_text(
                            "delete-profile-hint",
                            "名称需完全一致（区分大小写），确认按钮才会可用。",
                            &tokens,
                        ))
                        .when_some(error, |this, error| {
                            this.child(
                                widgets::secondary_text(
                                    "delete-profile-error",
                                    error,
                                    &tokens,
                                )
                                .text_color(tokens.danger),
                            )
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("delete-profile-cancel")
                                .label("取消")
                                .on_click(move |_, window, cx| {
                                    weak_cancel
                                        .update(cx, |this, cx| {
                                            this.delete_target = None;
                                            this.delete_error = None;
                                            this.set_status("已取消删除 Profile。", cx);
                                        })
                                        .ok();
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("delete-profile-confirm")
                                .debug_selector(|| "delete-profile-confirm".into())
                                .danger()
                                .label("删除 Profile")
                                .disabled(!can_delete)
                                .on_click(move |_, window, cx| {
                                    let deleted = weak_delete
                                        .update(cx, |this, cx| this.submit_delete_profile(cx))
                                        .unwrap_or(false);
                                    if deleted {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
                .on_ok({
                    let weak = weak.clone();
                    move |_, _, cx| {
                        weak.update(cx, |this, cx| this.submit_delete_profile(cx))
                            .unwrap_or(false)
                    }
                })
        });
    }

    fn submit_delete_profile(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.delete_target.clone() else {
            return false;
        };
        let confirmation = self.delete_confirm_input.read(cx).value().to_string();
        if confirmation != target.name {
            let message = "删除已取消：必须输入完全一致的 Profile 名称。".to_owned();
            self.delete_error = Some(message.clone());
            self.set_error(message, cx);
            return false;
        }
        match self.controller.delete_profile(&target.name, &confirmation) {
            Ok(report) => {
                self.delete_target = None;
                self.delete_error = None;
                self.preview = None;
                self.selected_entries.clear();
                let message = report.activation_warning.unwrap_or_else(|| {
                    format!(
                        "已删除 Profile {:?}；系统 hosts 与备份未修改。",
                        report.name
                    )
                });
                self.set_status(message, cx);
                true
            }
            Err(error) => {
                self.delete_error = Some(error.clone());
                self.set_error(error, cx);
                false
            }
        }
    }

    fn open_import_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.controller.selected().map(str::to_owned) else {
            self.set_error("请先选择一个 Profile。", cx);
            return;
        };
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            let name = name.clone();
            alert
                .title("导入系统 hosts 记录？")
                .description(format!(
                    "将把系统 hosts 中的记录合并到 Profile「{name}」。同 IP 且启用状态一致的记录会合并 Hostname；其余记录按新记录加入。只会修改 CrabHosts 保存的 Profile，不会修改系统 hosts。"
                ))
                .confirm()
                .ok_text("确认导入")
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    weak.update(cx, |this, cx| {
                        match this.controller.import_from_system_hosts() {
                            Ok(report) => {
                                this.preview = None;
                                this.selected_entries.clear();
                                this.set_status(
                                    format!(
                                        "已把 {} 条系统 hosts 记录合并到 Profile {:?}；系统 hosts 未修改。",
                                        report.merged, report.profile_name
                                    ),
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

    fn toggle_entry_selected(&mut self, entry_id: &str, selected: bool, cx: &mut Context<Self>) {
        if selected {
            self.selected_entries.insert(entry_id.to_owned());
        } else {
            self.selected_entries.remove(entry_id);
        }
        cx.notify();
    }

    fn set_all_entries_selected(&mut self, selected: bool, cx: &mut Context<Self>) {
        self.selected_entries.clear();
        if selected {
            self.selected_entries.extend(
                self.visible_entry_views(cx)
                    .into_iter()
                    .map(|entry| entry.id),
            );
        }
        cx.notify();
    }

    fn open_delete_selected_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected: Vec<EntryView> = self
            .controller
            .entry_views()
            .into_iter()
            .filter(|entry| self.selected_entries.contains(&entry.id))
            .collect();
        if selected.is_empty() {
            return;
        }
        let ids: Vec<String> = selected.iter().map(|entry| entry.id.clone()).collect();
        let count = ids.len();
        let mut summary = String::new();
        for entry in &selected {
            summary.push_str(&format!(
                "{}  {}  ·  {}\n",
                entry.address,
                entry.hostnames,
                if entry.enabled {
                    "已启用"
                } else {
                    "已禁用"
                }
            ));
        }
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            let ids = ids.clone();
            alert
                .title(format!("删除所选的 {count} 条记录？"))
                .description(format!(
                    "批量删除 · 将永久移除所选映射，删除后无法撤销。\n仅更新 Profile；系统 hosts 不会立即变化，已有备份也不会删除。\n\n{summary}"
                ))
                .confirm()
                .ok_text("删除记录")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, _, cx| {
                    let ids = ids.clone();
                    weak.update(cx, |this, cx| {
                        match this.controller.remove_entries(&ids) {
                            Ok(removed) => {
                                for id in &ids {
                                    this.selected_entries.remove(id);
                                    if this.located_entry.as_deref() == Some(id.as_str()) {
                                        this.located_entry = None;
                                    }
                                }
                                this.preview = None;
                                this.set_status(
                                    format!(
                                        "已从 Profile 删除 {removed} 条记录；系统 hosts 与备份未修改。"
                                    ),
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
            if let Some(message) = self.controller.apply_block_message() {
                // Without a ready Helper the confirmation layer cannot be
                // honored. Revoke the pending plan and explain what has to
                // happen first.
                self.controller.cancel_apply_confirmation();
                self.set_error(message, cx);
                return;
            }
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
            ApplyAuthorization::HelperNotReady { message } => self.set_error(message, cx),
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

    fn install_cli(&mut self, cx: &mut Context<Self>) {
        match crabhosts_desktop_app::cli_install::install_bundled_cli() {
            Ok(report) => self.set_status(
                format!(
                    "已安装 crab：{}；PATH 配置保存在 {}。请打开新的终端窗口后运行 crab --help。",
                    report.link.display(),
                    report.profile.display()
                ),
                cx,
            ),
            Err(error) => {
                self.set_error(format!("crab 命令行工具安装失败：{error}"), cx);
            }
        }
    }

    fn open_backups(&mut self, cx: &mut Context<Self>) {
        let directory = self.controller.storage().paths().backups_dir.clone();
        if let Err(error) = std::fs::create_dir_all(&directory) {
            self.set_error(format!("无法创建备份目录：{error}"), cx);
            return;
        }
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("open").arg(&directory).status();
        #[cfg(not(target_os = "macos"))]
        let result = Err::<std::process::ExitStatus, std::io::Error>(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening the backup directory is currently supported only on macOS",
        ));
        match result {
            Ok(status) if status.success() => self.set_status("已打开备份目录。", cx),
            Ok(status) => self.set_error(format!("打开备份目录失败：{status}"), cx),
            Err(error) => self.set_error(format!("打开备份目录失败：{error}"), cx),
        }
    }

    fn open_reset_preferences_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current_retention = self.controller.preferences().backup_retention;
        let lowers_backups = current_retention > 20;
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            let description = if lowers_backups {
                format!(
                    "将把桌面偏好重置为默认值，其中备份保留上限会从 {current_retention} 份降到 20 份。超出新上限的旧自动备份将在后续成功应用时永久清理（不会立即删除）。不会删除 Profile 或修改系统 hosts。"
                )
            } else {
                "将重置启动、Tray、外观、密度与备份保留数量等桌面偏好，不会删除 Profile 或修改系统 hosts。".to_owned()
            };
            alert
                .title(if lowers_backups {
                    "恢复默认并降低备份保留上限？"
                } else {
                    "恢复默认偏好设置？"
                })
                .description(description)
                .confirm()
                .ok_text("恢复默认")
                .ok_variant(if lowers_backups {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Primary
                })
                .cancel_text("取消")
                .centered()
                .on_ok(move |_, window, cx| {
                    weak.update(cx, |this, cx| this.reset_preferences(window, cx))
                        .ok();
                    true
                })
        });
    }

    fn reset_preferences(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        match self.controller.reset_preferences() {
            PreferenceOutcome::Applied { message } => {
                theme::apply(self.controller.preferences().theme, cx);
                self.sync_platform_preferences(cx);
                self.set_status(message, cx);
            }
            PreferenceOutcome::Rejected { message } => self.set_error(message, cx),
            PreferenceOutcome::ConfirmationRequired { .. } => {}
        }
    }

    fn open_safety_facts_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title("安全与事实边界")
                .description(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child("· Profile 编辑、Tray 切换及启用/停用开关都不会隐式修改系统 hosts")
                        .child("· 启用组合只保存到本机 activation.json，不进入 Profile 同步文档")
                        .child("· 真实写入需要最新差异计划、显式确认与自动备份")
                        .child("· Helper 仅在安装或更新时请求管理员授权，日常写入不重复询问密码")
                        .child(
                            "桌面偏好只保存在本机 preferences.json，不进入 Profile 同步文档。备份保留数量只在桌面端成功应用后清理最旧的受管自动备份。",
                        ),
                )
                .confirm()
                .show_cancel(false)
                .ok_text("知道了")
                .centered()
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
        let show_profile_counts = self.controller.preferences().show_profile_counts;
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
                            .child(widgets::caption_text(
                                "brand-tag",
                                "系统 hosts 管理",
                                tokens,
                            )),
                    ),
            )
            .child(
                div().px(px(12.)).pb(px(8.)).child(
                    Button::new("open-global-search")
                        .outline()
                        .w_full()
                        .icon(IconName::Search)
                        .label("搜索全部解析")
                        .tooltip("搜索全部 Profile（⌘K / Ctrl K）")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_global_search(window, cx);
                        })),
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
                                    .children({
                                        let mut children = vec![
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
                                        ];
                                        if show_profile_counts {
                                            children.push(
                                                widgets::caption_text(
                                                    format!("profile-count-{profile_id}"),
                                                    format!("{} 条", profile.entry_count),
                                                    tokens,
                                                )
                                                .text_color(accent)
                                                .into_any_element(),
                                            );
                                        }
                                        children
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        // The profile list is the navigation:
                                        // choosing a profile shows its records.
                                        this.page = Page::Profiles;
                                        this.select_profile(&select_name, window, cx);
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
            .child(self.render_helper_card(tokens, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(
                        Button::new("view-system-hosts")
                            .ghost()
                            .w_full()
                            .min_w_0()
                            .px(px(8.))
                            .children([
                                widgets::icon(IconName::FileText, px(16.), tokens.text_muted)
                                    .into_any_element(),
                                widgets::body_text(
                                    "view-system-hosts-label",
                                    "查看系统 hosts",
                                    tokens,
                                )
                                .into_any_element(),
                                div().flex_1().into_any_element(),
                            ])
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_preview_viewer(ViewerTab::SystemHosts, window, cx);
                            })),
                    )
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

    fn render_helper_card(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.controller.helper_status();
        let state = status.state;
        let busy = self.controller.helper_busy();
        let action_label = state.is_actionable().then(|| {
            if busy {
                "处理中…"
            } else if state.rechecks_only() {
                "重新检查"
            } else {
                "安装/更新"
            }
        });
        let recheck = state.rechecks_only();
        let dot_color = match state {
            HelperState::Ready => tokens.success,
            HelperState::Unavailable => tokens.danger,
            HelperState::NotInstalled
            | HelperState::RequiresApproval
            | HelperState::RegisteredUnavailable
            | HelperState::Unsupported => tokens.warning,
            HelperState::Checking | HelperState::Direct => tokens.text_muted,
        };
        let message = status.message.clone();
        let tooltip = message.clone();

        div()
            .id("helper-card")
            .flex()
            .flex_col()
            .gap(px(5.))
            .mx(px(8.))
            .mb(px(8.))
            .p(px(10.))
            .rounded(widgets::CONTROL_RADIUS)
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.surface)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(6.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(dot_color),
                    )
                    .child(
                        widgets::caption_text("helper-title", "系统写入 Helper", tokens)
                            .font_semibold()
                            .flex_1()
                            .min_w_0(),
                    )
                    .when_some(action_label, |row, label| {
                        row.child(
                            Button::new("helper-action")
                                .small()
                                .outline()
                                .label(label)
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if recheck {
                                        this.start_helper_action(cx);
                                    } else {
                                        this.open_helper_install_dialog(window, cx);
                                    }
                                })),
                        )
                    }),
            )
            .child(
                widgets::caption_text("helper-message", message, tokens)
                    .text_color(tokens.text_muted)
                    .line_height(px(16.))
                    .line_clamp(2),
            )
    }

    fn render_profiles(&self, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let profiles = self.controller.profile_views();
        let selected = profiles.iter().find(|profile| profile.selected).cloned();
        let entries = self.visible_entry_views(cx);
        let total_entry_count = self.controller.entry_views().len();
        let search_query = self.profile_search_query(cx);
        let search_active = !search_query.is_empty();
        let selected_count = entries
            .iter()
            .filter(|entry| self.selected_entries.contains(&entry.id))
            .count();
        let all_selected = !entries.is_empty() && selected_count == entries.len();
        let compact = self.controller.preferences().density == Density::Compact;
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
                    Button::new("delete-profile")
                        .debug_selector(|| "delete-profile-button".into())
                        .ghost()
                        .icon(IconName::Trash)
                        .label("删除 Profile")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_delete_profile_dialog(window, cx);
                        })),
                )
                .child(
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
            .gap(if compact { px(12.) } else { px(16.) })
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
                                if search_active {
                                    format!("{entry_count} / {total_entry_count} 条")
                                } else {
                                    format!("{entry_count} 条")
                                },
                                tokens.text_secondary,
                                tokens.hover,
                            ))
                            .when(selected_count > 0, |this| {
                                this.child(
                                    Button::new("delete-selected-entries")
                                        .small()
                                        .danger()
                                        .label(format!("删除所选（{selected_count}）"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_delete_selected_dialog(window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(self.render_profile_search(tokens, cx))
                            .child(widgets::caption_text(
                                "records-enabled",
                                format!("{enabled_count} 条启用"),
                                tokens,
                            )),
                    ),
            );

            if entries.is_empty() {
                if search_active && total_entry_count > 0 {
                    records = records.child(
                        div()
                            .border_t_1()
                            .border_color(tokens.border)
                            .child(self.render_profile_search_empty(tokens, cx)),
                    );
                } else {
                    records = records.child(div().border_t_1().border_color(tokens.border).child(
                        widgets::empty_state(
                            "no-entries",
                            IconName::Inbox,
                            "这个 Profile 还没有记录",
                            "在上方填写 IP 和 Hostname，添加第一条记录。",
                            tokens,
                        ),
                    ));
                }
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
                                    .w(SELECT_COLUMN)
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        Checkbox::new("select-all-entries")
                                            .small()
                                            .checked(all_selected)
                                            .accessibility_label("全选记录")
                                            .on_change(cx.listener(|this, checked, _, cx| {
                                                this.set_all_entries_selected(*checked, cx);
                                            })),
                                    ),
                            )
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
                    .child(
                        div()
                            .id("entry-list")
                            .flex()
                            .flex_col()
                            .flex_grow(1.)
                            .flex_shrink(0.)
                            .max_h(px(ENTRY_LIST_MAX_HEIGHT))
                            .overflow_y_scroll()
                            .track_scroll(&self.entries_scroll)
                            .children(entries.into_iter().enumerate().map(|(index, entry)| {
                                let entry_id = entry.id.clone();
                                let toggle_id = entry.id.clone();
                                let select_id = entry.id.clone();
                                let delete_entry = entry.clone();
                                let edit_entry = entry.clone();
                                let select_label = entry.hostnames.clone();
                                let row_group = format!("entry-row-{entry_id}");
                                let is_last = index + 1 == entry_count;
                                let is_search_target =
                                    self.located_entry.as_deref() == Some(entry_id.as_str());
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
                                    .h(if compact { px(36.) } else { px(44.) })
                                    .flex_shrink_0()
                                    .px(px(16.))
                                    .when(!is_last, |this| {
                                        this.border_b_1().border_color(tokens.border)
                                    })
                                    .when(is_search_target, |this| {
                                        this.bg(tokens.selected)
                                            .border_l_2()
                                            .border_color(tokens.primary)
                                    })
                                    .hover(|this| this.bg(tokens.hover))
                                    .child(
                                        div()
                                            .w(SELECT_COLUMN)
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_center()
                                            .child(
                                                Checkbox::new(format!("select-entry-{entry_id}"))
                                                    .small()
                                                    .checked(
                                                        self.selected_entries.contains(&entry_id),
                                                    )
                                                    .accessibility_label(format!(
                                                        "选择 {select_label}"
                                                    ))
                                                    .on_change(cx.listener(
                                                        move |this, checked, _, cx| {
                                                            this.toggle_entry_selected(
                                                                &select_id, *checked, cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(div().w(IP_COLUMN).flex_shrink_0().child(
                                        search::highlighted_mono(
                                            &format!("entry-ip-{entry_id}"),
                                            &entry.address,
                                            &search_query,
                                            &mono,
                                            tokens,
                                            value_color,
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .id(format!("entry-hostnames-cell-{entry_id}"))
                                            .flex_1()
                                            .min_w_0()
                                            .when(hostnames.chars().count() > 40, |this| {
                                                this.tooltip(move |window, cx| {
                                                    Tooltip::new(hostnames.clone())
                                                        .build(window, cx)
                                                })
                                            })
                                            .child(search::highlighted_mono(
                                                &format!("entry-hostnames-{entry_id}"),
                                                &entry.hostnames,
                                                &search_query,
                                                &mono,
                                                tokens,
                                                value_color,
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
                                                    Tooltip::new(comment_tooltip.clone())
                                                        .build(window, cx)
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
                                                    .on_change(cx.listener(
                                                        move |this, checked, _, cx| {
                                                            this.set_entry_enabled(
                                                                &toggle_id, *checked, cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(ACTION_COLUMN)
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_end()
                                            .gap(px(2.))
                                            .child(
                                                Button::new(format!("edit-entry-{entry_id}"))
                                                    .small()
                                                    .ghost()
                                                    .icon(
                                                        Icon::new(IconName::PencilLine)
                                                            .size(px(14.)),
                                                    )
                                                    .tooltip("编辑记录")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_edit_entry_dialog(
                                                                &edit_entry,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new(format!("delete-entry-{entry_id}"))
                                                    .small()
                                                    .ghost()
                                                    .icon(Icon::new(IconName::Trash).size(px(14.)))
                                                    .group_hover(row_group, |style| {
                                                        style.text_color(tokens.danger)
                                                    })
                                                    .tooltip("删除记录")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_delete_entry_dialog(
                                                                &delete_entry,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                            })),
                    );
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
                page = page.child(self.render_preview(tokens, preview, &mono, cx));
            }
        }

        page
    }

    fn render_preview(
        &self,
        tokens: &Tokens,
        preview: &PlanPreview,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let summary = preview
            .plan
            .as_ref()
            .map(|plan| widgets::summarize_diff(&plan.diff, PREVIEW_LINES));

        let header_right = div()
            .flex()
            .items_center()
            .gap(px(8.))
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
            })
            .child(
                Button::new("import-system-hosts")
                    .small()
                    .ghost()
                    .icon(IconName::Import)
                    .label("从系统 hosts 导入")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_import_dialog(window, cx);
                    })),
            )
            .child(
                Button::new("open-preview-viewer")
                    .debug_selector(|| "open-preview-viewer".into())
                    .small()
                    .ghost()
                    .icon(IconName::Maximize2)
                    .label("全屏")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_preview_viewer(ViewerTab::Diff, window, cx);
                    })),
            );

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
                .child(header_right),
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

    fn open_preview_viewer(&mut self, tab: ViewerTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.global_search_open {
            return;
        }
        let diff = self
            .preview
            .as_ref()
            .and_then(|preview| preview.plan.as_ref())
            .map(|plan| plan.diff.clone())
            .unwrap_or_default();
        let hosts = self
            .controller
            .storage()
            .read_hosts()
            .map_err(|error| error.to_string());
        self.viewer = Some(PreviewViewer {
            tab,
            wrap: false,
            gutter: true,
            diff,
            hosts,
            scroll: ScrollHandle::new(),
        });
        window.focus(&self.viewer_focus, cx);
        cx.notify();
    }

    pub(crate) fn toggle_preview_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Profiles {
            return;
        }
        if self.viewer.is_some() {
            self.close_preview_viewer(cx);
        } else {
            self.open_preview_viewer(ViewerTab::Diff, window, cx);
        }
    }

    fn close_preview_viewer(&mut self, cx: &mut Context<Self>) {
        self.viewer = None;
        cx.notify();
    }

    fn set_viewer_tab(&mut self, tab: ViewerTab, cx: &mut Context<Self>) {
        let hosts = if tab == ViewerTab::SystemHosts {
            Some(
                self.controller
                    .storage()
                    .read_hosts()
                    .map_err(|error| error.to_string()),
            )
        } else {
            None
        };
        if let Some(viewer) = self.viewer.as_mut() {
            if viewer.tab == tab {
                return;
            }
            viewer.tab = tab;
            viewer.scroll = ScrollHandle::new();
            if let Some(hosts) = hosts {
                viewer.hosts = hosts;
            }
        }
        cx.notify();
    }

    fn set_viewer_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        if let Some(viewer) = self.viewer.as_mut() {
            viewer.wrap = wrap;
        }
        cx.notify();
    }

    fn set_viewer_gutter(&mut self, gutter: bool, cx: &mut Context<Self>) {
        if let Some(viewer) = self.viewer.as_mut() {
            viewer.gutter = gutter;
        }
        cx.notify();
    }

    fn copy_viewer_text(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.as_ref() else {
            return;
        };
        let text = match viewer.tab {
            ViewerTab::Diff => Some(viewer.diff.clone()),
            ViewerTab::SystemHosts => match &viewer.hosts {
                Ok(hosts) => Some(hosts.clone()),
                Err(error) => {
                    let error = error.clone();
                    self.set_error(format!("读取系统 hosts 失败：{error}"), cx);
                    None
                }
            },
        };
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.set_status("已复制预览内容。", cx);
        }
    }

    fn render_viewer(
        &self,
        tokens: &Tokens,
        viewer: &PreviewViewer,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let is_diff = viewer.tab == ViewerTab::Diff;
        let diff_summary = is_diff
            .then(|| widgets::summarize_diff(&viewer.diff, usize::MAX))
            .filter(|summary| !summary.lines.is_empty());
        let hosts_file = self
            .controller
            .storage()
            .paths()
            .hosts_file
            .display()
            .to_string();

        let mut rows: Vec<Div> = Vec::new();
        let mut total = 0usize;
        let mut added = 0usize;
        let mut removed = 0usize;
        let mut max_chars = 0usize;

        if is_diff {
            if let Some(summary) = &diff_summary {
                total = summary.total;
                added = summary.added;
                removed = summary.removed;
                for (index, line) in summary.lines.iter().enumerate() {
                    let (bg, fg) = match line.kind {
                        widgets::DiffLineKind::Added => (tokens.diff_add_bg, tokens.diff_add_text),
                        widgets::DiffLineKind::Removed => {
                            (tokens.diff_remove_bg, tokens.diff_remove_text)
                        }
                        widgets::DiffLineKind::Hunk => (tokens.primary_soft, tokens.primary),
                        widgets::DiffLineKind::FileHeader => (tokens.background, tokens.text_muted),
                        widgets::DiffLineKind::Context => (tokens.background, tokens.text),
                    };
                    let number = line
                        .number
                        .map(|value| value.to_string())
                        .unwrap_or_default();
                    max_chars = max_chars.max(line.text.chars().count());
                    rows.push(
                        div()
                            .flex()
                            .items_start()
                            .flex_shrink_0()
                            .min_h(px(22.))
                            .font_family(mono.clone())
                            .text_size(widgets::MONO_SIZE)
                            .line_height(px(20.))
                            .bg(bg)
                            .when(viewer.gutter, |this| {
                                this.child(
                                    div()
                                        .w(px(56.))
                                        .flex_shrink_0()
                                        .pr(px(8.))
                                        .text_right()
                                        .child(
                                            widgets::label(
                                                format!("viewer-line-number-{index}"),
                                                number,
                                            )
                                            .text_color(tokens.text_muted),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(viewer.wrap, |this| this.whitespace_normal())
                                    .when(!viewer.wrap, |this| this.whitespace_nowrap())
                                    .child(
                                        widgets::label(
                                            format!("viewer-line-text-{index}"),
                                            line.text.clone(),
                                        )
                                        .text_color(fg),
                                    ),
                            ),
                    );
                }
            }
        } else {
            match &viewer.hosts {
                Ok(text) => {
                    for (index, line) in text.lines().enumerate() {
                        total += 1;
                        max_chars = max_chars.max(line.chars().count());
                        let fg =
                            if line.trim_start().starts_with('#') && !line.contains("CrabHosts") {
                                tokens.text_muted
                            } else {
                                tokens.text
                            };
                        rows.push(
                            div()
                                .flex()
                                .items_start()
                                .flex_shrink_0()
                                .min_h(px(22.))
                                .font_family(mono.clone())
                                .text_size(widgets::MONO_SIZE)
                                .line_height(px(20.))
                                .when(viewer.gutter, |this| {
                                    this.child(
                                        div()
                                            .w(px(56.))
                                            .flex_shrink_0()
                                            .pr(px(8.))
                                            .text_right()
                                            .child(
                                                widgets::label(
                                                    format!("viewer-line-number-{index}"),
                                                    (index + 1).to_string(),
                                                )
                                                .text_color(tokens.text_muted),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .when(viewer.wrap, |this| this.whitespace_normal())
                                        .when(!viewer.wrap, |this| this.whitespace_nowrap())
                                        .child(
                                            widgets::label(
                                                format!("viewer-line-text-{index}"),
                                                line.to_owned(),
                                            )
                                            .text_color(fg),
                                        ),
                                ),
                        );
                    }
                }
                Err(error) => {
                    rows.push(div().p(px(16.)).child(widgets::secondary_text(
                        "viewer-hosts-error",
                        format!("读取系统 hosts 失败：{error}"),
                        tokens,
                    )));
                }
            }
        }

        let empty_message = if is_diff {
            if viewer.diff.is_empty() {
                Some("暂无差异预览；请先在 Profiles 生成预览。")
            } else {
                Some("没有差异。")
            }
        } else if viewer.hosts.as_ref().is_ok_and(|text| text.is_empty()) {
            Some("（文件为空）")
        } else {
            None
        };

        let footer_stats = if is_diff {
            format!("共 {total} 行 · +{added} −{removed}")
        } else {
            format!("共 {total} 行")
        };

        let content_width = if viewer.wrap {
            div().flex().flex_col().w_full()
        } else {
            div()
                .flex()
                .flex_col()
                .min_w(px((max_chars as f32 * 7.2 + 56.0 + 24.0).max(1.0)))
        };

        let weak = cx.entity().downgrade();
        let weak_for_tabs = weak.clone();
        let tabs = widgets::segmented(
            "viewer-tabs",
            "预览内容",
            vec![
                widgets::Segment::new("viewer-tab-diff", "差异预览", None, is_diff),
                widgets::Segment::new("viewer-tab-hosts", "系统 hosts", None, !is_diff),
            ],
        )
        .on_click(move |checks, window, cx| {
            let tab = checks
                .iter()
                .position(|checked| *checked)
                .and_then(|index| {
                    [ViewerTab::Diff, ViewerTab::SystemHosts]
                        .get(index)
                        .copied()
                });
            Self::apply_segment(
                &weak_for_tabs,
                checks,
                window,
                cx,
                move |this, _window, cx| {
                    if let Some(tab) = tab {
                        this.set_viewer_tab(tab, cx);
                    }
                },
            );
        });

        let close_icon = widgets::icon(IconName::X, px(16.), tokens.text_secondary);
        div()
            .id("preview-viewer")
            .track_focus(&self.viewer_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.close_preview_viewer(cx);
                    cx.stop_propagation();
                }
            }))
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
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_preview_viewer(cx);
            }))
            .child(
                div()
                    .id("viewer-panel")
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(1180.))
                    .h_full()
                    .max_h(px(860.))
                    .rounded(widgets::CARD_RADIUS)
                    .border_1()
                    .border_color(tokens.border_strong)
                    .bg(tokens.surface)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .flex_shrink_0()
                            .px(px(20.))
                            .py(px(14.))
                            .border_b_1()
                            .border_color(tokens.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(widgets::icon(
                                        if is_diff {
                                            IconName::FileDiff
                                        } else {
                                            IconName::FileText
                                        },
                                        px(18.),
                                        tokens.text_muted,
                                    ))
                                    .child(widgets::title_text(
                                        "viewer-title",
                                        if is_diff {
                                            "差异预览"
                                        } else {
                                            "系统 hosts"
                                        },
                                        tokens,
                                    ))
                                    .child(widgets::chip(
                                        "viewer-readonly",
                                        "只读",
                                        tokens.text_secondary,
                                        tokens.hover,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(widgets::caption_text("viewer-esc", "Esc", tokens))
                                    .child(
                                        Button::new("close-preview-viewer")
                                            .ghost()
                                            .icon(close_icon)
                                            .tooltip("关闭（Esc）")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.close_preview_viewer(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .flex_shrink_0()
                            .px(px(20.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(tokens.border)
                            .child(tabs)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .child(
                                        Checkbox::new("viewer-wrap")
                                            .small()
                                            .label("自动换行")
                                            .checked(viewer.wrap)
                                            .on_change(cx.listener(|this, checked, _, cx| {
                                                this.set_viewer_wrap(*checked, cx);
                                            })),
                                    )
                                    .child(
                                        Checkbox::new("viewer-gutter")
                                            .small()
                                            .label("行号")
                                            .checked(viewer.gutter)
                                            .on_change(cx.listener(|this, checked, _, cx| {
                                                this.set_viewer_gutter(*checked, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("copy-viewer-text")
                                            .small()
                                            .ghost()
                                            .icon(IconName::Copy)
                                            .label("复制")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_viewer_text(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("viewer-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_scroll()
                            .track_scroll(&viewer.scroll)
                            .py(px(8.))
                            .when_some(empty_message, |this, message| {
                                this.child(div().p(px(16.)).child(widgets::secondary_text(
                                    "viewer-empty",
                                    message,
                                    tokens,
                                )))
                            })
                            .when_some(
                                (!rows.is_empty()).then_some(content_width),
                                |this, content_width| this.child(content_width.children(rows)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .flex_shrink_0()
                            .px(px(20.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(tokens.border)
                            .child(widgets::secondary_text(
                                "viewer-stats",
                                footer_stats,
                                tokens,
                            ))
                            .child(
                                widgets::mono_text(
                                    "viewer-hosts-path",
                                    format!("系统 hosts：{hosts_file}"),
                                    &mono,
                                    tokens,
                                )
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_middle(),
                            ),
                    ),
            )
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

    fn density_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.controller.preferences().density;
        let weak = cx.entity().downgrade();
        widgets::segmented(
            "density-choice",
            "界面密度",
            DENSITY_CHOICES
                .into_iter()
                .map(|(choice, label)| {
                    widgets::Segment::new(
                        format!("density-{label}"),
                        label,
                        None,
                        current == choice,
                    )
                })
                .collect(),
        )
        .on_click(move |checks, window, cx| {
            let choice = checks
                .iter()
                .position(|checked| *checked)
                .and_then(|index| DENSITY_CHOICES.get(index).map(|(choice, _)| *choice));
            Self::apply_segment(&weak, checks, window, cx, move |this, window, cx| {
                if let Some(choice) = choice {
                    this.apply_preference(window, "density", choice.as_str(), cx);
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
        let cli_available = crabhosts_desktop_app::cli_install::bundled_cli_available();
        let backup_dir = self
            .controller
            .storage()
            .paths()
            .backups_dir
            .display()
            .to_string();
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
                widgets::setting_row(
                    "setting-density",
                    "界面密度",
                    Some("紧凑模式减少记录行高和区间距，适合较小屏幕。".into()),
                    self.density_control(cx),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-profile-counts",
                    "在侧栏显示记录数",
                    Some("隐藏后仍可在 Profile 标题和 Tray 中查看记录数量。".into()),
                    Switch::new("show-profile-counts")
                        .checked(preferences.show_profile_counts)
                        .on_change(cx.listener(|this, checked, window, cx| {
                            this.apply_preference(
                                window,
                                "show-profile-counts",
                                if *checked { "true" } else { "false" },
                                cx,
                            );
                        })),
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
                widgets::setting_row(
                    "setting-cli-install",
                    "crab 命令行工具",
                    Some(if cli_available {
                        "创建指向当前应用的 ~/.local/bin/crab，并在 ~/.zprofile 配置 zsh PATH；无需管理员权限，不修改系统 hosts。".into()
                    } else {
                        "命令行安装仅在包含 crab 的签名 CrabHosts.app 中可用。".into()
                    }),
                    Button::new("install-cli")
                        .small()
                        .label("安装到 PATH")
                        .disabled(!cli_available)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.install_cli(cx);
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
            vec![
                widgets::setting_row(
                    "setting-backup-retention",
                    "自动备份保留数量",
                    Some("降低上限不会立即删除文件，下次成功应用后才清理更旧的备份。".into()),
                    self.backup_control(cx),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-backup-confirm",
                    "应用前明确确认",
                    Some("所有系统 hosts 写入都需要在主窗口确认；此保护不可关闭。".into()),
                    widgets::chip(
                        "setting-backup-confirm-locked",
                        "已启用",
                        tokens.success,
                        tokens.success_soft,
                    ),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-backup-auto",
                    "写入前自动备份",
                    Some("仅替换 CrabHosts 托管区块，保留非托管内容；此保护不可关闭。".into()),
                    widgets::chip(
                        "setting-backup-auto-locked",
                        "已启用",
                        tokens.success,
                        tokens.success_soft,
                    ),
                    tokens,
                ),
                widgets::setting_row(
                    "setting-backup-location",
                    "备份位置",
                    Some(backup_dir.into()),
                    Button::new("open-backups")
                        .small()
                        .label("在 Finder 中显示")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_backups(cx);
                        })),
                    tokens,
                ),
            ],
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
            "CrabHosts 桌面端",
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
                widgets::setting_row(
                    "about-safety",
                    "安全与事实边界",
                    Some("查看系统写入、设备本地偏好与安全保护说明。".into()),
                    Button::new("show-safety-facts")
                        .small()
                        .label("查看说明")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_safety_facts_dialog(window, cx);
                        })),
                    tokens,
                ),
                widgets::setting_row(
                    "about-reset",
                    "恢复默认偏好设置",
                    Some(
                        "只重置应用偏好，不删除 Profile 或系统 hosts；备份上限降低时会先确认。"
                            .into(),
                    ),
                    Button::new("reset-preferences")
                        .small()
                        .danger()
                        .label("恢复默认")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_reset_preferences_dialog(window, cx);
                        })),
                    tokens,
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

impl Render for DesktopApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = theme::tokens(cx);
        let content = match self.page {
            Page::Profiles => self.render_profiles(&tokens, cx).into_any_element(),
            Page::Settings => self.render_settings(&tokens, cx).into_any_element(),
        };

        let viewer_overlay = self
            .viewer
            .as_ref()
            .map(|viewer| self.render_viewer(&tokens, viewer, cx).into_any_element());
        let global_search_overlay = self
            .global_search_open
            .then(|| self.render_global_search(&tokens, cx).into_any_element());

        let mut root = div()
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
            );
        if let Some(viewer_overlay) = viewer_overlay {
            root = root.child(viewer_overlay);
        }
        if let Some(global_search_overlay) = global_search_overlay {
            root = root.child(global_search_overlay);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;

    use crabhosts_core::{AppPaths, Storage};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
    use gpui_component::{Root, ThemeMode};

    use super::*;

    fn fixture(hosts: &str) -> (tempfile::TempDir, DesktopController) {
        let directory = tempfile::tempdir().unwrap();
        let hosts_path = directory.path().join("hosts");
        fs::write(&hosts_path, hosts).unwrap();
        let storage = Storage::new(AppPaths::new(directory.path().join("home"), hosts_path));
        let mut controller = DesktopController::new(storage);
        controller.create_profile("dev", false).unwrap();
        controller
            .add_entry("10.0.0.2", "api.local", "本地开发")
            .unwrap();
        (directory, controller)
    }

    fn activate_selected(controller: &mut DesktopController) -> String {
        let id = controller.profile_views()[0].id.clone();
        controller.set_profile_active(&id, true).unwrap();
        id
    }

    fn open_window(
        cx: &mut TestAppContext,
        controller: DesktopController,
    ) -> (Entity<DesktopApp>, VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::apply_mode(ThemeMode::Light, cx);
        });
        let slot: Rc<RefCell<Option<Entity<DesktopApp>>>> = Rc::new(RefCell::new(None));
        let slot_for_build = slot.clone();
        let window = cx.open_window(size(px(1080.), px(760.)), move |window, cx| {
            let app = cx.new(|cx| DesktopApp::new(controller, window, cx));
            *slot_for_build.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = slot.borrow().clone().unwrap();
        (app, VisualTestContext::from_window(window.into(), cx))
    }

    fn with_app<R>(
        app: &Entity<DesktopApp>,
        vcx: &mut VisualTestContext,
        f: impl FnOnce(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>) -> R,
    ) -> R {
        vcx.update(|window, cx| app.update(cx, |app, cx| f(app, window, cx)))
    }

    fn set_text(
        app: &Entity<DesktopApp>,
        vcx: &mut VisualTestContext,
        field: Entity<InputState>,
        value: &str,
    ) {
        let value = value.to_owned();
        with_app(app, vcx, |_, window, cx| {
            field.update(cx, |state, cx| state.set_value(value, window, cx));
        });
    }

    #[gpui::test]
    async fn window_renders_with_an_isolated_fixture(cx: &mut TestAppContext) {
        let (_directory, controller) = fixture("127.0.0.1 localhost\n");
        let (app, mut vcx) = open_window(cx, controller);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().profiles.len()),
            1
        );
        vcx.update(|window, _| {
            window.refresh();
        });
        vcx.run_until_parked();
    }

    #[gpui::test]
    async fn profile_search_filters_rows_and_clears_hidden_batch_selection(
        cx: &mut TestAppContext,
    ) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        controller
            .add_entry("10.0.0.4", "second.local", "第二条")
            .unwrap();
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let matching_id = app.read_with(&vcx, |app, _| {
            app.controller
                .entry_views()
                .into_iter()
                .find(|entry| entry.hostnames == "api.local")
                .unwrap()
                .id
        });

        with_app(&app, &mut vcx, |app, window, cx| {
            app.set_all_entries_selected(true, cx);
            app.focus_profile_search(window, cx);
        });
        assert_eq!(app.read_with(&vcx, |app, _| app.selected_entries.len()), 2);
        vcx.simulate_input("api");
        vcx.run_until_parked();

        assert!(app.read_with(&vcx, |app, _| app.selected_entries.is_empty()));
        assert_eq!(
            app.read_with(&vcx, |app, cx| {
                app.visible_entry_views(cx)
                    .into_iter()
                    .map(|entry| entry.id)
                    .collect::<Vec<_>>()
            }),
            std::slice::from_ref(&matching_id)
        );
        assert_eq!(
            app.read_with(&vcx, |app, cx| app.profile_search_query(cx)),
            "api"
        );

        with_app(&app, &mut vcx, |app, _, cx| {
            app.set_all_entries_selected(true, cx);
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| {
                app.selected_entries.iter().cloned().collect::<Vec<_>>()
            }),
            [matching_id]
        );
        with_app(&app, &mut vcx, |app, window, cx| {
            app.clear_profile_search(window, cx);
        });
        assert_eq!(
            app.read_with(&vcx, |app, cx| app.visible_entry_views(cx).len()),
            2
        );
        assert!(app.read_with(&vcx, |app, _| app.selected_entries.is_empty()));

        with_app(&app, &mut vcx, |app, window, cx| {
            app.focus_profile_search(window, cx);
        });
        vcx.simulate_input("missing");
        vcx.run_until_parked();
        assert!(app.read_with(&vcx, |app, cx| app.visible_entry_views(cx).is_empty()));
        let clear = vcx
            .debug_bounds("clear-empty-profile-search")
            .expect("the filtered empty state should offer a clear action");
        vcx.simulate_click(clear.center(), Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            app.read_with(&vcx, |app, cx| app.visible_entry_views(cx).len()),
            2
        );
        assert_eq!(
            app.read_with(&vcx, |app, cx| app.profile_search_query(cx)),
            ""
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn global_search_keyboard_locates_cross_profile_entry_without_writes(
        cx: &mut TestAppContext,
    ) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        controller
            .add_entry("10.0.0.4", "second.local", "第二条")
            .unwrap();
        controller.create_profile("work", false).unwrap();
        controller
            .add_entry(
                "10.20.0.12",
                "api.staging.local web.staging.local",
                "预发验证",
            )
            .unwrap();
        let target_id = controller.entry_views()[0].id.clone();
        controller.select_profile("dev").unwrap();
        let revision = controller.document().revision;
        let activation = controller.activation().clone();
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_global_search(window, cx);
        });
        vcx.simulate_input("local");
        vcx.run_until_parked();
        assert!(app.read_with(&vcx, |app, _| app.global_search_open));
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.search_entries("local").len()),
            3
        );

        vcx.simulate_keystrokes("down down");
        vcx.run_until_parked();
        assert_eq!(app.read_with(&vcx, |app, _| app.global_search_active), 2);
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        assert!(!app.read_with(&vcx, |app, _| app.global_search_open));
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.selected().map(str::to_owned)),
            Some("work".to_owned())
        );
        assert_eq!(
            app.read_with(&vcx, |app, cx| app.profile_search_query(cx)),
            "local"
        );
        assert_eq!(
            app.read_with(&vcx, |app, _| app.located_entry.clone()),
            Some(target_id)
        );
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().revision),
            revision
        );
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.activation().clone()),
            activation
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        assert!(app.read_with(&vcx, |app, _| {
            app.status.to_string().contains("系统 hosts 未修改")
        }));

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_global_search(window, cx);
        });
        vcx.simulate_input("missing");
        vcx.run_until_parked();
        let clear = vcx
            .debug_bounds("clear-empty-global-search")
            .expect("the global empty state should offer a clear action");
        vcx.simulate_click(clear.center(), Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(
            app.read_with(&vcx, |app, cx| {
                app.global_search_input.read(cx).value().to_string()
            }),
            ""
        );
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(!app.read_with(&vcx, |app, _| app.global_search_open));
    }

    #[gpui::test]
    async fn editing_out_of_filter_clears_hidden_batch_selection(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        controller
            .add_entry("10.0.0.4", "second.local", "第二条")
            .unwrap();
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let entry = app.read_with(&vcx, |app, _| app.controller.entry_views().remove(0));
        let profile_search = app.read_with(&vcx, |app, _| app.profile_search_input.clone());
        set_text(&app, &mut vcx, profile_search, "local");
        with_app(&app, &mut vcx, |app, window, cx| {
            app.profile_search_changed(cx);
            app.set_all_entries_selected(true, cx);
            app.located_entry = Some(entry.id.clone());
            app.open_edit_entry_dialog(&entry, window, cx);
        });
        assert_eq!(app.read_with(&vcx, |app, _| app.selected_entries.len()), 2);

        let ip = app.read_with(&vcx, |app, _| app.edit_ip_input.clone());
        let hostnames = app.read_with(&vcx, |app, _| app.edit_hostnames_input.clone());
        set_text(&app, &mut vcx, ip, "192.0.2.10");
        set_text(&app, &mut vcx, hostnames, "other.test");
        let saved = with_app(&app, &mut vcx, |app, _, cx| app.submit_edit_entry(cx));
        assert!(saved);

        assert!(app.read_with(&vcx, |app, _| app.selected_entries.is_empty()));
        assert!(app.read_with(&vcx, |app, _| app.located_entry.is_none()));
        assert_eq!(
            app.read_with(&vcx, |app, cx| {
                app.visible_entry_views(cx)
                    .into_iter()
                    .map(|entry| entry.hostnames)
                    .collect::<Vec<_>>()
            }),
            ["second.local"]
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn global_location_scrolls_the_target_row_into_view(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        controller.create_profile("work", false).unwrap();
        for index in 1..=55 {
            controller
                .add_entry(
                    &format!("10.20.0.{index}"),
                    &format!("api-{index}.local"),
                    "批量记录",
                )
                .unwrap();
        }
        let target_id = controller.entry_views()[48].id.clone();
        controller.select_profile("dev").unwrap();
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_global_search(window, cx);
        });
        vcx.simulate_input("local");
        vcx.run_until_parked();
        // Wrap from the first result to the last of the 50 visible results.
        vcx.simulate_keystrokes("up enter");
        vcx.run_until_parked();

        assert_eq!(
            app.read_with(&vcx, |app, _| app.located_entry.clone()),
            Some(target_id)
        );
        let (offset, max_offset, viewport, child, top, bottom) = app.read_with(&vcx, |app, _| {
            (
                app.entries_scroll.offset().y,
                app.entries_scroll.max_offset().y,
                app.entries_scroll.bounds().size.height,
                app.entries_scroll.bounds_for_item(48),
                app.entries_scroll.top_item(),
                app.entries_scroll.bottom_item(),
            )
        });
        assert!(
            offset < px(0.),
            "offset={offset:?}, max={max_offset:?}, viewport={viewport:?}, child={child:?}"
        );
        assert!(
            top <= 48 && bottom >= 48,
            "target row 48 is outside {top}..={bottom}"
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn edit_entry_dialog_prefills_and_saves_to_profile_only(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let entry = app.read_with(&vcx, |app, _| app.controller.entry_views().remove(0));
        let entry_id = entry.id.clone();

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_edit_entry_dialog(&entry, window, cx)
        });
        let prefilled = app.read_with(&vcx, |app, cx| {
            (
                app.edit_ip_input.read(cx).value().to_string(),
                app.edit_hostnames_input.read(cx).value().to_string(),
                app.edit_comment_input.read(cx).value().to_string(),
            )
        });
        assert_eq!(prefilled.0, "10.0.0.2");
        assert_eq!(prefilled.1, "api.local");
        assert_eq!(prefilled.2, "本地开发");

        let ip_input = app.read_with(&vcx, |app, _| app.edit_ip_input.clone());
        let hostnames_input = app.read_with(&vcx, |app, _| app.edit_hostnames_input.clone());
        let comment_input = app.read_with(&vcx, |app, _| app.edit_comment_input.clone());
        set_text(&app, &mut vcx, ip_input, "10.0.0.3");
        set_text(&app, &mut vcx, hostnames_input, "api.local web.local");
        set_text(&app, &mut vcx, comment_input, "已修改");
        let saved = with_app(&app, &mut vcx, |app, _, cx| app.submit_edit_entry(cx));
        assert!(saved);

        let after = app.read_with(&vcx, |app, _| app.controller.entry_views().remove(0));
        assert_eq!(after.id, entry_id);
        assert_eq!(after.address, "10.0.0.3");
        assert_eq!(after.hostnames, "api.local web.local");
        assert_eq!(after.comment, "已修改");
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        assert!(app.read_with(&vcx, |app, _| app.edit_target.is_none()));
    }

    #[gpui::test]
    async fn edit_entry_dialog_rejects_invalid_and_stale_values(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let entry = app.read_with(&vcx, |app, _| app.controller.entry_views().remove(0));

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_edit_entry_dialog(&entry, window, cx)
        });
        let ip_input = app.read_with(&vcx, |app, _| app.edit_ip_input.clone());
        set_text(&app, &mut vcx, ip_input.clone(), "not-an-ip");
        let saved = with_app(&app, &mut vcx, |app, _, cx| app.submit_edit_entry(cx));
        assert!(!saved);
        assert!(app.read_with(&vcx, |app, _| app.edit_error.is_some()));
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.entry_views()[0]
                .address
                .clone()),
            "10.0.0.2"
        );

        // A stale dialog must not overwrite a change made elsewhere.
        set_text(&app, &mut vcx, ip_input, "10.0.0.9");
        let mut doc = app.read_with(&vcx, |app, _| app.controller.document().clone());
        doc.profile_mut("dev").unwrap().entries[0].ip = "10.0.0.77".into();
        app.update(&mut vcx, |app, _| {
            app.controller.storage().save(&mut doc).unwrap();
            app.controller.refresh().unwrap();
        });
        let saved = with_app(&app, &mut vcx, |app, _, cx| app.submit_edit_entry(cx));
        assert!(!saved);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.entry_views()[0]
                .address
                .clone()),
            "10.0.0.77"
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn delete_profile_dialog_requires_exact_name(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        controller.create_profile("work", false).unwrap();
        controller.select_profile("dev").unwrap();
        let dev_id = controller
            .profile_views()
            .into_iter()
            .find(|profile| profile.selected)
            .unwrap()
            .id;
        controller.set_profile_active(&dev_id, true).unwrap();
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_delete_profile_dialog(window, cx)
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| app
                .delete_target
                .clone()
                .map(|target| target.name)),
            Some("dev".to_owned())
        );
        let confirm = app.read_with(&vcx, |app, _| app.delete_confirm_input.clone());
        set_text(&app, &mut vcx, confirm.clone(), "Dev");
        let deleted = with_app(&app, &mut vcx, |app, _, cx| app.submit_delete_profile(cx));
        assert!(!deleted);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().profiles.len()),
            2
        );
        assert!(app.read_with(&vcx, |app, _| app.delete_error.is_some()));

        set_text(&app, &mut vcx, confirm, "dev");
        let deleted = with_app(&app, &mut vcx, |app, _, cx| app.submit_delete_profile(cx));
        assert!(deleted);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().profiles.len()),
            1
        );
        assert!(!app.read_with(&vcx, |app, _| {
            app.controller.activation().is_active(&dev_id)
        }));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn delete_profile_click_flow_requires_name_before_confirm(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        let bounds = vcx
            .debug_bounds("delete-profile-button")
            .expect("delete-profile button should be drawn");
        vcx.simulate_click(bounds.center(), Modifiers::none());
        assert_eq!(
            app.read_with(&vcx, |app, _| app
                .delete_target
                .clone()
                .map(|target| target.name)),
            Some("dev".to_owned())
        );

        let confirm = app.read_with(&vcx, |app, _| app.delete_confirm_input.clone());
        set_text(&app, &mut vcx, confirm.clone(), "dev ");
        vcx.run_until_parked();
        let bounds = vcx
            .debug_bounds("delete-profile-confirm")
            .expect("delete-profile confirm should be drawn");
        vcx.simulate_click(bounds.center(), Modifiers::none());
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().profiles.len()),
            1
        );

        set_text(&app, &mut vcx, confirm, "dev");
        vcx.run_until_parked();
        let bounds = vcx
            .debug_bounds("delete-profile-confirm")
            .expect("delete-profile confirm should still be drawn");
        vcx.simulate_click(bounds.center(), Modifiers::none());
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().profiles.len()),
            0
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        assert!(app.read_with(&vcx, |app, _| app.delete_target.is_none()));
    }

    #[gpui::test]
    async fn viewer_switches_tabs_wrap_gutter_and_copies(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, _, cx| {
            app.preview_active(cx);
        });
        vcx.run_until_parked();
        let bounds = vcx
            .debug_bounds("open-preview-viewer")
            .expect("the preview fullscreen button should be drawn");
        vcx.simulate_click(bounds.center(), Modifiers::none());
        assert!(app.read_with(&vcx, |app, _| {
            app.viewer
                .as_ref()
                .is_some_and(|viewer| viewer.diff.contains("10.0.0.2"))
        }));

        with_app(&app, &mut vcx, |app, _, cx| {
            app.set_viewer_tab(ViewerTab::SystemHosts, cx)
        });
        assert!(
            app.read_with(&vcx, |app, _| app.viewer.as_ref().is_some_and(
                |viewer| viewer.tab == ViewerTab::SystemHosts
                    && viewer
                        .hosts
                        .as_ref()
                        .is_ok_and(|hosts| hosts.contains("localhost"))
            ))
        );
        with_app(&app, &mut vcx, |app, _, cx| {
            app.set_viewer_wrap(true, cx);
            app.set_viewer_gutter(false, cx);
            app.copy_viewer_text(cx);
        });
        assert!(app.read_with(&vcx, |app, _| {
            app.viewer
                .as_ref()
                .is_some_and(|viewer| viewer.wrap && !viewer.gutter)
        }));
        let copied = vcx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.is_some_and(|text| text.contains("localhost")));

        with_app(&app, &mut vcx, |app, _, cx| app.close_preview_viewer(cx));
        assert!(app.read_with(&vcx, |app, _| app.viewer.is_none()));
        assert_eq!(
            app.read_with(&vcx, |app, _| fs::read_to_string(
                app.controller.storage().paths().hosts_file.clone()
            )
            .unwrap()),
            hosts
        );
    }

    #[gpui::test]
    async fn tray_state_reports_profiles_sync_and_apply_target(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let (app, mut vcx) = open_window(cx, controller);

        let state = app.read_with(&vcx, |app, _| app.tray_menu_state());
        assert_eq!(state.active_count, 1);
        assert_eq!(state.active_profile_names, "dev");
        assert!(!state.in_sync);
        assert!(state.activation_loaded);
        assert_eq!(state.profiles.len(), 1);
        assert!(state.profiles[0].selected && state.profiles[0].active);
        assert_eq!(state.profiles[0].entry_count, 1);

        // The Tray probe must not revoke the pending confirmation.
        let authorized = app.update(&mut vcx, |app, _| {
            assert!(app.controller.request_apply().confirmation.is_some());
            assert!(!app.tray_menu_state().in_sync);
            matches!(app.controller.begin_apply(), ApplyAuthorization::Ready(_))
        });
        assert!(authorized);
    }

    #[gpui::test]
    async fn settings_preferences_persist_and_reset_from_window(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, controller) = fixture(hosts);
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.apply_preference(window, "density", "compact", cx)
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.preferences().density),
            Density::Compact
        );
        let stored = app.read_with(&vcx, |app, _| {
            crabhosts_desktop_app::DesktopPreferences::load(app.controller.storage().paths())
                .unwrap()
        });
        assert_eq!(stored.density, Density::Compact);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.apply_preference(window, "show-profile-counts", "false", cx)
        });
        assert!(!app.read_with(&vcx, |app, _| {
            app.controller.preferences().show_profile_counts
        }));

        with_app(&app, &mut vcx, |app, window, cx| {
            app.reset_preferences(window, cx)
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| (*app.controller.preferences()).clone()),
            crabhosts_desktop_app::DesktopPreferences::default()
        );
        let stored = app.read_with(&vcx, |app, _| {
            crabhosts_desktop_app::DesktopPreferences::load(app.controller.storage().paths())
                .unwrap()
        });
        assert_eq!(stored, crabhosts_desktop_app::DesktopPreferences::default());
    }

    #[gpui::test]
    async fn apply_confirmation_writes_hosts_and_rejects_a_stale_plan(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.request_apply(window, cx)
        });
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        with_app(&app, &mut vcx, |app, _, cx| app.confirm_apply(cx));
        vcx.run_until_parked();
        let written = fs::read_to_string(&hosts_path).unwrap();
        assert!(written.contains("10.0.0.2\tapi.local"));
        assert!(!app.read_with(&vcx, |app, _| app.controller.helper_busy()));
        assert!(!app.read_with(&vcx, |app, _| {
            app.controller
                .storage()
                .backups()
                .list()
                .unwrap()
                .is_empty()
        }));
    }

    #[gpui::test]
    async fn stale_plan_after_external_hosts_change_does_not_apply(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.request_apply(window, cx)
        });
        let changed = format!("{hosts}192.0.2.1 external.local\n");
        fs::write(&hosts_path, &changed).unwrap();
        with_app(&app, &mut vcx, |app, _, cx| app.confirm_apply(cx));
        vcx.run_until_parked();
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), changed);
        assert!(app.read_with(&vcx, |app, _| app.status.to_string().contains("已变化")));
        assert!(app.read_with(&vcx, |app, _| {
            app.controller
                .storage()
                .backups()
                .list()
                .unwrap()
                .is_empty()
        }));
    }

    #[gpui::test]
    async fn activation_load_failure_is_fail_closed_in_window(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        fs::write(
            directory.path().join("home").join("activation.json"),
            "{broken",
        )
        .unwrap();
        assert!(controller.refresh().is_err());

        let (app, mut vcx) = open_window(cx, controller);
        assert!(app.read_with(&vcx, |app, _| {
            app.controller.activation_load_error().is_some()
        }));
        assert_eq!(
            app.read_with(&vcx, |app, _| app.status_kind),
            StatusKind::Error
        );

        with_app(&app, &mut vcx, |app, window, cx| {
            app.request_apply(window, cx)
        });
        assert!(app.read_with(&vcx, |app, _| {
            app.status.to_string().contains("启用状态加载失败")
        }));
        assert!(!app.read_with(&vcx, |app, _| app.controller.apply_allowed()));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);

        // A preview after the failed load must never produce a plan.
        let has_plan = app.read_with(&vcx, |app, _| {
            app.preview
                .as_ref()
                .is_some_and(|preview| preview.plan.is_some())
        });
        assert!(!has_plan);
    }

    #[gpui::test]
    async fn profile_activation_is_local_and_does_not_touch_hosts(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let profile_id = app.read_with(&vcx, |app, _| app.controller.profile_views()[0].id.clone());
        let revision = app.read_with(&vcx, |app, _| app.controller.document().revision);

        with_app(&app, &mut vcx, |app, _, cx| {
            app.toggle_profile_active(&profile_id, true, cx)
        });
        assert!(app.read_with(&vcx, |app, _| {
            app.controller.activation().is_active(&profile_id)
        }));
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.document().revision),
            revision
        );
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        assert!(app.read_with(&vcx, |app, _| {
            app.controller
                .profile_views()
                .first()
                .is_some_and(|profile| profile.active && profile.selected)
        }));
        assert!(app.read_with(&vcx, |app, _| {
            app.controller.storage().paths().activation_file.exists()
        }));

        with_app(&app, &mut vcx, |app, _, cx| {
            app.toggle_profile_active(&profile_id, false, cx)
        });
        assert!(!app.read_with(&vcx, |app, _| {
            app.controller.activation().is_active(&profile_id)
        }));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn apply_confirm_dialog_confirm_action_writes_hosts(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.request_apply(window, cx)
        });
        vcx.run_until_parked();
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        vcx.dispatch_action(gpui_base::actions::Confirm { secondary: false });
        vcx.run_until_parked();
        assert!(
            fs::read_to_string(&hosts_path)
                .unwrap()
                .contains("10.0.0.2\tapi.local")
        );
    }

    #[gpui::test]
    async fn import_dialog_confirm_merges_system_hosts_into_profile(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n10.0.0.9 imported.local\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_import_dialog(window, cx)
        });
        vcx.run_until_parked();
        vcx.dispatch_action(gpui_base::actions::Confirm { secondary: false });
        vcx.run_until_parked();
        assert!(app.read_with(&vcx, |app, _| {
            app.controller
                .entry_views()
                .iter()
                .any(|entry| entry.hostnames.contains("imported.local"))
        }));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn delete_selected_dialog_confirm_removes_by_stable_id(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        controller
            .add_entry("10.0.0.4", "second.local", "")
            .unwrap();
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.entry_views().len()),
            2
        );

        with_app(&app, &mut vcx, |app, _, cx| {
            app.set_all_entries_selected(true, cx)
        });
        assert_eq!(app.read_with(&vcx, |app, _| app.selected_entries.len()), 2);
        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_delete_selected_dialog(window, cx)
        });
        vcx.run_until_parked();
        vcx.dispatch_action(gpui_base::actions::Confirm { secondary: false });
        vcx.run_until_parked();
        assert!(app.read_with(&vcx, |app, _| app.controller.entry_views().is_empty()));
        assert!(app.read_with(&vcx, |app, _| app.selected_entries.is_empty()));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn backup_retention_lowering_requires_dialog_confirmation(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, controller) = fixture(hosts);
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.apply_preference(window, "backup-retention", "10", cx)
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| app
                .controller
                .pending_backup_retention_change()),
            Some((20, 10))
        );
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.preferences().backup_retention),
            20
        );
        vcx.run_until_parked();
        vcx.dispatch_action(gpui_base::actions::Confirm { secondary: false });
        vcx.run_until_parked();
        assert_eq!(
            app.read_with(&vcx, |app, _| app.controller.preferences().backup_retention),
            10
        );
        assert_eq!(
            app.read_with(&vcx, |app, _| app
                .controller
                .pending_backup_retention_change()),
            None
        );
    }

    #[gpui::test]
    async fn delete_entry_dialog_confirm_removes_only_the_profile_entry(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, controller) = fixture(hosts);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);
        let entry = app.read_with(&vcx, |app, _| app.controller.entry_views().remove(0));
        with_app(&app, &mut vcx, |app, window, cx| {
            app.open_delete_entry_dialog(&entry, window, cx)
        });
        vcx.run_until_parked();
        vcx.dispatch_action(gpui_base::actions::Confirm { secondary: false });
        vcx.run_until_parked();
        assert!(app.read_with(&vcx, |app, _| app.controller.entry_views().is_empty()));
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
    }

    #[gpui::test]
    async fn apply_dialog_cancel_revokes_confirmation_without_writing(cx: &mut TestAppContext) {
        let hosts = "127.0.0.1 localhost\n";
        let (directory, mut controller) = fixture(hosts);
        activate_selected(&mut controller);
        let hosts_path = directory.path().join("hosts");
        let (app, mut vcx) = open_window(cx, controller);

        with_app(&app, &mut vcx, |app, window, cx| {
            app.request_apply(window, cx)
        });
        vcx.run_until_parked();
        vcx.dispatch_action(gpui_base::actions::Cancel);
        vcx.run_until_parked();

        with_app(&app, &mut vcx, |app, _, cx| app.confirm_apply(cx));
        vcx.run_until_parked();
        assert_eq!(fs::read_to_string(&hosts_path).unwrap(), hosts);
        assert!(app.read_with(&vcx, |app, _| {
            app.controller
                .storage()
                .backups()
                .list()
                .unwrap()
                .is_empty()
        }));
        assert!(app.read_with(&vcx, |app, _| app.status.to_string().contains("请先")));
    }
}
