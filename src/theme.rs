//! Look of the settings window: fonts, icons and the dark/light palettes.
//! Every palette value is one colour of `mock/editor-mock.html`.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Vec2};

use crate::config::Theme;

// Font Awesome 6 Free (solid) code points.
pub const I_CROSSHAIRS: &str = "\u{f05b}";
pub const I_EYE: &str = "\u{f06e}";
pub const I_EYE_SLASH: &str = "\u{f070}";
pub const I_UP: &str = "\u{f062}";
pub const I_DOWN: &str = "\u{f063}";
pub const I_TRASH: &str = "\u{f2ed}";
pub const I_PLUS: &str = "\u{f067}";
pub const I_IMAGE: &str = "\u{f03e}";
pub const I_SAVE: &str = "\u{f0c7}";
pub const I_WARN: &str = "\u{f071}";
pub const I_FOLDER: &str = "\u{f07c}";
pub const I_DOT: &str = "\u{f111}";
pub const I_RING: &str = "\u{f1ce}";
pub const I_CHEVRON: &str = "\u{f077}";
pub const I_CHEVRON_DOWN: &str = "\u{f078}";
pub const I_GEAR: &str = "\u{f013}";
pub const I_BOOKMARK: &str = "\u{f02e}";
pub const I_COPY: &str = "\u{f0c5}";
pub const I_CHECK: &str = "\u{f00c}";
pub const I_PEN: &str = "\u{f303}";
pub const I_LOCK: &str = "\u{f023}";
pub const I_UNLOCK: &str = "\u{f3c1}";
pub const I_LAYERS: &str = "\u{f5fd}";
pub const I_GRID: &str = "\u{f00a}";
pub const I_KEYBOARD: &str = "\u{f11c}";
pub const I_DESKTOP: &str = "\u{f108}";
pub const I_SHARE: &str = "\u{f1e0}";

#[derive(Clone, Copy)]
pub struct Palette {
    /// Window background.
    pub bg: Color32,
    /// Group surfaces.
    pub raise: Color32,
    /// Text fields and segmented controls.
    pub field: Color32,
    /// Hover fills, secondary buttons, active segment, toast.
    pub hover: Color32,
    /// Dividers, slider tracks, switch off.
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    /// Fill of a selected list row.
    pub accent_bg: Color32,
    /// Text and knobs on an accent fill.
    pub on_accent: Color32,
    /// Preview stage and thumbnails.
    pub stage: Color32,
    pub danger: Color32,
}

pub fn palette(theme: Theme) -> Palette {
    let hex = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    match theme {
        Theme::Dark => Palette {
            bg: hex(0x121316),
            raise: hex(0x1B1C20),
            field: hex(0x141518),
            hover: hex(0x25272C),
            line: hex(0x2A2C32),
            text: hex(0xE6E7EA),
            muted: hex(0x7D828C),
            accent: hex(0x3DDC84),
            accent_bg: hex(0x1C3326),
            on_accent: hex(0x0D1A12),
            stage: hex(0x0C0D0F),
            danger: hex(0xF05A5A),
        },
        Theme::Light => Palette {
            bg: hex(0xEEF0F3),
            raise: hex(0xFFFFFF),
            field: hex(0xF2F3F5),
            hover: hex(0xECEEF1),
            line: hex(0xE1E3E7),
            text: hex(0x1B1D21),
            muted: hex(0x6B707A),
            accent: hex(0x129E50),
            accent_bg: hex(0xE3F5EA),
            on_accent: hex(0xFFFFFF),
            stage: hex(0xE4E6EA),
            danger: hex(0xD03333),
        },
    }
}

pub fn heading() -> FontFamily {
    FontFamily::Name("heading".into())
}

pub fn setup_fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("poppins", include_bytes!("../assets/fonts/poppins-regular.ttf"));
    add("poppins-semi", include_bytes!("../assets/fonts/poppins-semibold.ttf"));
    add("fa", include_bytes!("../assets/fonts/fa-solid-900.ttf"));
    f.families.insert(FontFamily::Proportional, vec!["poppins".into(), "fa".into()]);
    f.families.insert(FontFamily::Monospace, vec!["poppins".into(), "fa".into()]);
    f.families.insert(heading(), vec!["poppins-semi".into(), "fa".into()]);
    ctx.set_fonts(f);
}

/// Style for the few stock egui widgets that remain (text fields, menus, colour picker,
/// tooltips, scroll bar). Everything else is drawn by the editor itself.
pub fn apply(ctx: &egui::Context, theme: Theme) {
    let p = palette(theme);
    let mut style = (*ctx.global_style()).clone();
    style.visuals = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    let v = &mut style.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.raise;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.raise;
    v.code_bg_color = p.field;
    v.override_text_color = Some(p.text);
    v.selection.bg_fill = p.accent_bg;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    // bg_fill also colours the scroll bar handle: line colour as in the mock.
    v.widgets.inactive.weak_bg_fill = p.hover;
    v.widgets.inactive.bg_fill = p.line;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = p.line;
    v.widgets.hovered.bg_fill = p.muted;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.weak_bg_fill = p.accent_bg;
    v.widgets.active.bg_fill = p.muted;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.open.weak_bg_fill = p.hover;
    v.widgets.open.bg_stroke = Stroke::NONE;

    use egui::{FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(12.0)),
        (TextStyle::Button, FontId::proportional(12.0)),
        (TextStyle::Monospace, FontId::proportional(12.0)),
        (TextStyle::Heading, FontId::new(12.0, heading())),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.interact_size = Vec2::new(28.0, 20.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    // Floating 4 px bar in the line colour, always visible while there is something to scroll.
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 4.0,
        floating_width: 4.0,
        floating_allocated_width: 0.0,
        bar_inner_margin: 0.0,
        bar_outer_margin: 0.0,
        handle_min_length: 24.0,
        foreground_color: false,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        dormant_handle_opacity: 1.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        ..egui::style::ScrollStyle::solid()
    };
    ctx.set_global_style(style);
}
