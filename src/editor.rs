//! Settings window (`reticle.exe --editor`), a separate process so it costs nothing once closed.
//!
//! The look follows `mock/editor-mock.html` (egui points = CSS px): header with the overlay
//! switch, preview stage, three text tabs, and the tab content as rounded groups that scroll.
//! Controls are drawn by hand (`allocate_exact_size` / `interact` + painter); stock egui widgets
//! remain only for text fields, menus and the colour picker. Every change is written to the
//! config right away and the overlay is told to reload.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::ecolor::Hsva;
use eframe::egui::text::{Galley, LayoutJob, TextWrapping};
use eframe::egui::widgets::color_picker::{self, Alpha};
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, FontId, Frame, Id, Layout, Margin, Order, Popup,
    PopupCloseBehavior, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
    UiBuilder, Vec2,
};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
use windows::core::PCWSTR;

use crate::app::{CONTROL_CLASS, WM_RELOAD};
use crate::autostart;
use crate::clipboard;
use crate::config::{
    self, AimMode, ChevronLayer, CircleLayer, Config, CrossLayer, Crosshair, DotLayer, ImageLayer, LIMIT_ANGLE,
    LIMIT_CHEVRON, LIMIT_DOT, LIMIT_GAP, LIMIT_LENGTH, LIMIT_OFFSET, LIMIT_OUTLINE, LIMIT_RADIUS, LIMIT_SCALE,
    LIMIT_THICKNESS, Layer, Outline, Preset, Rgba, Theme,
};
use crate::hotkey;
use crate::logo;
use crate::overlay::{self, Monitor};
use crate::render;
use crate::share;
use crate::theme::{self, Palette, heading};

pub const WINDOW_TITLE: &str = "reticle – Einstellungen";

/// Minimum time between two config writes while dragging a slider.
const SAVE_INTERVAL: Duration = Duration::from_millis(40);
/// A success toast hides itself after this long; errors stay until clicked.
const TOAST_TIME: Duration = Duration::from_secs(4);

// Sizes from the mock.
const MARGIN: f32 = 14.0;
const HEADER_H: f32 = 44.0;
const STAGE_H: f32 = 160.0;
const TABS_TOP: f32 = 12.0;
const TABS_H: f32 = 32.0;
const TAB_GAP: f32 = 22.0;
const CONTENT_TOP: f32 = 10.0;
/// The scroll bar floats in the right margin, this far from the window edge.
const SCROLLBAR_INSET: f32 = 5.0;
const GROUP_GAP: f32 = 8.0;
const HEAD_H: f32 = 32.0;
const ROW_H: f32 = 30.0;
const GAP: f32 = 10.0;
const LABEL_W: f32 = 72.0;
const VALUE_W: f32 = 20.0;
/// Wider value column for percentages ("100 %").
const PERCENT_W: f32 = 40.0;
/// List rows reach this far into the group padding.
const ITEM_BLEED: f32 = 6.0;
const ACT_W: f32 = 20.0;
const THUMB: f32 = 22.0;
const TILE_COLS: usize = 5;
const TILE_GAP: f32 = 6.0;
const FIELD_H: f32 = 28.0;
const SWITCH: Vec2 = Vec2::new(28.0, 16.0);
const TOAST_H: f32 = 32.0;

pub fn run() -> eframe::Result {
    let (config, load_error) = match config::load() {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e)),
    };
    let icon = logo::render(64, logo::ACCENT, true);
    let viewport = egui::ViewportBuilder::default()
        .with_title(WINDOW_TITLE)
        .with_inner_size([340.0, 600.0])
        .with_min_inner_size([320.0, 420.0])
        .with_icon(Arc::new(egui::IconData {
            rgba: render::to_rgba_straight(&icon),
            width: icon.width(),
            height: icon.height(),
        }));
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "reticle",
        options,
        Box::new(move |cc| {
            theme::setup_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, config.editor_theme);
            Ok(Box::new(Editor::new(config, load_error)))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Crosshair,
    Presets,
    Options,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Crosshair, Tab::Presets, Tab::Options];

    fn label(self) -> &'static str {
        match self {
            Tab::Crosshair => "Form",
            Tab::Presets => "Presets",
            Tab::Options => "Optionen",
        }
    }
}

/// Background of the preview stage.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backdrop {
    Stage,
    Grey,
    Light,
    Grass,
    Sky,
}

impl Backdrop {
    const ALL: [Backdrop; 5] = [Backdrop::Stage, Backdrop::Grey, Backdrop::Light, Backdrop::Grass, Backdrop::Sky];

    fn label(self) -> &'static str {
        match self {
            Backdrop::Stage => "Standard",
            Backdrop::Grey => "Grau",
            Backdrop::Light => "Hell",
            Backdrop::Grass => "Wiese",
            Backdrop::Sky => "Himmel",
        }
    }

    fn color(self, p: &Palette) -> Color32 {
        match self {
            Backdrop::Stage => p.stage,
            Backdrop::Grey => Color32::from_rgb(0x8C, 0x93, 0x9D),
            Backdrop::Light => Color32::from_rgb(0xF2, 0xF3, 0xF5),
            Backdrop::Grass => Color32::from_rgb(0x5F, 0x7F, 0x3A),
            Backdrop::Sky => Color32::from_rgb(0x8F, 0xB4, 0xD9),
        }
    }
}

struct Toast {
    text: String,
    error: bool,
    since: Instant,
}

/// Palette plus the read-only flag for a locked crosshair.
#[derive(Clone, Copy)]
struct Skin {
    p: Palette,
    locked: bool,
}

struct Editor {
    config: Config,
    /// Config as last written (or loaded); used to detect changes.
    saved: Config,
    tab: Tab,
    selected: usize,
    dirty_since: Option<Instant>,
    last_save: Instant,
    own_stamp: Option<SystemTime>,
    last_check: Instant,
    toast: Option<Toast>,
    /// The hotkey badge waits for the next key press.
    capturing_hotkey: bool,
    monitors: Vec<Monitor>,
    overlay_running: bool,
    autostart: bool,
    zoom: u32,
    backdrop: Backdrop,
    guides: bool,
    preview: Option<TextureHandle>,
    preview_size: u32,
    preview_for: Option<Crosshair>,
    presets: Vec<Preset>,
    builtin: Vec<Preset>,
    thumbs: Vec<TextureHandle>,
    preset_name: String,
    /// Own preset being renamed (index, text); the flag asks for focus on the first frame.
    rename: Option<(usize, String)>,
    rename_focus: bool,
    /// Own preset waiting for the second click on delete.
    confirm_delete: Option<usize>,
    share_text: String,
    applied_theme: Theme,
}

impl Editor {
    fn new(config: Config, load_error: Option<String>) -> Self {
        let toast = load_error.map(|e| Toast {
            text: format!("{e} Die nächste Änderung überschreibt die Datei."),
            error: true,
            since: Instant::now(),
        });
        let selected = config.crosshair.layers.len().saturating_sub(1);
        Self {
            capturing_hotkey: false,
            saved: config.clone(),
            applied_theme: config.editor_theme,
            config,
            tab: Tab::Crosshair,
            selected,
            dirty_since: None,
            last_save: Instant::now() - SAVE_INTERVAL,
            own_stamp: config_stamp(),
            last_check: Instant::now(),
            toast,
            monitors: overlay::monitors(),
            overlay_running: overlay_running(),
            autostart: autostart::is_enabled(),
            zoom: 5,
            backdrop: Backdrop::Stage,
            guides: false,
            preview: None,
            preview_size: 0,
            preview_for: None,
            presets: config::load_presets(),
            builtin: config::builtin_presets(),
            thumbs: Vec::new(),
            preset_name: String::new(),
            rename: None,
            rename_focus: false,
            confirm_delete: None,
            share_text: String::new(),
        }
    }

    fn palette(&self) -> Palette {
        theme::palette(self.config.editor_theme)
    }

    fn note(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast { text: text.into(), error: false, since: Instant::now() });
    }

    fn fail(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast { text: text.into(), error: true, since: Instant::now() });
    }

    /// Name of the locked preset the current crosshair equals; the Form tab is read-only then.
    fn locked_name(&self) -> Option<String> {
        config::locked_preset(&self.presets, &self.config.crosshair).map(|p| p.name.clone())
    }

    /// Selects the topmost layer.
    fn reset_selection(&mut self) {
        self.selected = self.config.crosshair.layers.len().saturating_sub(1);
    }

    // --- persistence ----------------------------------------------------------------------------

    /// Writes pending changes (rate-limited) and keeps an eye on the file and the overlay.
    fn housekeeping(&mut self, ctx: &egui::Context) {
        if self.config != self.saved && self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
        }
        if self.dirty_since.is_some() {
            if self.last_save.elapsed() >= SAVE_INTERVAL {
                self.save();
            } else {
                ctx.request_repaint_after(SAVE_INTERVAL);
            }
        }
        if self.last_check.elapsed() >= Duration::from_secs(1) {
            self.last_check = Instant::now();
            self.overlay_running = overlay_running();
            let stamp = config_stamp();
            if self.dirty_since.is_none() && stamp != self.own_stamp {
                // Changed outside the editor (text editor, tray menu).
                self.own_stamp = stamp;
                if let Ok(c) = config::load() {
                    self.saved = c.clone();
                    self.config = c;
                    let len = self.config.crosshair.layers.len();
                    if self.selected >= len {
                        self.reset_selection();
                    }
                }
            }
        }
        // No periodic repaint: an idle window draws nothing. The checks above run on the next
        // repaint, which any mouse movement or focus change triggers.
    }

    fn save(&mut self) {
        if let Err(e) = self.config.validate() {
            self.fail(e);
            self.dirty_since = None;
            self.saved = self.config.clone();
            return;
        }
        match config::save(&self.config) {
            Ok(()) => {
                self.saved = self.config.clone();
                self.own_stamp = config_stamp();
                if self.toast.as_ref().is_some_and(|t| t.error) {
                    self.toast = None;
                }
                notify_overlay();
            }
            Err(e) => self.fail(e),
        }
        self.last_save = Instant::now();
        self.dirty_since = None;
    }

    fn persist_presets(&mut self) {
        if let Err(e) = config::save_presets(&self.presets) {
            self.fail(e);
        }
    }

    fn refresh_preview(&mut self, ctx: &egui::Context) {
        if self.preview.is_some() && self.preview_for.as_ref() == Some(&self.config.crosshair) {
            return;
        }
        let crosshair = self.config.crosshair.clone();
        let pixmap = render::render(&crosshair);
        let image = ColorImage::from_rgba_premultiplied([pixmap.width() as usize, pixmap.height() as usize], pixmap.data());
        match &mut self.preview {
            Some(tex) => tex.set(image, TextureOptions::NEAREST),
            None => self.preview = Some(ctx.load_texture("preview", image, TextureOptions::NEAREST)),
        }
        self.preview_size = pixmap.width();
        self.preview_for = Some(crosshair);
    }

    fn refresh_thumbs(&mut self, ctx: &egui::Context) {
        if self.thumbs.len() == self.builtin.len() + self.presets.len() {
            return;
        }
        self.thumbs = self
            .builtin
            .iter()
            .chain(self.presets.iter())
            .enumerate()
            .map(|(i, p)| {
                let pm = render::render(&p.crosshair);
                let image = ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
                ctx.load_texture(format!("thumb-{i}"), image, TextureOptions::NEAREST)
            })
            .collect();
    }
}

impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.applied_theme != self.config.editor_theme {
            theme::apply(&ctx, self.config.editor_theme);
            self.applied_theme = self.config.editor_theme;
        }
        self.refresh_preview(&ctx);
        if self.tab == Tab::Presets {
            self.refresh_thumbs(&ctx);
        }
        let p = self.palette();

        egui::CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let full = ui.max_rect();
            self.header(ui);
            self.stage(ui);
            self.tabs_row(ui);
            let top = ui.cursor().top() + CONTENT_TOP;
            let area = Rect::from_min_max(
                Pos2::new(full.left() + MARGIN, top),
                Pos2::new(full.right() - SCROLLBAR_INSET, full.bottom() - MARGIN),
            );
            let width = full.width() - 2.0 * MARGIN;
            ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                egui::ScrollArea::vertical().id_salt(self.tab.label()).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.set_width(width);
                    match self.tab {
                        Tab::Crosshair => self.crosshair_tab(ui),
                        Tab::Presets => self.presets_tab(ui),
                        Tab::Options => self.options_tab(ui),
                    }
                });
            });
        });

        self.show_toast(&ctx);
        self.housekeeping(&ctx);
    }
}

// -------------------------------------------------------------------------------------------------
// Header, stage, tabs

impl Editor {
    /// Logo left; "Overlay" and the switch that starts or quits the background process right.
    fn header(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER_H), Sense::hover());
        let cy = rect.center().y;
        let painter = ui.painter().clone();
        let logo = FontId::new(18.0, heading());
        let r = painter.text(Pos2::new(rect.left() + MARGIN, cy), Align2::LEFT_CENTER, "r", logo.clone(), p.text);
        painter.text(Pos2::new(r.right(), cy), Align2::LEFT_CENTER, ".", logo, p.accent);

        let sw = Rect::from_min_size(Pos2::new(rect.right() - MARGIN - SWITCH.x, cy - SWITCH.y / 2.0), SWITCH);
        let response = switch(ui, &p, sw, self.overlay_running, false, ui.scope_id().with("overlay-switch"));
        painter.text(Pos2::new(sw.left() - GAP, cy), Align2::RIGHT_CENTER, "Overlay", small(), p.muted);
        let tip = if self.overlay_running {
            "Overlay läuft. Klick beendet es (wie „Beenden“ im Tray)."
        } else {
            "Overlay läuft nicht. Klick startet es."
        };
        if response.on_hover_text(tip).clicked() {
            if self.overlay_running {
                if let Some(hwnd) = control_window() {
                    // The control window destroys itself on WM_CLOSE, which ends the process.
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            } else if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
            self.overlay_running = !self.overlay_running;
            // Look again once the process had time to start or exit.
            self.last_check = Instant::now();
            ui.ctx().request_repaint_after(Duration::from_millis(1200));
        }
    }

    /// Preview with zoom slider in the top right corner.
    fn stage(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let (full, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), STAGE_H), Sense::hover());
        let rect = full.shrink2(Vec2::new(MARGIN, 0.0));
        let painter = ui.painter_at(rect);
        let ppp = ui.ctx().pixels_per_point();
        painter.rect_filled(rect, CornerRadius::same(10), self.backdrop.color(&p));

        // Snap the center to a physical pixel so one canvas pixel maps to exactly `zoom` screen pixels.
        let center = Pos2::new((rect.center().x * ppp).round() / ppp, (rect.center().y * ppp).round() / ppp);
        if let Some(tex) = &self.preview {
            let side = self.preview_size as f32 * self.zoom as f32 / ppp;
            painter.image(
                tex.id(),
                Rect::from_center_size(center, Vec2::splat(side)),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if self.guides {
            let guide = Stroke::new(1.0 / ppp, Color32::from_rgb(0xFF, 0x2D, 0xAA));
            painter.line_segment([Pos2::new(center.x, rect.top()), Pos2::new(center.x, rect.bottom())], guide);
            painter.line_segment([Pos2::new(rect.left(), center.y), Pos2::new(rect.right(), center.y)], guide);
        }

        // Zoom: 56 px track, 2 px line, 10 px knob, then the factor; 12 px from top and right.
        let slot = painter.layout_no_wrap("16×".into(), small(), p.muted).size().x;
        let cy = rect.top() + 12.0 + 6.0;
        painter.text(Pos2::new(rect.right() - 12.0, cy), Align2::RIGHT_CENTER, format!("{}×", self.zoom), small(), p.muted);
        let track = Rect::from_min_size(Pos2::new(rect.right() - 12.0 - slot - 8.0 - 56.0, cy - 1.0), Vec2::new(56.0, 2.0));
        let response =
            ui.interact(track.expand2(Vec2::new(5.0, 8.0)), ui.scope_id().with("zoom"), Sense::click_and_drag());
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
            self.zoom = (1.0 + t * 15.0).round() as u32;
        }
        let kx = track.left() + (self.zoom.clamp(1, 16) - 1) as f32 / 15.0 * track.width();
        painter.rect_filled(track, CornerRadius::same(1), p.line);
        painter.rect_filled(Rect::from_min_max(track.min, Pos2::new(kx, track.bottom())), CornerRadius::same(1), p.muted);
        if response.hovered() || response.dragged() {
            painter.circle_filled(Pos2::new(kx, cy), 7.0, p.hover);
        }
        painter.circle_filled(Pos2::new(kx, cy), 5.0, p.text);
        response.on_hover_text("Zoom (1× = Originalgröße)");
    }

    /// Text tabs with an accent underline on the active one, line below the row.
    fn tabs_row(&mut self, ui: &mut Ui) {
        let p = self.palette();
        ui.add_space(TABS_TOP);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TABS_H), Sense::hover());
        let painter = ui.painter().clone();
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(row.left(), row.bottom() - 1.0), row.right_bottom()),
            CornerRadius::ZERO,
            p.line,
        );
        let mut x = row.left() + MARGIN;
        for tab in Tab::ALL {
            let active = tab == self.tab;
            let font = if active { semi(12.0) } else { body() };
            let galley = painter.layout_no_wrap(tab.label().into(), font, Color32::PLACEHOLDER);
            let width = galley.size().x;
            let hit = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(width, TABS_H));
            let response = ui.interact(hit.expand2(Vec2::new(TAB_GAP / 2.0, 0.0)), ui.scope_id().with(("tab", tab.label())), Sense::click());
            let color = if active || response.hovered() { p.text } else { p.muted };
            painter.galley(Pos2::new(x, row.center().y - galley.size().y / 2.0), galley, color);
            if active {
                let line = Rect::from_min_max(Pos2::new(x, row.bottom() - 1.0), Pos2::new(x + width, row.bottom() + 1.0));
                painter.rect_filled(line, CornerRadius::same(1), p.accent);
            }
            if response.clicked() {
                self.tab = tab;
                self.capturing_hotkey = false;
            }
            x += width + TAB_GAP;
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else { return };
        if !toast.error {
            let age = toast.since.elapsed();
            if age >= TOAST_TIME {
                self.toast = None;
                return;
            }
            ctx.request_repaint_after(TOAST_TIME - age);
        }
        let p = self.palette();
        let (text, error) = (toast.text.clone(), toast.error);
        let screen = ctx.content_rect();
        let rect = Rect::from_min_max(
            Pos2::new(screen.left() + MARGIN, screen.bottom() - MARGIN - TOAST_H),
            Pos2::new(screen.right() - MARGIN, screen.bottom() - MARGIN),
        );
        let clicked = egui::Area::new(Id::unique("toast"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let (r, response) = ui.allocate_exact_size(rect.size(), Sense::click());
                let painter = ui.painter();
                painter.rect_filled(r, CornerRadius::same(8), p.hover);
                let (icon, color) = if error { (theme::I_WARN, p.danger) } else { (theme::I_CHECK, p.accent) };
                let cy = r.center().y;
                let icon_rect = painter.text(Pos2::new(r.left() + 12.0, cy), Align2::LEFT_CENTER, icon, FontId::proportional(10.0), color);
                let x = icon_rect.right() + 8.0;
                let galley = fit_text(ui, &text, small(), p.text, r.right() - 12.0 - x);
                painter.galley(Pos2::new(x, cy - galley.size().y / 2.0), galley, p.text);
                response.on_hover_text(format!("{text}\n(Klick schließt)")).clicked()
            })
            .inner;
        if clicked {
            self.toast = None;
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Form tab

#[derive(Clone, Copy)]
enum LayerAction {
    Select,
    ToggleVisible,
    Up,
    Down,
    Delete,
}

/// Entries of the "+ Ebene" menu: icon, label. Index = argument of `new_layer`.
const NEW_LAYERS: [(&str, &str); 5] = [
    (theme::I_PLUS, "Kreuz"),
    (theme::I_DOT, "Punkt"),
    (theme::I_RING, "Kreis"),
    (theme::I_CHEVRON, "Chevron"),
    (theme::I_IMAGE, "Bild (PNG/SVG)"),
];

fn new_layer(kind: usize) -> Layer {
    match kind {
        0 => Layer::Cross(CrossLayer::default()),
        1 => Layer::Dot(DotLayer::default()),
        2 => Layer::Circle(CircleLayer::default()),
        3 => Layer::Chevron(ChevronLayer::default()),
        _ => Layer::Image(ImageLayer::default()),
    }
}

impl Editor {
    fn crosshair_tab(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let locked = self.locked_name();
        let s = Skin { p, locked: locked.is_some() };
        let head = if s.locked { Head::Lock("Gesperrt") } else { Head::Link(theme::I_PLUS, "Ebene") };
        let mut add = None;
        let action = group(ui, &p, theme::I_LAYERS, "Ebenen", head, |ui, link| {
            if let Some(link) = link {
                Popup::menu(link).show(|ui| {
                    for (i, (icon, label)) in NEW_LAYERS.iter().enumerate() {
                        if ui.button(format!("{icon}   {label}")).clicked() {
                            add = Some(i);
                        }
                    }
                });
            }
            self.layer_list(ui, s)
        });
        if let Some(kind) = add
            && !s.locked
        {
            self.add_layer(kind);
        }
        if let Some((i, a)) = action {
            self.layer_action(i, a);
        }
        ui.add_space(GROUP_GAP);
        self.properties(ui, s, locked.as_deref());
    }

    /// Rows of the layer group, topmost layer first.
    fn layer_list(&self, ui: &mut Ui, s: Skin) -> Option<(usize, LayerAction)> {
        let p = s.p;
        let layers = &self.config.crosshair.layers;
        if layers.is_empty() {
            let r = row(ui);
            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, "Keine Ebene. Füge oben eine hinzu.", small(), p.muted);
            return None;
        }
        let count = layers.len();
        let mut action = None;
        for i in (0..count).rev() {
            let layer = &layers[i];
            let selected = i == self.selected;
            let r = row(ui);
            let item = r.expand2(Vec2::new(ITEM_BLEED, 0.0));
            let cy = r.center().y;
            let with_actions = selected && !s.locked;
            let acts = if with_actions { 4 } else { 0 };
            let click = Rect::from_min_max(item.min, Pos2::new(r.right() - slots_width(acts), item.bottom()));
            let response = ui.interact(click, ui.scope_id().with(("layer", i)), Sense::click());
            let painter = ui.painter().clone();
            if selected {
                painter.rect_filled(item, CornerRadius::same(6), p.accent_bg);
            } else if ui.rect_contains_pointer(item) {
                painter.rect_filled(item, CornerRadius::same(6), p.hover);
            }
            let visible = layer.visible();
            let (icon_color, name_color) = match (selected, visible) {
                (true, _) => (p.accent, p.accent),
                (false, true) => (p.muted, p.text),
                (false, false) => (p.muted, p.muted),
            };
            painter.text(Pos2::new(r.left() + 7.0, cy), Align2::CENTER_CENTER, kind_icon(layer), FontId::proportional(10.0), icon_color);
            let name_x = r.left() + 14.0 + GAP;
            if with_actions {
                let galley = fit_text(ui, &layer_label(layer), body(), name_color, r.right() - slots_width(acts) - GAP - name_x);
                painter.galley(Pos2::new(name_x, cy - galley.size().y / 2.0), galley, name_color);
                let base = ui.scope_id();
                let id = |what: &str| base.with(("layer-act", what, i));
                let (eye, tip) = if visible { (theme::I_EYE, "Ausblenden") } else { (theme::I_EYE_SLASH, "Einblenden") };
                if act(ui, &p, slot(r, acts, 0), id("eye"), eye, p.muted, tip).clicked() {
                    action = Some((i, LayerAction::ToggleVisible));
                }
                if i + 1 < count && act(ui, &p, slot(r, acts, 1), id("up"), theme::I_UP, p.muted, "Nach oben").clicked() {
                    action = Some((i, LayerAction::Up));
                }
                if i > 0 && act(ui, &p, slot(r, acts, 2), id("down"), theme::I_DOWN, p.muted, "Nach unten").clicked() {
                    action = Some((i, LayerAction::Down));
                }
                if act(ui, &p, slot(r, acts, 3), id("trash"), theme::I_TRASH, p.muted, "Löschen").clicked() {
                    action = Some((i, LayerAction::Delete));
                }
            } else {
                let meta = painter.text(Pos2::new(r.right(), cy), Align2::RIGHT_CENTER, layer_meta(layer), small(), p.muted);
                let galley = fit_text(ui, &layer_label(layer), body(), name_color, meta.left() - GAP - name_x);
                painter.galley(Pos2::new(name_x, cy - galley.size().y / 2.0), galley, name_color);
            }
            if action.is_none() && response.clicked() {
                action = Some((i, LayerAction::Select));
            }
        }
        action
    }

    fn add_layer(&mut self, kind: usize) {
        let mut layer = new_layer(kind);
        if let (Some(color), Some(current)) = (layer_color_mut(&mut layer), self.current_color()) {
            *color = current;
        }
        let is_image = matches!(layer, Layer::Image(_));
        self.config.crosshair.layers.push(layer);
        self.reset_selection();
        if is_image {
            self.pick_image();
        }
    }

    /// Color of the selected layer, reused for new layers.
    fn current_color(&self) -> Option<String> {
        self.config.crosshair.layers.get(self.selected).and_then(|l| l.color()).map(str::to_string)
    }

    fn layer_action(&mut self, i: usize, action: LayerAction) {
        let mut selected = self.selected;
        let layers = &mut self.config.crosshair.layers;
        match action {
            LayerAction::Select => selected = i,
            LayerAction::ToggleVisible => {
                let v = layers[i].visible_mut();
                *v = !*v;
            }
            LayerAction::Up => {
                layers.swap(i, i + 1);
                selected = i + 1;
            }
            LayerAction::Down => {
                layers.swap(i, i - 1);
                selected = i - 1;
            }
            LayerAction::Delete => {
                layers.remove(i);
                if selected >= layers.len() {
                    selected = layers.len().saturating_sub(1);
                } else if selected > i {
                    selected -= 1;
                }
            }
        }
        self.selected = selected;
    }

    /// Group with the selected layer's settings. While locked it is drawn muted and nothing reacts;
    /// the rows work on a copy that is only written back when unlocked.
    fn properties(&mut self, ui: &mut Ui, s: Skin, locked: Option<&str>) {
        let selected = self.selected;
        let Some(layer) = self.config.crosshair.layers.get(selected) else { return };
        let (icon, title) = (kind_icon(layer), layer.kind_name());
        let mut layer = layer.clone();
        let head = match locked {
            Some(name) => Head::Lock(name),
            None => Head::Plain,
        };
        let mut pick_image = false;
        let mut to_all = false;
        let several = self.config.crosshair.layers.len() > 1;
        group(ui, &s.p, icon, title, head, |ui, _| {
            layer_rows(ui, s, &mut layer, &mut pick_image, several.then_some(&mut to_all))
        });
        if s.locked {
            return;
        }
        if let Some(slot) = self.config.crosshair.layers.get_mut(selected)
            && *slot != layer
        {
            *slot = layer;
        }
        if to_all && let Some(color) = self.config.crosshair.layers.get_mut(selected).and_then(layer_color_mut).cloned() {
            apply_color_to_all(&mut self.config.crosshair.layers, &color);
            self.note("Farbe auf alle Ebenen übertragen");
        }
        if pick_image {
            self.pick_image();
        }
    }

    fn pick_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Bild für das Crosshair wählen")
            .add_filter("Bilder (PNG, SVG)", &["png", "svg"])
            .pick_file()
        else {
            return;
        };
        let selected = self.selected;
        match import_image(&path) {
            Ok(name) => {
                if let Some(Layer::Image(l)) = self.config.crosshair.layers.get_mut(selected) {
                    l.file = name;
                }
            }
            Err(e) => self.fail(e),
        }
    }
}

