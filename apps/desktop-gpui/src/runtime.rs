use gpui::{
    App, AppContext, Bounds, Context, Global, TaskExt, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowId, WindowOptions, px, size,
};
use gpui_component::{Root, WindowExt as _};

use crabhosts_desktop_app::DesktopController;

use crate::app::DesktopApp;
use crate::native::{self, TrayCommand, TrayGuard, TrayMenuState};

struct Runtime {
    app: Option<gpui::Entity<DesktopApp>>,
    pending_controller: Option<DesktopController>,
    window: Option<WindowHandle<Root>>,
    tray: Option<TrayGuard>,
    last_tray_state: Option<TrayMenuState>,
    quitting: bool,
}

impl Global for Runtime {}

pub fn install(cx: &mut App, controller: DesktopController) -> Result<(), String> {
    let show_tray = controller.preferences().show_tray;
    let reduce_motion = controller
        .preferences()
        .reduce_motion
        .is_enabled(native::system_reduce_motion());
    cx.set_global(Runtime {
        app: None,
        pending_controller: Some(controller),
        window: None,
        tray: None,
        last_tray_state: None,
        quitting: false,
    });
    cx.on_window_closed(handle_window_closed).detach();

    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayCommand>();
    let tray = native::install_tray(cx, tray_tx)?;
    tray.set_visible(show_tray)?;
    cx.global_mut::<Runtime>().tray = Some(tray);
    cx.set_reduce_motion(reduce_motion);

    cx.spawn(async move |cx| {
        while let Ok(command) = tray_rx.recv().await {
            cx.update(|cx| handle_tray_command(command, cx));
        }
    })
    .detach();

    Ok(())
}

pub fn open_main_window(cx: &mut App) {
    let existing = cx.global::<Runtime>().app.clone();
    let opening = cx.open_window(window_options(cx), move |window, cx| {
        let app = existing.unwrap_or_else(|| {
            let controller = cx
                .global_mut::<Runtime>()
                .pending_controller
                .take()
                .expect("desktop controller must exist before opening the first window");
            let app = cx.new(|cx| DesktopApp::new(controller, window, cx));
            cx.global_mut::<Runtime>().app = Some(app.clone());
            cx.observe(&app, |app, cx| sync_tray_menu(&app, cx))
                .detach();
            sync_tray_menu(&app, cx);
            app
        });
        let handle = WindowHandle::<Root>::new(window.window_handle().window_id());
        {
            let runtime = cx.global_mut::<Runtime>();
            runtime.app = Some(app.clone());
            runtime.window = Some(handle);
        }
        let weak_app = app.downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            let Some(app) = weak_app.upgrade() else {
                return true;
            };
            let blocks_quit = app.read_with(cx, |app, _| {
                app.should_quit_on_window_close() && app.helper_busy()
            });
            if blocks_quit {
                app.update(cx, |app, cx| app.report_exit_blocked(cx));
                false
            } else {
                true
            }
        });
        cx.new(|cx| Root::new(app, window, cx))
    });
    opening.detach_and_log_err(cx);
}

pub fn sync_platform_preferences(cx: &mut App, show_tray: bool, reduce_motion: bool) {
    // Headless window tests do not install the Runtime global. They still
    // want preference transactions to exercise the same save/rollback path.
    if cx.has_global::<Runtime>() {
        let visibility = cx
            .global::<Runtime>()
            .tray
            .as_ref()
            .map(|tray| tray.set_visible(show_tray));
        if let Some(Err(error)) = visibility {
            log::error!("{error}");
        }
    }
    cx.set_reduce_motion(reduce_motion);
}

pub fn show_main_window(cx: &mut App) {
    let handle = cx.global::<Runtime>().window;
    if let Some(handle) = handle
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        cx.activate(true);
        return;
    }

    cx.global_mut::<Runtime>().window = None;
    open_main_window(cx);
    cx.activate(true);
}

