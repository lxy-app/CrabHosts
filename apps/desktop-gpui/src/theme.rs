use gpui::{App, Hsla, WindowAppearance, px, rgb, rgba};
use gpui_component::{ActiveTheme, Theme, ThemeMode};

pub use crabhosts_desktop_app::ColorTheme;

pub const ALL_THEMES: [ColorTheme; 3] = [ColorTheme::System, ColorTheme::Light, ColorTheme::Dark];

pub fn label(theme: ColorTheme) -> &'static str {
    match theme {
        ColorTheme::System => "跟随系统",
        ColorTheme::Light => "浅色",
        ColorTheme::Dark => "暗黑",
    }
}

fn resolve(theme: ColorTheme, cx: &App) -> ThemeMode {
    match theme {
        ColorTheme::System => ThemeMode::from(cx.window_appearance()),
        ColorTheme::Light => ThemeMode::Light,
        ColorTheme::Dark => ThemeMode::Dark,
    }
}

pub fn apply(theme: ColorTheme, cx: &mut App) {
    let mode = match theme {
        ColorTheme::System => {
            // Clear any previous manual chrome override before resolving
            // the real system appearance.
            cx.set_window_appearance(None);
            resolve(theme, cx)
        }
        ColorTheme::Light => ThemeMode::Light,
        ColorTheme::Dark => ThemeMode::Dark,
    };

    apply_mode(mode, cx);

    cx.set_window_appearance(match theme {
        ColorTheme::System => None,
        ColorTheme::Light => Some(WindowAppearance::Light),
        ColorTheme::Dark => Some(WindowAppearance::Dark),
    });
    cx.refresh_windows();
}

pub fn apply_mode(mode: ThemeMode, cx: &mut App) {
    // Load the built-in baseline for the requested mode, then replace every
    // surface color that the application owns with the CrabHosts palette.
    Theme::change(mode, None, cx);

    let palette = if mode.is_dark() { DARK } else { LIGHT };
    let color = |value: u32| Hsla::from(rgb(value));
    let overlay = Hsla::from(rgba(palette.overlay));
    let transparent: Hsla = rgba(0x00000000).into();

    Theme::update(cx, |theme| {
        theme.background = color(palette.background);
        theme.foreground = color(palette.text);
        theme.border = color(palette.border);
        theme.input = color(palette.border);
        theme.ring = color(palette.focus);
        theme.caret = color(palette.primary);

        theme.primary = color(palette.primary);
        theme.primary_hover = color(palette.primary_hover);
        theme.primary_active = color(palette.primary_hover);
        theme.primary_foreground = color(palette.primary_foreground);

        theme.secondary = color(palette.surface);
        theme.secondary_hover = color(palette.hover);
        theme.secondary_active = color(palette.selected);
        theme.secondary_foreground = color(palette.text_secondary);
        theme.muted = color(palette.hover);
        theme.muted_foreground = color(palette.text_muted);
        theme.accent = color(palette.selected);
        theme.accent_foreground = color(palette.text);

        theme.danger = color(palette.danger);
        theme.danger_hover = color(palette.danger_hover);
        theme.danger_active = color(palette.danger_hover);
        theme.danger_foreground = color(palette.primary_foreground);

        theme.button = color(palette.surface);
        theme.button_hover = color(palette.hover);
        theme.button_active = color(palette.selected);
        theme.button_foreground = color(palette.text);
        theme.button_primary = color(palette.primary);
        theme.button_primary_hover = color(palette.primary_hover);
        theme.button_primary_active = color(palette.primary_hover);
        theme.button_primary_foreground = color(palette.primary_foreground);
        theme.button_danger = color(palette.danger);
        theme.button_danger_hover = color(palette.danger_hover);
        theme.button_danger_active = color(palette.danger_hover);
        theme.button_danger_foreground = color(palette.primary_foreground);
        theme.button_secondary = color(palette.surface);
        theme.button_secondary_hover = color(palette.hover);
        theme.button_secondary_active = color(palette.selected);
        theme.button_secondary_foreground = color(palette.text);

        theme.popover = color(palette.surface);
        theme.popover_foreground = color(palette.text);
        theme.sidebar = color(palette.sidebar);
        theme.sidebar_foreground = color(palette.text_secondary);
        theme.sidebar_border = color(palette.border);
        theme.sidebar_accent = color(palette.selected);
        theme.sidebar_accent_foreground = color(palette.text);
        theme.sidebar_primary = color(palette.primary);
        theme.sidebar_primary_foreground = color(palette.primary_foreground);
        theme.title_bar = color(palette.background);
        theme.title_bar_border = color(palette.border);
        theme.status_bar = color(palette.background);
        theme.status_bar_border = color(palette.border);
        theme.overlay = overlay;
        theme.selection = color(palette.selected);
        theme.switch = color(palette.border_strong);
        theme.switch_thumb = color(palette.primary_foreground);

        theme.colors.list = color(palette.surface);
        theme.list_hover = color(palette.hover);
        theme.list_active = color(palette.selected);
        theme.list_active_border = color(palette.primary);
        theme.list_even = color(palette.background);
        theme.list_head = color(palette.background);
        theme.table = color(palette.surface);
        theme.table_hover = color(palette.hover);
        theme.table_active = color(palette.selected);
        theme.table_active_border = color(palette.primary);
        theme.table_even = color(palette.background);
        theme.table_head = color(palette.background);
        theme.table_head_foreground = color(palette.text_secondary);
        theme.table_row_border = color(palette.border);
        theme.table_foot = color(palette.background);
        theme.table_foot_foreground = color(palette.text_secondary);

        theme.tab = color(palette.surface);
        theme.tab_active = color(palette.selected);
        theme.tab_active_foreground = color(palette.text);
        theme.tab_foreground = color(palette.text_secondary);
        theme.tab_bar = color(palette.background);
        theme.tab_bar_segmented = color(palette.hover);

        theme.link = color(palette.primary);
        theme.link_hover = color(palette.primary_hover);
        theme.link_active = color(palette.primary_hover);
        theme.progress_bar = color(palette.primary);
        theme.skeleton = color(palette.hover);
        theme.slider_bar = color(palette.border);
        theme.slider_thumb = color(palette.primary);
        theme.group_box = color(palette.surface);
        theme.group_box_foreground = color(palette.text);
        theme.accordion = color(palette.surface);
        theme.drag_border = color(palette.primary);
        theme.drop_target = color(palette.selected);
        theme.scrollbar = transparent;
        theme.scrollbar_thumb = color(palette.border_strong);
        theme.scrollbar_thumb_hover = color(palette.text_muted);
        theme.window_border = color(palette.border_strong);

        theme.success = color(palette.success);
        theme.success_hover = color(palette.success);
        theme.success_active = color(palette.success);
        theme.success_foreground = color(palette.primary_foreground);
        theme.warning = color(palette.warning);
        theme.warning_hover = color(palette.warning);
        theme.warning_active = color(palette.warning);
        theme.warning_foreground = color(palette.primary_foreground);
        theme.info = color(palette.primary);
        theme.info_hover = color(palette.primary_hover);
        theme.info_active = color(palette.primary_hover);
        theme.info_foreground = color(palette.primary_foreground);

        // The component library derives its control text (`text_sm`) and its
        // spacing scale from this value: 15px keeps buttons and inputs at the
        // 13px body size.
        theme.font_size = px(15.);
        theme.radius = px(6.);
        theme.radius_lg = px(8.);
        theme.font_size = px(13.);
        theme.mono_font_size = px(12.);
        theme.shadow = true;
    });
}