/// `to_all` is `Some` when there are several layers: the colour row then offers "auf alle".
fn layer_rows(ui: &mut Ui, s: Skin, layer: &mut Layer, pick_image: &mut bool, to_all: Option<&mut bool>) {
    let p = s.p;
    match layer {
        Layer::Cross(l) => {
            color_row(ui, s, "Farbe", &mut l.color, to_all);
            match &mut l.vertical_length {
                None => int_row(ui, s, "Länge", &mut l.length, 0..=40, LIMIT_LENGTH),
                Some(vertical) => {
                    int_row(ui, s, "Waagrecht", &mut l.length, 0..=40, LIMIT_LENGTH);
                    int_row(ui, s, "Senkrecht", vertical, 0..=40, LIMIT_LENGTH);
                }
            }
            int_row(ui, s, "Dicke", &mut l.thickness, 1..=10, LIMIT_THICKNESS);
            signed_row(ui, s, "Abstand", &mut l.gap, -10..=30, LIMIT_GAP);
            let mut split = l.vertical_length.is_some();
            let label = switch_row(ui, s, "Längen getrennt", &mut split, None);
            hover_tip(ui, label, "Waagerechte und senkrechte Arme verschieden lang");
            if split != l.vertical_length.is_some() {
                l.vertical_length = split.then_some(l.length);
            }
            let label = switch_row(ui, s, "T-Form", &mut l.t_style, None);
            hover_tip(ui, label, "Oberer Arm aus");
            outline_rows(ui, s, &mut l.outline);
        }
        Layer::Dot(l) => {
            color_row(ui, s, "Farbe", &mut l.color, to_all);
            int_row(ui, s, "Größe", &mut l.size, 1..=16, LIMIT_DOT);
            outline_rows(ui, s, &mut l.outline);
        }
        Layer::Circle(l) => {
            color_row(ui, s, "Farbe", &mut l.color, to_all);
            int_row(ui, s, "Radius", &mut l.radius, 1..=60, LIMIT_RADIUS);
            int_row(ui, s, "Dicke", &mut l.thickness, 1..=8, LIMIT_THICKNESS);
            outline_rows(ui, s, &mut l.outline);
        }
        Layer::Chevron(l) => {
            color_row(ui, s, "Farbe", &mut l.color, to_all);
            int_row(ui, s, "Größe", &mut l.size, 2..=40, LIMIT_CHEVRON);
            int_row(ui, s, "Dicke", &mut l.thickness, 1..=8, (1, 16));
            int_row(ui, s, "Winkel", &mut l.angle, 20..=160, LIMIT_ANGLE);
            signed_row(ui, s, "Abstand", &mut l.gap, -20..=30, LIMIT_GAP);
            outline_rows(ui, s, &mut l.outline);
        }
        Layer::Image(l) => {
            // Datei: name, then the folder icon at the right edge.
            let r = row(ui);
            let cy = r.center().y;
            row_label(ui, r, "Datei", &p);
            let folder = Rect::from_min_max(Pos2::new(r.right() - ACT_W, r.top()), r.max);
            if s.locked {
                ui.painter().text(folder.center(), Align2::CENTER_CENTER, theme::I_FOLDER, FontId::proportional(10.0), p.muted);
            } else if act(ui, &p, folder, ui.scope_id().with("pick-image"), theme::I_FOLDER, p.muted, "Bild wählen").clicked() {
                *pick_image = true;
            }
            let name = if l.file.is_empty() { "keine".to_string() } else { short_name(&l.file) };
            let right = folder.left() - GAP;
            let galley = fit_text(ui, &name, body(), p.muted, right - (r.left() + LABEL_W + GAP));
            ui.painter().galley(Pos2::new(right - galley.size().x, cy - galley.size().y / 2.0), galley, p.muted);
            if !l.file.is_empty() && !render::image_ok(&l.file) {
                let r = row(ui);
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, "Bild nicht lesbar (PNG/SVG)", small(), p.danger);
            }
            let percent = |v: f64| format!("{:.0} %", v * 100.0);
            let parse = |t: &str| t.trim().trim_end_matches('%').trim().replace(',', ".").parse::<f64>().ok().map(|v| v / 100.0);
            let (min, max) = (LIMIT_SCALE.0 as f64, 4.0);
            if let Some(v) = slider_row(ui, s, "Größe", l.scale as f64, (min, max), true, PERCENT_W, &percent, &parse) {
                l.scale = (v as f32).clamp(LIMIT_SCALE.0, LIMIT_SCALE.1);
            }
            if let Some(v) = slider_row(ui, s, "Deckkraft", l.opacity as f64, (0.0, 1.0), false, PERCENT_W, &percent, &parse) {
                l.opacity = (v as f32).clamp(0.0, 1.0);
            }
        }
    }
}

