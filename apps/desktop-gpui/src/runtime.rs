use gpui::{
    App, AppContext, Bounds, Global, TaskExt, TitlebarOptions, WindowBounds, WindowHandle,
    WindowId, WindowOptions, px, size,
};
use gpui_component::Root;

use crabhosts_desktop_app::DesktopController;

use crate::app::PrototypeApp;
use crate::native::{self, TrayCommand, TrayGuard};

struct Runtime {
    app: Option<gpui::Entity<PrototypeApp>>,
    pending_controller: Option<DesktopController>,
    window: Option<WindowHandle<Root>>,
    tray: Option<TrayGuard>,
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
            let app = cx.new(|cx| PrototypeApp::new(controller, window, cx));
            cx.global_mut::<Runtime>().app = Some(app.clone());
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
    let visibility = cx
        .global::<Runtime>()
        .tray
        .as_ref()
        .map(|tray| tray.set_visible(show_tray));
    if let Some(Err(error)) = visibility {
        log::error!("{error}");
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

fn handle_tray_command(command: TrayCommand, cx: &mut App) {
    match command {
        TrayCommand::Open => show_main_window(cx),
        TrayCommand::Settings => {
            open_settings(cx);
        }
        TrayCommand::Quit => request_quit(cx),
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
            title: Some("CrabHosts — GPUI 原型".into()),
            ..Default::default()
        }),
        app_id: Some("dev.crabhosts.desktop.gpui-prototype".into()),
        window_min_size: Some(size(px(900.0), px(620.0))),
        ..Default::default()
    }
}