#[derive(Clone, Copy)]
struct Palette {
    background: u32,
    sidebar: u32,
    surface: u32,
    surface_raised: u32,
    field: u32,
    hover: u32,
    selected: u32,
    border: u32,
    border_strong: u32,
    text: u32,
    text_secondary: u32,
    text_muted: u32,
    disabled: u32,
    primary: u32,
    primary_hover: u32,
    primary_foreground: u32,
    primary_soft: u32,
    focus: u32,
    danger: u32,
    danger_hover: u32,
    danger_soft: u32,
    success: u32,
    success_soft: u32,
    warning: u32,
    overlay: u32,
    diff_add_bg: u32,
    diff_add_text: u32,
    diff_remove_bg: u32,
    diff_remove_text: u32,
}

const LIGHT: Palette = Palette {
    background: 0xF6F8FA,
    sidebar: 0xFFFFFF,
    surface: 0xFFFFFF,
    surface_raised: 0xFFFFFF,
    field: 0xFFFFFF,
    hover: 0xF3F4F6,
    selected: 0xDDF4FF,
    border: 0xD0D7DE,
    border_strong: 0xAFB8C1,
    text: 0x1F2328,
    text_secondary: 0x57606A,
    text_muted: 0x626B77,
    disabled: 0x8C959F,
    primary: 0x0969DA,
    primary_hover: 0x0550AE,
    primary_foreground: 0xFFFFFF,
    primary_soft: 0xDDF4FF,
    focus: 0x0969DA,
    danger: 0xCF222E,
    danger_hover: 0xA40E26,
    danger_soft: 0xFFEBE9,
    success: 0x1A7F37,
    success_soft: 0xDAFBE1,
    warning: 0xB45309,
    overlay: 0x1F232866,
    diff_add_bg: 0xDAFBE1,
    diff_add_text: 0x116329,
    diff_remove_bg: 0xFFEBE9,
    diff_remove_text: 0x82071E,
};