fn outline_rows(ui: &mut Ui, s: Skin, outline: &mut Outline) {
    let note = format!("{} px", outline.thickness);
    switch_row(ui, s, "Umriss", &mut outline.enabled, Some(&note));
    if outline.enabled {
        int_row(ui, s, "Umrissbreite", &mut outline.thickness, 1..=4, LIMIT_OUTLINE);
        color_row(ui, s, "Umrissfarbe", &mut outline.color, None);
    }
}

// -------------------------------------------------------------------------------------------------
// Presets tab

#[derive(Clone, Copy)]
enum PresetAction {
    Apply,
    Copy,
    ToggleLock,
    Overwrite,
    Rename,
    Delete,
}

impl Editor {
    fn presets_tab(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let mut apply: Option<Crosshair> = None;
        group(ui, &p, theme::I_BOOKMARK, "Meine Crosshairs", Head::Plain, |ui, _| self.own_presets(ui, &mut apply));
        ui.add_space(GROUP_GAP);
        group(ui, &p, theme::I_GRID, "Vorlagen", Head::Plain, |ui, _| {
            if let Some(c) = self.template_tiles(ui) {
                apply = Some(c);
            }
        });
        ui.add_space(GROUP_GAP);
        group(ui, &p, theme::I_SHARE, "Teilen", Head::Plain, |ui, _| self.share_rows(ui));
        if let Some(crosshair) = apply {
            self.config.crosshair = crosshair;
            self.reset_selection();
        }
    }

