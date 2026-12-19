mod app;
mod native;
mod runtime;
mod theme;
mod widgets;

use crabhosts_core::Storage;
use crabhosts_desktop_app::DesktopController;
use gpui::{App, KeyBinding, Menu, MenuItem, QuitMode, actions};
use gpui_kit_assets::AllAssets;
use gpui_platform::application;

actions!(
    crabhosts_desktop,
    [
        Quit,
        OpenSettings,
        OpenPreviewViewer,
        OpenGlobalSearch,
        OpenProfileSearch
    ]
);

fn quit(_: &Quit, cx: &mut App) {
    runtime::request_quit(cx);
}

fn open_settings(_: &OpenSettings, cx: &mut App) {
    runtime::open_settings(cx);
}

fn open_preview_viewer(_: &OpenPreviewViewer, cx: &mut App) {
    runtime::toggle_preview_viewer(cx);
}

fn open_global_search(_: &OpenGlobalSearch, cx: &mut App) {
    runtime::open_global_search(cx);
}

fn open_profile_search(_: &OpenProfileSearch, cx: &mut App) {
    runtime::open_profile_search(cx);
}

fn install_app_menu(cx: &mut App) {
    cx.on_action(quit);
    cx.on_action(open_settings);
    cx.on_action(open_preview_viewer);
    cx.on_action(open_global_search);
    cx.on_action(open_profile_search);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-shift-f", OpenPreviewViewer, None),
        KeyBinding::new("cmd-k", OpenGlobalSearch, None),
        KeyBinding::new("ctrl-k", OpenGlobalSearch, None),
        KeyBinding::new("cmd-f", OpenProfileSearch, None),
        KeyBinding::new("ctrl-f", OpenProfileSearch, None),
    ]);
    cx.set_menus([Menu::new("CrabHosts").items([
        MenuItem::action("设置…", OpenSettings),
        MenuItem::action("搜索全部解析", OpenGlobalSearch),
        MenuItem::action("搜索当前 Profile", OpenProfileSearch),
        MenuItem::action("全屏预览", OpenPreviewViewer),
        MenuItem::separator(),
        MenuItem::action("退出 CrabHosts", Quit),
    ])]);
}

fn main() {
    env_logger::init();

    let app = application()
        // The views draw Lucide icons beyond the component library's default
        // bundle, so the complete catalog is embedded.
        .with_assets(AllAssets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(runtime::show_main_window);
    app.run(|cx: &mut App| {
        gpui_component::init(cx);

        if let Err(error) = native::install_quit_guard() {
            log::error!("Refusing to start without a working quit guard: {error}");
            cx.quit();
            return;
        }

        let storage = match Storage::from_env() {
            Ok(storage) => storage,
            Err(error) => {
                log::error!("Failed to resolve desktop storage paths: {error}");
                cx.quit();
                return;
            }
        };
        let mut controller = DesktopController::new(storage);
        if let Err(error) = controller.refresh() {
            log::error!("{error}");
        }
        theme::apply(controller.preferences().theme, cx);

        if let Err(error) = runtime::install(cx, controller) {
            log::error!("Failed to initialize the desktop runtime: {error}");
            cx.quit();
            return;
        }
        install_app_menu(cx);
        runtime::open_main_window(cx);
        cx.activate(true);
    });
}
