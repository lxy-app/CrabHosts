use async_channel::Sender;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    Settings,
    Quit,
    Apply,
    SelectProfile(String),
}

/// One profile row of the dynamic Tray menu. The id is the stable Profile id
/// used by activation, never the (renameable) display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayProfile {
    pub id: String,
    pub name: String,
    pub entry_count: usize,
    pub selected: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenuState {
    pub active_count: usize,
    pub active_profile_names: String,
    pub in_sync: bool,
    pub activation_loaded: bool,
    pub profiles: Vec<TrayProfile>,
}

pub(crate) fn tray_command_for_id(id: &str) -> Option<TrayCommand> {
    match id {
        "open" => Some(TrayCommand::Open),
        "settings" => Some(TrayCommand::Settings),
        "quit" => Some(TrayCommand::Quit),
        "apply" => Some(TrayCommand::Apply),
        _ => id
            .strip_prefix("profile:")
            .filter(|id| !id.is_empty())
            .map(|id| TrayCommand::SelectProfile(id.to_owned())),
    }
}

#[cfg(not(target_os = "macos"))]
pub struct TrayGuard;

#[cfg(not(target_os = "macos"))]
impl TrayGuard {
    pub fn set_visible(&self, _visible: bool) -> std::result::Result<(), String> {
        Ok(())
    }