    fn own_presets(&mut self, ui: &mut Ui, apply: &mut Option<Crosshair>) {
        let p = self.palette();
        // Name field + "Speichern".
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), FIELD_H), Sense::hover());
        ui.add_space(4.0);
        let name = self.preset_name.trim().to_string();
        let save = button(ui, &p, r.right(), r.center().y, "Speichern", true, !name.is_empty(), ui.scope_id().with("save-preset"));
        let field = Rect::from_min_max(r.min, Pos2::new(save.rect.left() - 8.0, r.bottom()));
        let edit = text_field(ui, &p, field, &mut self.preset_name, "Name …");
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (save.clicked() || enter) && !name.is_empty() {
            self.save_preset(name);
        }

        if self.presets.is_empty() {
            let r = row(ui);
            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, "Noch nichts gespeichert. Gib oben einen Namen ein.", small(), p.muted);
            return;
        }
        let current = self.config.crosshair.clone();
        let builtin = self.builtin.len();
        let mut action: Option<(usize, PresetAction)> = None;
        let mut commit_rename = false;
        let mut cancel_rename = false;
        let mut trash_clicked = false;
        const ACTS: usize = 5;
        for i in 0..self.presets.len() {
            let preset = &self.presets[i];
            let active = preset.crosshair == current;
            let r = row(ui);
            let item = r.expand2(Vec2::new(ITEM_BLEED, 0.0));
            let cy = r.center().y;
            let hovered = ui.rect_contains_pointer(item);
            if active {
                ui.painter().rect_filled(item, CornerRadius::same(6), p.accent_bg);
            } else if hovered {
                ui.painter().rect_filled(item, CornerRadius::same(6), p.hover);
            }
            let thumb = Rect::from_min_size(Pos2::new(r.left(), cy - THUMB / 2.0), Vec2::splat(THUMB));
            if has_image(&preset.crosshair) {
                // A picture does not read at 22 px: show what it is instead.
                ui.painter().rect_filled(thumb, CornerRadius::same(5), p.stage);
                let color = if active { p.accent } else { p.muted };
                ui.painter().text(thumb.center(), Align2::CENTER_CENTER, theme::I_IMAGE, FontId::proportional(10.0), color);
            } else if let Some(tex) = self.thumbs.get(builtin + i) {
                small_thumb(ui.painter(), &p, tex, thumb);
            }
            let name_rect = Rect::from_min_max(
                Pos2::new(thumb.right() + GAP, r.top()),
                Pos2::new(r.right() - slots_width(ACTS) - GAP, r.bottom()),
            );
            let renaming = self.rename.as_ref().is_some_and(|(idx, _)| *idx == i);
            if renaming {
                let focus = std::mem::take(&mut self.rename_focus);
                if let Some((_, text)) = self.rename.as_mut() {
                    let mut child =
                        ui.new_child(UiBuilder::new().max_rect(name_rect).layout(Layout::left_to_right(Align::Center)));
                    let edit = child.add(egui::TextEdit::singleline(text).desired_width(name_rect.width()));
                    if focus {
                        edit.request_focus();
                    }
                    if edit.lost_focus() {
                        if child.input(|inp| inp.key_pressed(egui::Key::Escape)) {
                            cancel_rename = true;
                        } else {
                            commit_rename = true;
                        }
                    }
                }
            } else {
                // Thumbnail and name apply the crosshair; the icons keep their own area.
                let click = Rect::from_min_max(item.min, Pos2::new(name_rect.right(), item.bottom()));
                let response = ui.interact(click, ui.scope_id().with(("own-preset", i)), Sense::click());
                let color = if active { p.accent } else { p.text };
                let galley = fit_text(ui, &preset.name, body(), color, name_rect.width());
                ui.painter().galley(Pos2::new(name_rect.left(), cy - galley.size().y / 2.0), galley, color);
                if response.on_hover_text(&preset.name).clicked() {
                    action = Some((i, PresetAction::Apply));
                }
            }
            // Fixed icon columns: copy and lock always, the rest on the hovered or active row.
            let base = ui.scope_id();
            let id = |what: &str| base.with(("preset-act", what, i));
            let locked = preset.locked;
            if act(ui, &p, slot(r, ACTS, 0), id("copy"), theme::I_COPY, p.muted, "Code kopieren").clicked() {
                action = Some((i, PresetAction::Copy));
            }
            let (lock_color, lock_tip) = if locked {
                (p.accent, "Gesperrt: kann nicht überschrieben oder gelöscht werden. Klick entsperrt.")
            } else {
                (p.muted, "Sperren: schützt vor Überschreiben und Löschen")
            };
            if act(ui, &p, slot(r, ACTS, 1), id("lock"), if locked { theme::I_LOCK } else { theme::I_UNLOCK }, lock_color, lock_tip).clicked() {
                action = Some((i, PresetAction::ToggleLock));
            }
            if hovered || active {
                // Overwriting the active one would change nothing.
                if !locked
                    && !active
                    && act(ui, &p, slot(r, ACTS, 2), id("save"), theme::I_SAVE, p.muted, "Mit aktuellem Crosshair überschreiben")
                        .clicked()
                {
                    action = Some((i, PresetAction::Overwrite));
                }
                if act(ui, &p, slot(r, ACTS, 3), id("rename"), theme::I_PEN, p.muted, "Umbenennen").clicked() {
                    action = Some((i, PresetAction::Rename));
                }
                if !locked {
                    let confirming = self.confirm_delete == Some(i);
                    let (icon, color, tip) = if confirming {
                        (theme::I_CHECK, p.danger, "Wirklich löschen?")
                    } else {
                        (theme::I_TRASH, p.muted, "Löschen")
                    };
                    if act(ui, &p, slot(r, ACTS, 4), id("trash"), icon, color, tip).clicked() {
                        trash_clicked = true;
                        if confirming {
                            action = Some((i, PresetAction::Delete));
                        } else {
                            self.confirm_delete = Some(i);
                        }
                    }
                }
            }
        }
        if !trash_clicked && ui.input(|i| i.pointer.primary_clicked()) {
            self.confirm_delete = None;
        }

        if cancel_rename {
            self.rename = None;
        } else if commit_rename && let Some((i, text)) = self.rename.take() {
            let name = text.trim().to_string();
            if name.is_empty() {
                self.fail("Der Name darf nicht leer sein.");
            } else if self.presets.iter().enumerate().any(|(j, p)| j != i && p.name == name) {
                self.fail(format!("„{name}“ gibt es schon."));
            } else if self.presets.get(i).is_some_and(|p| p.name != name) {
                self.presets[i].name = name;
                self.persist_presets();
            }
        }
        let Some((i, action)) = action else { return };
        let Some(preset) = self.presets.get(i).cloned() else { return };
        match action {
            PresetAction::Apply => *apply = Some(preset.crosshair),
            PresetAction::Copy => {
                let (code, dropped) = share::encode(&preset.crosshair);
                ui.ctx().copy_text(code);
                let note = if dropped { " Bild-Ebenen bleiben auf deinem PC." } else { "" };
                self.note(format!("Code von „{}“ kopiert.{note}", preset.name));
            }
            PresetAction::ToggleLock => {
                self.presets[i].locked = !preset.locked;
                self.persist_presets();
                let state = if preset.locked { "entsperrt" } else { "gesperrt" };
                self.note(format!("„{}“ {state}.", preset.name));
            }
            PresetAction::Overwrite if !preset.locked => {
                self.presets[i].crosshair = current;
                self.persist_presets();
                self.thumbs.clear();
                self.note(format!("„{}“ überschrieben.", preset.name));
            }
            PresetAction::Rename => {
                self.rename = Some((i, preset.name));
                self.rename_focus = true;
                self.confirm_delete = None;
            }
            PresetAction::Delete if !preset.locked => {
                self.presets.remove(i);
                self.confirm_delete = None;
                self.rename = None;
                self.persist_presets();
                self.thumbs.clear();
            }
            PresetAction::Overwrite | PresetAction::Delete => {}
        }
    }

    /// Saves the current crosshair under `name`; a preset with that name is overwritten unless locked.
    fn save_preset(&mut self, name: String) {
        let crosshair = self.config.crosshair.clone();
        match self.presets.iter().position(|p| p.name == name) {
            Some(i) if self.presets[i].locked => {
                self.fail(format!("„{name}“ ist gesperrt und wird nicht überschrieben."));
                return;
            }
            Some(i) => {
                self.presets[i].crosshair = crosshair;
                self.note(format!("„{name}“ überschrieben."));
            }
            None => {
                self.presets.push(Preset { name: name.clone(), crosshair, locked: false });
                self.note(format!("„{name}“ gespeichert."));
            }
        }
        self.persist_presets();
        self.thumbs.clear();
        self.preset_name.clear();
    }

    /// Built-in presets as a grid of square tiles.
    fn template_tiles(&self, ui: &mut Ui) -> Option<Crosshair> {
        let p = self.palette();
        let ppp = ui.ctx().pixels_per_point();
        let width = ui.available_width();
        let side = (width - TILE_GAP * (TILE_COLS - 1) as f32) / TILE_COLS as f32;
        let rows = self.builtin.len().div_ceil(TILE_COLS).max(1);
        let height = rows as f32 * side + (rows - 1) as f32 * TILE_GAP;
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let mut picked = None;
        for (i, preset) in self.builtin.iter().enumerate() {
            let (col, line) = ((i % TILE_COLS) as f32, (i / TILE_COLS) as f32);
            let tile = Rect::from_min_size(area.min + Vec2::new(col * (side + TILE_GAP), line * (side + TILE_GAP)), Vec2::splat(side));
            let response = ui.interact(tile, ui.scope_id().with(("tile", i)), Sense::click()).on_hover_text(&preset.name);
            let painter = ui.painter();
            painter.rect_filled(tile, CornerRadius::same(8), if response.hovered() { p.hover } else { p.stage });
            if let Some(tex) = self.thumbs.get(i) {
                // Integer zoom when it fits, otherwise scaled down.
                let px = tex.size()[0] as f32;
                let room = (side - 8.0) * ppp;
                let scale = if px * 2.0 <= room { (room / px).floor().min(3.0) } else { (room / px).min(1.0) };
                let center = Pos2::new((tile.center().x * ppp).round() / ppp, (tile.center().y * ppp).round() / ppp);
                painter.image(
                    tex.id(),
                    Rect::from_center_size(center, Vec2::splat(px * scale / ppp)),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            if response.clicked() {
                picked = Some(preset.crosshair.clone());
            }
        }
        picked
    }

    fn share_rows(&mut self, ui: &mut Ui) {
        let p = self.palette();
        // Code: copy and paste.
        let r = row(ui);
        let cy = r.center().y;
        row_label(ui, r, "Code", &p);
        let paste = button(ui, &p, r.right(), cy, "Einfügen", false, true, ui.scope_id().with("paste"))
            .on_hover_text("Code aus der Zwischenablage übernehmen: reticle, CS2 oder Valorant");
        let copy = button(ui, &p, paste.rect.left() - 8.0, cy, "Kopieren", false, true, ui.scope_id().with("copy"))
            .on_hover_text("Code des aktuellen Crosshairs für Discord & Co.");
        if copy.clicked() {
            let (code, dropped) = share::encode(&self.config.crosshair);
            ui.ctx().copy_text(code);
            let note = if dropped { " Bild-Ebenen bleiben auf deinem PC." } else { "" };
            self.note(format!("Code kopiert.{note}"));
        }
        if paste.clicked() {
            match clipboard::read_text().filter(|t| !t.trim().is_empty()) {
                Some(text) => {
                    self.share_text = text.trim().to_string();
                    self.import_code();
                }
                None => self.fail("In der Zwischenablage ist kein Text."),
            }
        }

        // Typed or pasted code.
        let r = row(ui);
        let enabled = !self.share_text.trim().is_empty();
        let take = button(ui, &p, r.right(), r.center().y, "Übernehmen", false, enabled, ui.scope_id().with("take"));
        let field = Rect::from_min_max(
            Pos2::new(r.left(), r.center().y - FIELD_H / 2.0),
            Pos2::new(take.rect.left() - 8.0, r.center().y + FIELD_H / 2.0),
        );
        let edit = text_field(ui, &p, field, &mut self.share_text, "Code eintippen oder Strg+V");
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (take.clicked() || enter) && !self.share_text.trim().is_empty() {
            self.import_code();
        }

        // Image export.
        let r = row(ui);
        row_label(ui, r, "Bild", &p);
        if button(ui, &p, r.right(), r.center().y, "Als PNG speichern", false, true, ui.scope_id().with("png"))
            .on_hover_text("Crosshair als Bild speichern")
            .clicked()
        {
            self.export_png();
        }
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new("CS-Codes werden auf deine Bildhöhe umgerechnet, Valorant bleibt pixelgenau.")
                    .size(11.0)
                    .color(p.muted),
            )
            .wrap(),
        );
    }

    /// Height of the monitor the overlay uses; game codes are scaled to it.
    fn screen_height(&self) -> u32 {
        overlay::pick_monitor(self.config.monitor).map_or(1080, |m| (m.rect.bottom - m.rect.top).max(240) as u32)
    }

    fn import_code(&mut self) {
        let height = self.screen_height();
        match share::decode(&self.share_text, height) {
            Ok((crosshair, source)) => {
                self.config.crosshair = crosshair;
                self.reset_selection();
                self.share_text.clear();
                // Only Counter-Strike codes are scaled; Valorant sizes are screen pixels already.
                let scaled =
                    if source == share::Source::CounterStrike { format!(", für {height} px Bildhöhe") } else { String::new() };
                self.note(format!("{}-Crosshair übernommen{scaled}.", source.label()));
            }
            Err(e) => self.fail(e),
        }
    }

    fn export_png(&mut self) {
        // Named after the saved crosshair it equals, if any.
        let name = self.presets.iter().find(|p| p.crosshair == self.config.crosshair).map_or("", |p| p.name.as_str());
        let Some(path) = rfd::FileDialog::new()
            .set_title("Crosshair als PNG speichern")
            .set_file_name(format!("{}.png", file_stem(name)))
            .add_filter("PNG", &["png"])
            .save_file()
        else {
            return;
        };
        match render::render(&self.config.crosshair).save_png(&path) {
            Ok(()) => self.note(format!("Gespeichert: {}", short_name(&path.to_string_lossy()))),
            Err(e) => self.fail(format!("PNG konnte nicht gespeichert werden: {e}")),
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Options tab

impl Editor {
    fn options_tab(&mut self, ui: &mut Ui) {
        let p = self.palette();
        let s = Skin { p, locked: false };
        group(ui, &p, theme::I_KEYBOARD, "Steuerung", Head::Plain, |ui, _| self.control_rows(ui, s));
        ui.add_space(GROUP_GAP);
        let shifted = self.config.offset_x != 0 || self.config.offset_y != 0;
        let head = if shifted { Head::Link(theme::I_CROSSHAIRS, "Zur Mitte") } else { Head::Plain };
        let center = group(ui, &p, theme::I_DESKTOP, "Anzeige", head, |ui, link| {
            self.display_rows(ui, s);
            link.is_some_and(Response::clicked)
        });
        if center {
            self.config.offset_x = 0;
            self.config.offset_y = 0;
        }
        ui.add_space(GROUP_GAP);
        let version = format!("v{}", env!("CARGO_PKG_VERSION"));
        group(ui, &p, theme::I_GEAR, "System", Head::Note(&version), |ui, _| self.system_rows(ui, s));
    }

    fn control_rows(&mut self, ui: &mut Ui, s: Skin) {
        let p = s.p;
        // Ein/Aus-Taste: key badge (click, then press the new key) and switch.
        let r = row(ui);
        let cy = r.center().y;
        row_label(ui, r, "Ein/Aus-Taste", &p);
        let sw = Rect::from_min_size(Pos2::new(r.right() - SWITCH.x, cy - SWITCH.y / 2.0), SWITCH);
        let enabled = self.config.hotkey_enabled;
        if switch(ui, &p, sw, enabled, false, ui.scope_id().with("hotkey-switch"))
            .on_hover_text("Ein- und Ausblenden per Taste an oder aus")
            .clicked()
        {
            self.config.hotkey_enabled = !enabled;
            self.capturing_hotkey = false;
        }
        let key = self.config.toggle_hotkey.trim();
        let text = match (self.capturing_hotkey, key.is_empty()) {
            (true, _) => "Taste …".to_string(),
            (false, true) => "keine".to_string(),
            (false, false) => key.to_string(),
        };
        let galley = ui.painter().layout_no_wrap(text, semi(11.0), Color32::PLACEHOLDER);
        let width = (galley.size().x + 14.0).max(28.0);
        let badge = Rect::from_min_size(Pos2::new(sw.left() - GAP - width, cy - 11.0), Vec2::new(width, 22.0));
        let sense = if self.config.hotkey_enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(badge, ui.scope_id().with("hotkey-badge"), sense);
        let (fill, color) = if self.capturing_hotkey {
            (p.accent_bg, p.accent)
        } else if !self.config.hotkey_enabled {
            (p.hover, p.muted)
        } else if response.hovered() {
            (p.line, p.text)
        } else {
            (p.hover, p.text)
        };
        ui.painter().rect_filled(badge, CornerRadius::same(5), fill);
        ui.painter().galley(badge.center() - galley.size() / 2.0, galley, color);
        let tip = if self.config.hotkey_enabled { "Klicken, dann die neue Taste drücken" } else { "Ein/Aus per Taste ist abgeschaltet" };
        if response.on_hover_text(tip).clicked() {
            self.capturing_hotkey = !self.capturing_hotkey;
        }
        if self.capturing_hotkey {
            match capture_hotkey(ui) {
                Some(Ok(key)) => {
                    self.config.toggle_hotkey = key;
                    self.capturing_hotkey = false;
                }
                Some(Err(e)) => self.fail(format!("Diese Taste geht nicht: {e}")),
                None if ui.input(|i| i.key_pressed(egui::Key::Escape)) => self.capturing_hotkey = false,
                None => {}
            }
            ui.add(
                egui::Label::new(
                    RichText::new("F-Tasten, Buchstaben, Zahlen, Einfg/Pos1/Bild; Esc bricht ab").size(11.0).color(p.muted),
                )
                .wrap(),
            );
            ui.add_space(4.0);
        }

        // Beim Zielen: segmented Zeigen / Halten / Klick.
        let r = row(ui);
        let label = row_label(ui, r, "Beim Zielen", &p);
        hover_tip(ui, label, "Zielen = rechte Maustaste");
        let labels = AimMode::ALL.map(AimMode::label);
        let tips = AimMode::ALL.map(AimMode::hint);
        let active = AimMode::ALL.iter().position(|m| *m == self.config.aim).unwrap_or(0);
        if let Some(i) = choice(ui, &p, r.right(), r.center().y, &labels, active, ui.scope_id().with("aim"), Some(&tips)) {
            self.config.aim = AimMode::ALL[i];
        }
    }

    fn display_rows(&mut self, ui: &mut Ui, s: Skin) {
        let p = s.p;
        // Monitor: text + chevron, opens a menu.
        let r = row(ui);
        let cy = r.center().y;
        row_label(ui, r, "Monitor", &p);
        let text = match self.config.monitor.and_then(|i| self.monitors.get(i).map(|m| (i, m))) {
            Some((i, m)) => monitor_label(i, m),
            None => "Automatisch".to_string(),
        };
        let painter = ui.painter().clone();
        let chevron = painter.layout_no_wrap(theme::I_CHEVRON_DOWN.into(), FontId::proportional(8.0), p.muted);
        let label = painter.layout_no_wrap(text, body(), p.text);
        let width = label.size().x + 8.0 + chevron.size().x;
        let area = Rect::from_min_max(Pos2::new(r.right() - width, cy - 11.0), Pos2::new(r.right(), cy + 11.0));
        let response = ui.interact(area.expand2(Vec2::new(6.0, 0.0)), ui.scope_id().with("monitor"), Sense::click());
        if response.hovered() {
            painter.rect_filled(area.expand2(Vec2::new(6.0, 0.0)), CornerRadius::same(6), p.hover);
        }
        painter.galley(Pos2::new(area.left(), cy - label.size().y / 2.0), label, p.text);
        painter.galley(Pos2::new(area.right() - chevron.size().x, cy - chevron.size().y / 2.0), chevron, p.muted);
        if response.clicked() {
            // Read again on every open, so new monitors show up without a button.
            self.monitors = overlay::monitors();
        }
        let response = response.on_hover_text(
            "Automatisch: der Monitor des Spiels (Fenster, das den ganzen Bildschirm füllt), sonst der Hauptmonitor.",
        );
        Popup::menu(&response).show(|ui| {
            ui.selectable_value(&mut self.config.monitor, None, "Automatisch");
            for (i, mon) in self.monitors.iter().enumerate() {
                ui.selectable_value(&mut self.config.monitor, Some(i), monitor_label(i, mon));
            }
        });

        // Vorschau: background swatches.
        let r = row(ui);
        let cy = r.center().y;
        row_label(ui, r, "Vorschau", &p);
        let n = Backdrop::ALL.len() as f32;
        let mut x = r.right() - (n * 14.0 + (n - 1.0) * 8.0);
        let edge = match self.config.editor_theme {
            Theme::Dark => Color32::from_rgb(0x3A, 0x3D, 0x44),
            Theme::Light => Color32::from_rgb(0xD4, 0xD6, 0xDA),
        };
        for b in Backdrop::ALL {
            let c = Pos2::new(x + 7.0, cy);
            let response = ui
                .interact(Rect::from_center_size(c, Vec2::splat(18.0)), ui.scope_id().with(("backdrop", b.label())), Sense::click())
                .on_hover_text(b.label());
            let painter = ui.painter();
            painter.circle_filled(c, 7.0, b.color(&p));
            if matches!(b, Backdrop::Stage | Backdrop::Light) {
                painter.circle_stroke(c, 6.5, Stroke::new(1.0, edge));
            }
            if self.backdrop == b {
                painter.circle_stroke(c, 9.75, Stroke::new(1.5, p.accent));
            } else if response.hovered() {
                painter.circle_stroke(c, 9.75, Stroke::new(1.5, p.line));
            }
            if response.clicked() {
                self.backdrop = b;
            }
            x += 22.0;
        }

        let label = switch_row(ui, s, "Mitte markieren", &mut self.guides, None);
        hover_tip(ui, label, "Hilfslinien durch die Mitte der Vorschau");
        signed_row(ui, s, "Versatz X", &mut self.config.offset_x, -50..=50, LIMIT_OFFSET);
        signed_row(ui, s, "Versatz Y", &mut self.config.offset_y, -50..=50, LIMIT_OFFSET);
        let label = switch_row(ui, s, "Im Stream verstecken", &mut self.config.hide_from_capture, None);
        hover_tip(ui, label, "Unsichtbar für OBS, Discord-Stream und Screenshots");
        let label = switch_row(ui, s, "Vollbild-Hinweis", &mut self.config.warn_fullscreen, None);
        hover_tip(
            ui,
            label,
            "Meldet einmal je Spiel, wenn es im exklusiven Vollbild läuft. Dort ist kein Overlay sichtbar; im Spiel auf „Randloses Fenster“ stellen.",
        );
    }

    fn system_rows(&mut self, ui: &mut Ui, s: Skin) {
        let p = s.p;
        let mut on = self.autostart;
        let label = switch_row(ui, s, "Autostart", &mut on, None);
        hover_tip(ui, label, "Mit Windows starten");
        if on != self.autostart {
            match autostart::set(on) {
                Ok(()) => self.autostart = autostart::is_enabled(),
                Err(e) => self.fail(e),
            }
        }
        let label = switch_row(ui, s, "Nach Updates suchen", &mut self.config.update_check, None);
        hover_tip(ui, label, "Beim Start und täglich; fragt nur GitHub nach der neuesten Version.");
        let r = row(ui);
        row_label(ui, r, "Design", &p);
        let active = usize::from(self.config.editor_theme == Theme::Light);
        if let Some(i) = choice(ui, &p, r.right(), r.center().y, &["Dunkel", "Hell"], active, ui.scope_id().with("theme"), None) {
            self.config.editor_theme = if i == 0 { Theme::Dark } else { Theme::Light };
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Drawing helpers

fn body() -> FontId {
    FontId::proportional(12.0)
}

fn small() -> FontId {
    FontId::proportional(11.0)
}

fn semi(size: f32) -> FontId {
    FontId::new(size, heading())
}

/// One line of text, cut with "…" at `max_width`.
fn fit_text(ui: &Ui, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(1.0));
    ui.painter().layout_job(job)
}

/// Right part of a group header.
enum Head<'a> {
    Plain,
    /// Accent link: icon, text. Its response is handed to the group body.
    Link(&'a str, &'a str),
    /// Muted text, e.g. the version.
    Note(&'a str),
    /// Muted lock icon and text.
    Lock(&'a str),
}

/// A rounded group: header row (accent icon, semibold title, optional right part), then `body`.
fn group<R>(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    head: Head<'_>,
    body: impl FnOnce(&mut Ui, Option<&Response>) -> R,
) -> R {
    Frame::new()
        .fill(p.raise)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin { left: 10, right: 10, top: 0, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEAD_H), Sense::hover());
            let cy = r.center().y;
            let painter = ui.painter().clone();
            painter.text(Pos2::new(r.left() + 7.0, cy), Align2::CENTER_CENTER, icon, FontId::proportional(10.0), p.accent);
            let title_rect = painter.text(Pos2::new(r.left() + 14.0 + 8.0, cy), Align2::LEFT_CENTER, title, semi(12.0), p.text);
            let link = match head {
                Head::Plain => None,
                Head::Note(text) => {
                    painter.text(Pos2::new(r.right(), cy), Align2::RIGHT_CENTER, text, small(), p.muted);
                    None
                }
                Head::Lock(text) => {
                    let lock = painter.layout_no_wrap(theme::I_LOCK.into(), FontId::proportional(9.0), p.muted);
                    let max = r.right() - title_rect.right() - GAP - lock.size().x - 6.0;
                    let galley = fit_text(ui, text, small(), p.muted, max);
                    let x = r.right() - galley.size().x;
                    painter.galley(Pos2::new(x, cy - galley.size().y / 2.0), galley, p.muted);
                    painter.galley(Pos2::new(x - 6.0 - lock.size().x, cy - lock.size().y / 2.0), lock, p.muted);
                    None
                }
                Head::Link(icon, text) => {
                    let label = painter.layout_no_wrap(text.into(), small(), p.accent);
                    let glyph = painter.layout_no_wrap(icon.into(), FontId::proportional(9.0), p.accent);
                    let width = glyph.size().x + 5.0 + label.size().x;
                    let area = Rect::from_min_max(Pos2::new(r.right() - width, cy - 10.0), Pos2::new(r.right(), cy + 10.0));
                    let hit = area.expand2(Vec2::new(4.0, 0.0));
                    let response = ui.interact(hit, ui.scope_id().with(("head-link", title)), Sense::click());
                    if response.hovered() {
                        painter.rect_filled(hit, CornerRadius::same(4), p.hover);
                    }
                    painter.galley(Pos2::new(area.left(), cy - glyph.size().y / 2.0), glyph, p.accent);
                    painter.galley(Pos2::new(area.right() - label.size().x, cy - label.size().y / 2.0), label, p.accent);
                    Some(response)
                }
            };
            body(ui, link.as_ref())
        })
        .inner
}

/// Allocates one 30 px row over the full width.
fn row(ui: &mut Ui) -> Rect {
    ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover()).0
}

/// Muted label at the left of a row. Returns its rect.
fn row_label(ui: &Ui, r: Rect, label: &str, p: &Palette) -> Rect {
    ui.painter().text(Pos2::new(r.left(), r.center().y), Align2::LEFT_CENTER, label, body(), p.muted)
}

/// Tooltip on an area that does not react to clicks (a row label).
fn hover_tip(ui: &Ui, rect: Rect, text: &str) {
    ui.interact(rect, ui.scope_id().with(("tip", text)), Sense::hover()).on_hover_text(text);
}

/// Switch 28 x 16: accent with on-accent knob when on, line colour with muted knob when off or
/// locked.
fn switch(ui: &mut Ui, p: &Palette, rect: Rect, on: bool, locked: bool, id: Id) -> Response {
    let response = ui.interact(rect.expand(3.0), id, if locked { Sense::hover() } else { Sense::click() });
    let t = ui.ctx().animate_bool_with_time(id, on, 0.12);
    let lit = on && !locked;
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), if lit { p.accent } else { p.line });
    let knob = if lit {
        p.on_accent
    } else if response.hovered() && !locked {
        p.text
    } else {
        p.muted
    };
    painter.circle_filled(Pos2::new(rect.left() + 8.0 + 12.0 * t, rect.center().y), 6.0, knob);
    response
}