const DARK: Palette = Palette {
    background: 0x0D1117,
    sidebar: 0x010409,
    surface: 0x161B22,
    surface_raised: 0x1C2128,
    field: 0x0D1117,
    hover: 0x21262D,
    selected: 0x17324D,
    border: 0x30363D,
    border_strong: 0x484F58,
    text: 0xE6EDF3,
    text_secondary: 0xB1BAC4,
    text_muted: 0x8B949E,
    disabled: 0x6E7681,
    primary: 0x1F6FEB,
    primary_hover: 0x1859C9,
    primary_foreground: 0xFFFFFF,
    primary_soft: 0x132F4C,
    focus: 0x58A6FF,
    danger: 0xDA3633,
    danger_hover: 0xB62324,
    danger_soft: 0x3C1618,
    success: 0x3FB950,
    success_soft: 0x12261E,
    warning: 0xD29922,
    overlay: 0x010409CC,
    diff_add_bg: 0x12261E,
    diff_add_text: 0x7EE787,
    diff_remove_bg: 0x3C1618,
    diff_remove_text: 0xFFA198,
};

/// Semantic colors for application-owned surfaces.
///
/// Component colors keep coming from the gpui-component [`Theme`], which
/// [`apply_mode`] fills from the same palette, so views never spell out
/// hexadecimal values.
///
/// The set mirrors the token table of the migration plan; tokens that no
/// view reads yet stay here for the pages still to come.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct Tokens {
    pub background: Hsla,
    pub sidebar: Hsla,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub field: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub disabled: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_foreground: Hsla,
    pub primary_soft: Hsla,
    pub focus: Hsla,
    pub danger: Hsla,
    pub danger_hover: Hsla,
    pub danger_soft: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub overlay: Hsla,
    pub diff_add_bg: Hsla,
    pub diff_add_text: Hsla,
    pub diff_remove_bg: Hsla,
    pub diff_remove_text: Hsla,
}

impl Tokens {
    fn from_palette(palette: &Palette) -> Self {
        let color = |value: u32| Hsla::from(rgb(value));
        Self {
            background: color(palette.background),
            sidebar: color(palette.sidebar),
            surface: color(palette.surface),
            surface_raised: color(palette.surface_raised),
            field: color(palette.field),
            hover: color(palette.hover),
            selected: color(palette.selected),
            border: color(palette.border),
            border_strong: color(palette.border_strong),
            text: color(palette.text),
            text_secondary: color(palette.text_secondary),
            text_muted: color(palette.text_muted),
            disabled: color(palette.disabled),
            primary: color(palette.primary),
            primary_hover: color(palette.primary_hover),
            primary_foreground: color(palette.primary_foreground),
            primary_soft: color(palette.primary_soft),
            focus: color(palette.focus),
            danger: color(palette.danger),
            danger_hover: color(palette.danger_hover),
            danger_soft: color(palette.danger_soft),
            success: color(palette.success),
            success_soft: color(palette.success_soft),
            warning: color(palette.warning),
            warning_soft: color(palette.warning).opacity(0.14),
            overlay: Hsla::from(rgba(palette.overlay)),
            diff_add_bg: color(palette.diff_add_bg),
            diff_add_text: color(palette.diff_add_text),
            diff_remove_bg: color(palette.diff_remove_bg),
            diff_remove_text: color(palette.diff_remove_text),
        }
    }
}

/// The semantic tokens for the mode the theme is currently in.
pub fn tokens(cx: &App) -> Tokens {
    let palette = if cx.theme().mode.is_dark() {
        &DARK
    } else {
        &LIGHT
    };
    Tokens::from_palette(palette)
}

/// System light/dark state, used for testable `System` resolution.
#[allow(dead_code)]
pub fn system_is_light(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Light | WindowAppearance::VibrantLight
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_appearance_is_reduced_to_light_or_dark() {
        assert!(system_is_light(WindowAppearance::Light));
        assert!(system_is_light(WindowAppearance::VibrantLight));
        assert!(!system_is_light(WindowAppearance::Dark));
        assert!(!system_is_light(WindowAppearance::VibrantDark));
    }

    #[test]
    fn theme_choices_have_stable_labels() {
        assert_eq!(label(ColorTheme::System), "跟随系统");
        assert_eq!(label(ColorTheme::Light), "浅色");
        assert_eq!(label(ColorTheme::Dark), "暗黑");
        assert_eq!(
            ALL_THEMES,
            [ColorTheme::System, ColorTheme::Light, ColorTheme::Dark]
        );
    }
}