pub fn request_quit(cx: &mut App) {
    let app = cx.global::<Runtime>().app.clone();
    let busy = app.as_ref().is_some_and(|app| app.read(cx).helper_busy());
    if busy {
        if let Some(app) = app {
            app.update(cx, |app, cx| app.report_exit_blocked(cx));
        }
        show_main_window(cx);
        return;
    }
    cx.global_mut::<Runtime>().quitting = true;
    cx.quit();
}

fn sync_tray_menu(app: &gpui::Entity<DesktopApp>, cx: &mut App) {
    let state = app.read(cx).tray_menu_state();
    if cx.global::<Runtime>().last_tray_state.as_ref() == Some(&state) {
        return;
    }
    let Some(tray) = cx.global::<Runtime>().tray.as_ref() else {
        return;
    };
    if let Err(error) = tray.set_menu(&state) {
        log::error!("failed to update the tray menu: {error}");
        return;
    }
    cx.global_mut::<Runtime>().last_tray_state = Some(state);
}

/// Runs `f` with the main window and the DesktopApp entity when both exist.
/// The dialog layer owns the foreground while it is open, so menu commands
/// must not open a second layer underneath it.
fn with_app_window(
    cx: &mut App,
    f: impl FnOnce(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>),
) {
    let app = cx.global::<Runtime>().app.clone();
    let handle = cx.global::<Runtime>().window;
    let (Some(app), Some(handle)) = (app, handle) else {
        return;
    };
    let _ = handle.update(cx, |_root, window, cx| {
        app.update(cx, |app, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            f(app, window, cx);
        });
    });
}

/// The ⌘⇧F menu item and shortcut. It is a no-op outside the Profiles view
/// and while a dialog is open, matching the Slint shell's guard.
pub fn toggle_preview_viewer(cx: &mut App) {
    with_app_window(cx, |app, window, cx| {
        app.toggle_preview_viewer(window, cx);
    });
}

/// Focuses the read-only, cross-Profile search palette.
pub fn open_global_search(cx: &mut App) {
    with_app_window(cx, |app, window, cx| {
        app.open_global_search(window, cx);
    });
}

/// Focuses the IP/Hostname filter in the selected Profile.
pub fn open_profile_search(cx: &mut App) {
    with_app_window(cx, |app, window, cx| {
        app.focus_profile_search(window, cx);
    });
}

fn handle_tray_command(command: TrayCommand, cx: &mut App) {
    match command {
        TrayCommand::Open => show_main_window(cx),
        TrayCommand::Settings => {
            open_settings(cx);
        }
        TrayCommand::Quit => request_quit(cx),
        TrayCommand::Apply => {
            show_main_window(cx);
            with_app_window(cx, |app, window, cx| {
                app.request_apply_from_tray(window, cx);
            });
        }
        TrayCommand::SelectProfile(id) => {
            show_main_window(cx);
            with_app_window(cx, |app, window, cx| {
                app.select_profile_from_tray(&id, window, cx);
            });
        }
    }
}

pub fn open_settings(cx: &mut App) {
    show_main_window(cx);
    let app = cx.global::<Runtime>().app.clone();
    if let Some(app) = app {
        app.update(cx, |app, cx| app.show_settings(cx));
    }
}

fn handle_window_closed(cx: &mut App, window_id: WindowId) {
    let app = {
        let runtime = cx.global_mut::<Runtime>();
        if runtime
            .window
            .is_some_and(|handle| handle.window_id() == window_id)
        {
            runtime.window = None;
        }
        runtime.app.clone()
    };

    let tray_present = cx.global::<Runtime>().tray.is_some();
    let keep_in_tray = app
        .as_ref()
        .is_some_and(|app| !app.read(cx).should_quit_on_window_close());
    if tray_present && keep_in_tray {
        return;
    }

    let already_quitting = cx.global::<Runtime>().quitting;
    if !already_quitting {
        cx.global_mut::<Runtime>().quitting = true;
        cx.quit();
    }
}

fn window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1080.0), px(760.0)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("CrabHosts".into()),
            ..Default::default()
        }),
        app_id: Some("dev.crabhosts.desktop".into()),
        window_min_size: Some(size(px(900.0), px(620.0))),
        ..Default::default()
    }
}