/// Label left, optional muted note, switch right. Returns the label rect.
fn switch_row(ui: &mut Ui, s: Skin, label: &str, on: &mut bool, note: Option<&str>) -> Rect {
    let r = row(ui);
    let cy = r.center().y;
    let label_rect = row_label(ui, r, label, &s.p);
    let sw = Rect::from_min_size(Pos2::new(r.right() - SWITCH.x, cy - SWITCH.y / 2.0), SWITCH);
    if let Some(note) = note {
        ui.painter().text(Pos2::new(sw.left() - GAP, cy), Align2::RIGHT_CENTER, note, body(), s.p.muted);
    }
    if switch(ui, &s.p, sw, *on, s.locked, ui.scope_id().with(("switch", label))).clicked() {
        *on = !*on;
    }
    label_rect
}

fn to_t(value: f64, (min, max): (f64, f64), log: bool) -> f64 {
    let t = if log { (value / min).ln() / (max / min).ln() } else { (value - min) / (max - min) };
    if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 }
}

fn from_t(t: f64, (min, max): (f64, f64), log: bool) -> f64 {
    if log { min * (max / min).powf(t) } else { min + t * (max - min) }
}

/// Label column (72), slider (2 px track, accent fill, 12 px knob), value right (semibold).
/// A click on the value opens a small field to type it, which may go past the slider range.
/// Returns the new value while dragged, clicked or typed; the caller clamps it.
#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut Ui,
    s: Skin,
    label: &str,
    value: f64,
    range: (f64, f64),
    log: bool,
    value_w: f32,
    format: &dyn Fn(f64) -> String,
    parse: &dyn Fn(&str) -> Option<f64>,
) -> Option<f64> {
    let p = s.p;
    let r = row(ui);
    let cy = r.center().y;
    let label_rect = row_label(ui, r, label, &p);
    let x0 = label_rect.right().max(r.left() + LABEL_W) + GAP;
    let x1 = r.right() - value_w - GAP;
    let id = ui.scope_id().with(("slider", label));
    let sense = if s.locked { Sense::hover() } else { Sense::click_and_drag() };
    let response = ui.interact(Rect::from_min_max(Pos2::new(x0 - 6.0, r.top()), Pos2::new(x1 + 6.0, r.bottom())), id, sense);
    let mut new = None;
    if !s.locked
        && let Some(pos) = response.interact_pointer_pos()
    {
        let t = ((pos.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0) as f64;
        new = Some(from_t(t, range, log));
    }
    let shown = new.unwrap_or(value);
    let kx = x0 + to_t(shown, range, log) as f32 * (x1 - x0);
    let painter = ui.painter().clone();
    let track = Rect::from_min_max(Pos2::new(x0, cy - 1.0), Pos2::new(x1, cy + 1.0));
    painter.rect_filled(track, CornerRadius::same(1), p.line);
    let fill = if s.locked { p.muted } else { p.accent };
    painter.rect_filled(Rect::from_min_max(track.min, Pos2::new(kx, track.bottom())), CornerRadius::same(1), fill);
    if !s.locked && (response.hovered() || response.dragged()) {
        painter.circle_filled(Pos2::new(kx, cy), 9.0, p.hover);
    }
    painter.circle_filled(Pos2::new(kx, cy), 6.0, if s.locked { p.muted } else { p.text });

    // Value; click to type. State: (text, focus already requested).
    let edit_id = id.with("edit");
    let editing = if s.locked { None } else { ui.data(|d| d.get_temp::<(String, bool)>(edit_id)) };
    match editing {
        Some((mut text, focused)) => {
            let field = Rect::from_min_max(Pos2::new(r.right() - value_w.max(44.0), cy - 11.0), Pos2::new(r.right(), cy + 11.0));
            painter.rect_filled(field, CornerRadius::same(5), p.field);
            let mut child = ui.new_child(
                UiBuilder::new().max_rect(field.shrink2(Vec2::new(6.0, 0.0))).layout(Layout::right_to_left(Align::Center)),
            );
            let edit = child.add(
                egui::TextEdit::singleline(&mut text)
                    .frame(Frame::new())
                    .margin(Margin::ZERO)
                    .font(semi(12.0))
                    .align(Align2::RIGHT_CENTER)
                    .desired_width(field.width() - 12.0),
            );
            if !focused {
                edit.request_focus();
            }
            if edit.lost_focus() || (focused && !edit.has_focus()) {
                ui.data_mut(|d| d.remove::<(String, bool)>(edit_id));
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    new = parse(&text).or(new);
                }
            } else {
                ui.data_mut(|d| d.insert_temp(edit_id, (text, true)));
            }
        }
        None => {
            let value_rect = Rect::from_min_max(Pos2::new(r.right() - value_w, r.top()), r.max);
            let sense = if s.locked { Sense::hover() } else { Sense::click() };
            let value_response = ui.interact(value_rect, id.with("value"), sense);
            let color = if s.locked {
                p.muted
            } else if value_response.hovered() {
                p.accent
            } else {
                p.text
            };
            painter.text(Pos2::new(r.right(), cy), Align2::RIGHT_CENTER, format(shown), semi(12.0), color);
            if !s.locked && value_response.on_hover_text("Klicken, um einen Wert einzutippen").clicked() {
                let text = format(value).trim_end_matches('%').trim().to_string();
                ui.data_mut(|d| d.insert_temp(edit_id, (text, false)));
            }
        }
    }
    new
}