    pub fn set_menu(&self, _state: &TrayMenuState) -> std::result::Result<(), String> {
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn install_tray(
    _cx: &mut gpui::App,
    sender: Sender<TrayCommand>,
) -> std::result::Result<TrayGuard, String> {
    drop(sender);
    Ok(TrayGuard)
}

#[cfg(not(target_os = "macos"))]
pub fn install_quit_guard() -> std::result::Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn set_helper_busy(_busy: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn system_reduce_motion() -> bool {
    false
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Sender, TrayCommand, TrayMenuState};
    use gpui::App;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconId};

    static HELPER_BUSY: AtomicBool = AtomicBool::new(false);
    const TRAY_ICON_SCALE_FACTOR: f64 = 2.0;

    pub struct TrayGuard {
        tray: TrayIcon,
    }

    impl TrayGuard {
        pub fn set_visible(&self, visible: bool) -> std::result::Result<(), String> {
            self.tray
                .set_visible(visible)
                .map_err(|error| format!("failed to change tray visibility: {error}"))
        }

        /// Rebuilds the native menu from the controller snapshot. The menu
        /// item callback ids carry stable Profile ids, so renaming a Profile
        /// or changing the active set cannot select the wrong target.
        pub fn set_menu(&self, state: &TrayMenuState) -> std::result::Result<(), String> {
            let menu = build_menu(state)?;
            self.tray.set_menu(Some(Box::new(menu)));
            self.tray
                .set_tooltip(Some(format!(
                    "CrabHosts · 已启用 {} 个 Profile",
                    state.active_count
                )))
                .map_err(|error| format!("failed to update tray tooltip: {error}"))
        }
    }

    fn build_menu(state: &TrayMenuState) -> std::result::Result<Menu, String> {
        let open = MenuItem::with_id("open", "打开 CrabHosts", true, None);
        let settings = MenuItem::with_id("settings", "设置…", true, None);
        let status = MenuItem::with_id(
            "status",
            format!(
                "已启用 {} 个 Profile · {}",
                state.active_count,
                if state.in_sync {
                    "已同步"
                } else {
                    "待应用"
                }
            ),
            false,
            None,
        );
        let switch_hint = MenuItem::with_id(
            "switch-hint",
            "切换编辑 Profile（不会写入系统）",
            false,
            None,
        );
        let apply = MenuItem::with_id(
            "apply",
            format!("应用启用组合（{} 个）…", state.active_count),
            state.activation_loaded && !state.in_sync,
            None,
        );
        let quit = MenuItem::with_id("quit", "退出 CrabHosts", true, None);

        let menu = Menu::new();
        menu.append_items(&[&open, &settings, &PredefinedMenuItem::separator(), &status])
            .map_err(|error| format!("failed to create tray menu: {error}"))?;
        if state.active_count > 0 {
            let names = MenuItem::with_id(
                "active-names",
                format!("组合：{}", state.active_profile_names),
                false,
                None,
            );
            menu.append(&names)
                .map_err(|error| format!("failed to append tray menu item: {error}"))?;
        }
        menu.append(&switch_hint)
            .map_err(|error| format!("failed to append tray menu item: {error}"))?;
        for profile in &state.profiles {
            let prefix = match (profile.selected, profile.active) {
                (true, true) => "编辑中 · 已启用 · ",
                (true, false) => "编辑中 · ",
                (false, true) => "已启用 · ",
                (false, false) => "",
            };
            let item = MenuItem::with_id(
                format!("profile:{}", profile.id),
                format!("{prefix}{} · {} 条", profile.name, profile.entry_count),
                true,
                None,
            );
            menu.append(&item)
                .map_err(|error| format!("failed to append tray menu item: {error}"))?;
        }
        menu.append_items(&[
            &PredefinedMenuItem::separator(),
            &apply,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|error| format!("failed to build tray menu: {error}"))?;
        Ok(menu)
    }

    fn load_tray_icon() -> std::result::Result<tray_icon::Icon, String> {
        let decoded =
            image::load_from_memory(include_bytes!("../../desktop/ui/assets/tray-macos.png"))
                .map_err(|error| format!("failed to decode tray icon: {error}"))?
                .to_rgba8();
        let (width, height) = decoded.dimensions();
        // The shared asset contains 2x Retina pixels. Without this explicit scale,
        // tray-icon treats it as 48x36 points and enlarges it to the menu-bar cap.
        tray_icon::Icon::from_rgba_with_scale(
            decoded.into_raw(),
            width,
            height,
            TRAY_ICON_SCALE_FACTOR,
        )
        .map_err(|error| format!("invalid tray icon pixels: {error}"))
    }

    pub fn install_tray(
        _cx: &mut App,
        sender: Sender<TrayCommand>,
    ) -> std::result::Result<TrayGuard, String> {
        let menu = build_menu(&TrayMenuState::default())?;
        let icon = load_tray_icon()?;

        let tray = TrayIconBuilder::new()
            .with_id(TrayIconId::new("crabhosts-tray"))
            .with_tooltip("CrabHosts")
            .with_menu(Box::new(menu))
            .with_icon_templated(icon)
            .build()
            .map_err(|error| format!("failed to create tray icon: {error}"))?;

        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let command = super::tray_command_for_id(event.id.0.as_str());
            if let Some(command) = command {
                let _ = sender.try_send(command);
            }
        })));

        Ok(TrayGuard { tray })
    }

    pub fn install_quit_guard() -> std::result::Result<(), String> {
        use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
        use objc2::sel;
        use objc2_app_kit::NSApplicationTerminateReply;

        unsafe extern "C-unwind" fn should_terminate(
            _this: *mut AnyObject,
            _cmd: Sel,
            _app: *mut AnyObject,
        ) -> NSApplicationTerminateReply {
            if HELPER_BUSY.load(Ordering::SeqCst) {
                NSApplicationTerminateReply::TerminateCancel
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
        }

        let selector = sel!(applicationShouldTerminate:);
        let Some(class) = AnyClass::get(c"GPUIApplicationDelegate") else {
            return Err(
                "GPUIApplicationDelegate is unavailable; refusing to start without a quit guard"
                    .into(),
            );
        };
        if class.instance_method(selector).is_some() {
            return Err(
                "GPUIApplicationDelegate already has a termination policy; refusing to replace it"
                    .into(),
            );
        }

        let added = unsafe {
            // SAFETY: the method signature is NSUInteger applicationShouldTerminate:(id),
            // with one argument, and the C-unwind callback cannot unwind through AppKit.
            objc2::ffi::class_addMethod(
                (class as *const AnyClass).cast_mut(),
                selector,
                core::mem::transmute::<
                    unsafe extern "C-unwind" fn(
                        *mut AnyObject,
                        Sel,
                        *mut AnyObject,
                    ) -> NSApplicationTerminateReply,
                    Imp,
                >(should_terminate),
                c"Q@:@".as_ptr(),
            )
        };
        if added.as_bool() {
            Ok(())
        } else {
            Err("macOS rejected the GPUI termination callback".into())
        }
    }

    pub fn set_helper_busy(busy: bool) {
        HELPER_BUSY.store(busy, Ordering::SeqCst);
    }

    pub fn system_reduce_motion() -> bool {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }

    #[cfg(test)]
    mod tests {
        use super::{TRAY_ICON_SCALE_FACTOR, load_tray_icon};

        const TRAY_ICON_PIXEL_DIMENSIONS: (u32, u32) = (48, 36);

        #[test]
        fn embedded_tray_icon_has_2x_retina_geometry() {
            let decoded =
                image::load_from_memory(include_bytes!("../../desktop/ui/assets/tray-macos.png"))
                    .unwrap()
                    .to_rgba8();
            assert_eq!(decoded.dimensions(), TRAY_ICON_PIXEL_DIMENSIONS);
            assert_eq!(TRAY_ICON_SCALE_FACTOR, 2.0);
            assert_eq!(
                (
                    f64::from(decoded.width()) / TRAY_ICON_SCALE_FACTOR,
                    f64::from(decoded.height()) / TRAY_ICON_SCALE_FACTOR,
                ),
                (24.0, 18.0)
            );
            load_tray_icon().unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::{
    TrayGuard, install_quit_guard, install_tray, set_helper_busy, system_reduce_motion,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_ids_map_to_expected_commands() {
        assert_eq!(tray_command_for_id("open"), Some(TrayCommand::Open));
        assert_eq!(tray_command_for_id("settings"), Some(TrayCommand::Settings));
        assert_eq!(tray_command_for_id("quit"), Some(TrayCommand::Quit));
        assert_eq!(tray_command_for_id("apply"), Some(TrayCommand::Apply));
        assert_eq!(
            tray_command_for_id("profile:11111111-2222-3333-4444-555555555555"),
            Some(TrayCommand::SelectProfile(
                "11111111-2222-3333-4444-555555555555".into()
            ))
        );
        assert_eq!(tray_command_for_id("profile:"), None);
        assert_eq!(tray_command_for_id("unknown"), None);
    }
}
