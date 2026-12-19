use async_channel::Sender;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    Settings,
    Quit,
}

pub(crate) fn tray_command_for_id(id: &str) -> Option<TrayCommand> {
    match id {
        "open" => Some(TrayCommand::Open),
        "settings" => Some(TrayCommand::Settings),
        "quit" => Some(TrayCommand::Quit),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
pub struct TrayGuard;

#[cfg(not(target_os = "macos"))]
impl TrayGuard {
    pub fn set_visible(&self, _visible: bool) -> std::result::Result<(), String> {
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
    use super::{Sender, TrayCommand};
    use gpui::App;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconId};

    static HELPER_BUSY: AtomicBool = AtomicBool::new(false);

    pub struct TrayGuard {
        _tray: TrayIcon,
    }

    impl TrayGuard {
        pub fn set_visible(&self, visible: bool) -> std::result::Result<(), String> {
            self._tray
                .set_visible(visible)
                .map_err(|error| format!("failed to change tray visibility: {error}"))
        }
    }

    pub fn install_tray(
        _cx: &mut App,
        sender: Sender<TrayCommand>,
    ) -> std::result::Result<TrayGuard, String> {
        let open = MenuItem::with_id("open", "打开 CrabHosts", true, None);
        let settings = MenuItem::with_id("settings", "设置…", true, None);
        let separator = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id("quit", "退出 CrabHosts", true, None);

        let menu = Menu::new();
        menu.append_items(&[&open, &settings, &separator, &quit])
            .map_err(|error| format!("failed to create tray menu: {error}"))?;

        let decoded =
            image::load_from_memory(include_bytes!("../../desktop/ui/assets/tray-macos.png"))
                .map_err(|error| format!("failed to decode tray icon: {error}"))?
                .to_rgba8();
        let (width, height) = decoded.dimensions();
        let icon = tray_icon::Icon::from_rgba(decoded.into_raw(), width, height)
            .map_err(|error| format!("invalid tray icon pixels: {error}"))?;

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

        Ok(TrayGuard { _tray: tray })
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
        assert_eq!(tray_command_for_id("unknown"), None);
    }
}