/// Slider with a practical range; typing a value allows going up to the hard limit.
fn int_row(ui: &mut Ui, s: Skin, label: &str, value: &mut u32, range: std::ops::RangeInclusive<u32>, limit: (u32, u32)) {
    let range = (*range.start() as f64, *range.end() as f64);
    let format = |v: f64| format!("{v:.0}");
    let parse = |t: &str| t.trim().parse::<f64>().ok();
    if let Some(v) = slider_row(ui, s, label, *value as f64, range, false, VALUE_W, &format, &parse) {
        *value = (v.round().max(0.0) as u32).clamp(limit.0, limit.1);
    }
}

fn signed_row(ui: &mut Ui, s: Skin, label: &str, value: &mut i32, range: std::ops::RangeInclusive<i32>, limit: (i32, i32)) {
    let range = (*range.start() as f64, *range.end() as f64);
    let format = |v: f64| format!("{v:.0}");
    let parse = |t: &str| t.trim().parse::<f64>().ok();
    if let Some(v) = slider_row(ui, s, label, *value as f64, range, false, VALUE_W, &format, &parse) {
        *value = (v.round() as i32).clamp(limit.0, limit.1);
    }
}

/// Label, 16 px swatch and hex code. A click opens the colour picker with a hex field.
/// With `to_all`, a button at the right edge asks to give every layer this colour.
fn color_row(ui: &mut Ui, s: Skin, label: &str, value: &mut String, to_all: Option<&mut bool>) {
    let p = s.p;
    let r = row(ui);
    let cy = r.center().y;
    let label_rect = row_label(ui, r, label, &p);
    let x0 = label_rect.right().max(r.left() + LABEL_W) + GAP;
    let swatch = Rect::from_min_size(Pos2::new(x0, cy - 8.0), Vec2::splat(16.0));
    let mut right = r.right();
    if let Some(flag) = to_all
        && !s.locked
    {
        let button = slot(r, 1, 0);
        let id = ui.scope_id().with(("color-all", label));
        if act(ui, &p, button, id, theme::I_LAYERS, p.muted, "Diese Farbe auf alle Ebenen übertragen").clicked() {
            *flag = true;
        }
        right = button.left() - 4.0;
    }
    let area = Rect::from_min_max(Pos2::new(x0 - 4.0, cy - 11.0), Pos2::new(right, cy + 11.0));
    let id = ui.scope_id().with(("color", label));
    let response = ui.interact(area, id, if s.locked { Sense::hover() } else { Sense::click() });
    let painter = ui.painter().clone();
    if !s.locked && response.hovered() {
        painter.rect_filled(area, CornerRadius::same(6), p.hover);
    }
    let rgba = Rgba::parse(value).unwrap_or(Rgba { r: 0, g: 0, b: 0, a: 255 });
    let mut color = Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a);
    if s.locked {
        color = color.gamma_multiply(0.45);
    }
    painter.rect_filled(swatch, CornerRadius::same(4), color);
    let text_color = if s.locked { p.muted } else { p.text };
    painter.text(Pos2::new(swatch.right() + GAP, cy), Align2::LEFT_CENTER, value.trim_start_matches('#'), body(), text_color);
    if s.locked {
        return;
    }
    let response = response.on_hover_text("Klicken: Farbe wählen oder Hex-Code eintippen");
    Popup::menu(&response).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| color_popup(ui, value, id));
}

fn color_popup(ui: &mut Ui, value: &mut String, id: Id) {
    let parsed = Rgba::parse(value).unwrap_or(Rgba { r: 0, g: 0, b: 0, a: 255 });
    let rgba = [parsed.r, parsed.g, parsed.b, parsed.a];
    // Kept between frames so the hue survives grey colours.
    let cache = id.with("hsva");
    let mut hsva = ui
        .data(|d| d.get_temp::<Hsva>(cache))
        .filter(|h| h.to_srgba_unmultiplied() == rgba)
        .unwrap_or_else(|| Hsva::from_srgba_unmultiplied(rgba));
    ui.spacing_mut().slider_width = 200.0;
    if color_picker::color_picker_hsva_2d(ui, &mut hsva, Alpha::OnlyBlend) {
        let [r, g, b, a] = hsva.to_srgba_unmultiplied();
        *value = Rgba { r, g, b, a }.to_hex();
    }
    ui.data_mut(|d| d.insert_temp(cache, hsva));
    // Hex field; the typed text is kept while the field has focus.
    let hex_id = id.with("hex");
    ui.horizontal(|ui| {
        ui.label("Hex");
        let mut text = ui.data(|d| d.get_temp::<String>(hex_id)).unwrap_or_else(|| value.clone());
        let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(96.0));
        if edit.changed() {
            let t = text.trim();
            let normalized = if t.starts_with('#') { t.to_string() } else { format!("#{t}") };
            if Rgba::parse(&normalized).is_some() {
                *value = normalized.to_uppercase();
            }
        }
        if edit.has_focus() {
            ui.data_mut(|d| d.insert_temp(hex_id, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(hex_id));
        }
    });
}

/// Segmented pills, right-aligned at `right`. Returns the index of a newly clicked pill.
#[allow(clippy::too_many_arguments)]
fn choice(
    ui: &mut Ui,
    p: &Palette,
    right: f32,
    cy: f32,
    labels: &[&str],
    active: usize,
    id: Id,
    tips: Option<&[&str]>,
) -> Option<usize> {
    let galleys: Vec<Arc<Galley>> = labels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let font = if i == active { semi(11.0) } else { small() };
            ui.painter().layout_no_wrap((*l).to_string(), font, Color32::PLACEHOLDER)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 16.0).collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (labels.len().saturating_sub(1)) as f32 + 4.0;
    let outer = Rect::from_min_size(Pos2::new(right - total, cy - 12.0), Vec2::new(total, 24.0));
    ui.painter().rect_filled(outer, CornerRadius::same(6), p.field);
    let mut x = outer.left() + 2.0;
    let mut clicked = None;
    for (i, (galley, width)) in galleys.into_iter().zip(widths).enumerate() {
        let pill = Rect::from_min_size(Pos2::new(x, cy - 10.0), Vec2::new(width, 20.0));
        let mut response = ui.interact(pill, id.with(i), Sense::click());
        if let Some(tip) = tips.and_then(|t| t.get(i)) {
            response = response.on_hover_text(*tip);
        }
        let on = i == active;
        if on {
            ui.painter().rect_filled(pill, CornerRadius::same(4), p.hover);
        }
        let color = if on || response.hovered() { p.text } else { p.muted };
        ui.painter().galley(pill.center() - galley.size() / 2.0, galley, color);
        if response.clicked() && !on {
            clicked = Some(i);
        }
        x += width + 2.0;
    }
    clicked
}

/// Button, 28 high, right edge at `right`. Primary = accent fill; secondary = hover fill.
#[allow(clippy::too_many_arguments)]
fn button(ui: &mut Ui, p: &Palette, right: f32, cy: f32, text: &str, primary: bool, enabled: bool, id: Id) -> Response {
    let font = if primary { semi(12.0) } else { body() };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
    let width = galley.size().x + 24.0;
    let rect = Rect::from_min_max(Pos2::new(right - width, cy - FIELD_H / 2.0), Pos2::new(right, cy + FIELD_H / 2.0));
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && response.hovered();
    let (fill, color) = match (primary, enabled) {
        (_, false) => (p.hover, p.muted),
        (true, true) => (if hovered { p.accent.lerp_to_gamma(p.text, 0.15) } else { p.accent }, p.on_accent),
        (false, true) => (if hovered { p.line } else { p.hover }, p.text),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// Text field on the field colour, radius 6, 10 px padding. Returns the text edit's response.
fn text_field(ui: &mut Ui, p: &Palette, rect: Rect, text: &mut String, hint: &str) -> Response {
    ui.painter().rect_filled(rect, CornerRadius::same(6), p.field);
    let mut child = ui.new_child(
        UiBuilder::new().max_rect(rect.shrink2(Vec2::new(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)),
    );
    let response = child.add(
        egui::TextEdit::singleline(text)
            .frame(Frame::new())
            .margin(Margin::ZERO)
            .hint_text(RichText::new(hint).color(p.muted))
            .desired_width(rect.width() - 20.0),
    );
    if response.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, p.line), StrokeKind::Inside);
    }
    response
}

/// Small icon button in a 20 px action slot.
fn act(ui: &mut Ui, p: &Palette, rect: Rect, id: Id, icon: &str, color: Color32, tip: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click()).on_hover_text(tip);
    let color = if response.hovered() && color == p.muted { p.text } else { color };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(10.0), color);
    response
}

/// Width of `n` action slots with their gaps.
fn slots_width(n: usize) -> f32 {
    if n == 0 { 0.0 } else { n as f32 * ACT_W + (n - 1) as f32 * GAP }
}

/// Slot `j` of `n` (left to right), right-aligned in the row.
fn slot(r: Rect, n: usize, j: usize) -> Rect {
    let right = r.right() - (n - 1 - j) as f32 * (ACT_W + GAP);
    Rect::from_min_max(Pos2::new(right - ACT_W, r.top()), Pos2::new(right, r.bottom()))
}

/// True when the crosshair contains a picture layer (PNG/SVG).
fn has_image(crosshair: &Crosshair) -> bool {
    crosshair.layers.iter().any(|l| matches!(l, Layer::Image(_)))
}

/// Thumbnail for the list of own crosshairs.
fn small_thumb(painter: &egui::Painter, p: &Palette, tex: &TextureHandle, rect: Rect) {
    let ppp = painter.ctx().pixels_per_point();
    painter.rect_filled(rect, CornerRadius::same(5), p.stage);
    let px = tex.size()[0] as f32;
    let room = (THUMB - 4.0) * ppp;
    let scale = if px <= room { (room / px).floor().max(1.0) } else { room / px };
    let center = Pos2::new((rect.center().x * ppp).round() / ppp, (rect.center().y * ppp).round() / ppp);
    painter.with_clip_rect(rect).image(
        tex.id(),
        Rect::from_center_size(center, Vec2::splat(px * scale / ppp)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn kind_icon(layer: &Layer) -> &'static str {
    match layer {
        Layer::Cross(_) => theme::I_PLUS,
        Layer::Dot(_) => theme::I_DOT,
        Layer::Circle(_) => theme::I_RING,
        Layer::Chevron(_) => theme::I_CHEVRON,
        Layer::Image(_) => theme::I_IMAGE,
    }
}

fn layer_label(layer: &Layer) -> String {
    match layer {
        Layer::Image(l) if !l.file.is_empty() => format!("Bild · {}", short_name(&l.file)),
        other => other.kind_name().to_string(),
    }
}

/// Muted detail on the right of an unselected layer row.
fn layer_meta(layer: &Layer) -> String {
    if !layer.visible() {
        return "aus".into();
    }
    match layer {
        Layer::Cross(l) => format!("{} px", l.length),
        Layer::Dot(l) => format!("{} px", l.size),
        Layer::Circle(l) => format!("{} px", l.radius),
        Layer::Chevron(l) => format!("{} px", l.size),
        Layer::Image(l) => format!("{:.0} %", l.scale * 100.0),
    }
}

/// Gives every layer with a colour the RGB of `color`; each layer keeps its own transparency.
fn apply_color_to_all(layers: &mut [Layer], color: &str) {
    let Some(src) = Rgba::parse(color) else { return };
    for layer in layers {
        if let Some(c) = layer_color_mut(layer) {
            let a = Rgba::parse(c).map_or(255, |old| old.a);
            *c = Rgba { a, ..src }.to_hex();
        }
    }
}

fn layer_color_mut(layer: &mut Layer) -> Option<&mut String> {
    match layer {
        Layer::Cross(l) => Some(&mut l.color),
        Layer::Dot(l) => Some(&mut l.color),
        Layer::Circle(l) => Some(&mut l.color),
        Layer::Chevron(l) => Some(&mut l.color),
        Layer::Image(_) => None,
    }
}

fn monitor_label(i: usize, m: &Monitor) -> String {
    let (w, h) = (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top);
    let main = if m.primary { " · Haupt" } else { "" };
    format!("{} · {w}×{h}{main}", i + 1)
}

fn short_name(file: &str) -> String {
    Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.to_string())
}

// -------------------------------------------------------------------------------------------------
// Files and processes

fn config_stamp() -> Option<SystemTime> {
    std::fs::metadata(config::path()).and_then(|m| m.modified()).ok()
}

/// Copies an image into `%APPDATA%\reticle\images\` and returns the stored file name.
fn import_image(source: &Path) -> Result<String, String> {
    let dir = config::images_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Bildordner konnte nicht angelegt werden: {e}"))?;
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let stem: String = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bild".into())
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while dir.join(&name).exists() {
        if same_file(&dir.join(&name), source) {
            return Ok(name);
        }
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    std::fs::copy(source, dir.join(&name)).map_err(|e| format!("Bild konnte nicht kopiert werden: {e}"))?;
    if !render::image_ok(&name) {
        let _ = std::fs::remove_file(dir.join(&name));
        return Err("Das Bild konnte nicht gelesen werden. Erlaubt sind PNG und SVG.".into());
    }
    Ok(name)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

fn control_window() -> Option<windows::Win32::Foundation::HWND> {
    unsafe { FindWindowW(CONTROL_CLASS, PCWSTR::null()).ok() }
}

fn overlay_running() -> bool {
    control_window().is_some()
}

fn notify_overlay() {
    if let Some(hwnd) = control_window() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_RELOAD, WPARAM(0), LPARAM(0));
        }
    }
}

/// File name from a preset name: letters, digits, dashes.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if stem.is_empty() { "crosshair".into() } else { format!("crosshair-{stem}") }
}

/// The next key press as hotkey text such as "Ctrl+F8", taken out of the input so no other
/// widget sees it. Escape is left in place (it cancels). `None` while nothing was pressed.
fn capture_hotkey(ui: &Ui) -> Option<Result<String, String>> {
    ui.ctx().input_mut(|input| {
        let pos = input.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key != egui::Key::Escape)
        })?;
        let egui::Event::Key { key, modifiers, .. } = input.events.remove(pos) else { return None };
        Some(hotkey_text(key, modifiers))
    })
}

/// Hotkey text for a key with modifiers, checked against what the overlay can register.
fn hotkey_text(key: egui::Key, modifiers: egui::Modifiers) -> Result<String, String> {
    let mut text = String::new();
    for (on, name) in [(modifiers.ctrl, "Ctrl+"), (modifiers.alt, "Alt+"), (modifiers.shift, "Shift+")] {
        if on {
            text.push_str(name);
        }
    }
    text.push_str(key.name());
    hotkey::parse(&text).map(|_| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_text_from_keys() {
        assert_eq!(hotkey_text(egui::Key::F8, egui::Modifiers::NONE).unwrap(), "F8");
        let ctrl_shift = egui::Modifiers { ctrl: true, shift: true, ..egui::Modifiers::NONE };
        assert_eq!(hotkey_text(egui::Key::H, ctrl_shift).unwrap(), "Ctrl+Shift+H");
        assert_eq!(hotkey_text(egui::Key::Num5, egui::Modifiers::NONE).unwrap(), "5");
        assert_eq!(hotkey_text(egui::Key::PageUp, egui::Modifiers::NONE).unwrap(), "PageUp");
        assert!(hotkey_text(egui::Key::Space, egui::Modifiers::NONE).is_err());
    }

    #[test]
    fn color_to_all_keeps_each_alpha() {
        let mut layers = vec![
            Layer::Cross(CrossLayer { color: "#FFFFFF69".into(), ..CrossLayer::default() }),
            Layer::Dot(DotLayer { color: "#FFFFFF".into(), ..DotLayer::default() }),
            Layer::Image(ImageLayer::default()),
        ];
        apply_color_to_all(&mut layers, "#E90000");
        assert!(matches!(&layers[0], Layer::Cross(l) if l.color == "#E9000069"));
        assert!(matches!(&layers[1], Layer::Dot(l) if l.color == "#E90000"));
    }
}
