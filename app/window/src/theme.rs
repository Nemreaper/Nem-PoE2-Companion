//! Obsidian Forge visual tokens and shared `egui` styling helpers matching the
//! approved Click 2 prototype (`PoE2-Companion-Prototype.html`).

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Margin, RichText,
    Sense, Stroke, Ui, Vec2, vec2,
};

// Exact Obsidian Forge palette tokens from Click 2 prototype.
pub const BG_VOID: Color32 = Color32::from_rgb(0x06, 0x09, 0x10);
pub const BG_BASE: Color32 = Color32::from_rgb(0x0B, 0x10, 0x1A);
pub const BG_OBSIDIAN: Color32 = Color32::from_rgb(0x0D, 0x10, 0x14);
pub const BG_PLATE_ALT: Color32 = Color32::from_rgb(0x0F, 0x16, 0x24);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x13, 0x1B, 0x2B);
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x18, 0x22, 0x36);
pub const BG_STAGE: Color32 = Color32::from_rgb(0x08, 0x0B, 0x10);

pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x39, 0x54);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3B, 0x4F, 0x73);

pub const INK: Color32 = Color32::from_rgb(0xF2, 0xF5, 0xFA);
pub const INK_SECONDARY: Color32 = Color32::from_rgb(0xCB, 0xD5, 0xE1);
pub const INK_MUTED: Color32 = Color32::from_rgb(0xA6, 0xB5, 0xCA);
pub const INK_DIM: Color32 = Color32::from_rgb(0x7C, 0x8F, 0xA9);

pub const BRAND: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x00);
pub const BRAND_SOFT: Color32 = Color32::from_rgb(0x2B, 0x18, 0x0E);
pub const BRONZE: Color32 = Color32::from_rgb(0xE0, 0x95, 0x48);
pub const PURPLE: Color32 = Color32::from_rgb(0xC0, 0x6B, 0xFF);
pub const PURPLE_SOFT: Color32 = Color32::from_rgb(0x22, 0x14, 0x33);
pub const CYAN: Color32 = Color32::from_rgb(0x00, 0xE5, 0xFF);
pub const CYAN_SOFT: Color32 = Color32::from_rgb(0x09, 0x23, 0x2E);
pub const BLUE: Color32 = Color32::from_rgb(0x58, 0xA6, 0xFF);
pub const BLUE_SOFT: Color32 = Color32::from_rgb(0x11, 0x21, 0x3A);
pub const GREEN: Color32 = Color32::from_rgb(0x22, 0xD9, 0x68);
pub const GREEN_SOFT: Color32 = Color32::from_rgb(0x0E, 0x28, 0x1A);
pub const GOLD: Color32 = Color32::from_rgb(0xF5, 0xC5, 0x42);
pub const GOLD_SOFT: Color32 = Color32::from_rgb(0x2B, 0x24, 0x10);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x47, 0x57);
pub const RED_SOFT: Color32 = Color32::from_rgb(0x2E, 0x13, 0x19);

// 5-Spectrum Obsidian Forge top bar segments (v0.4.0 approved gradient).
pub const SPECTRUM_COLORS: [Color32; 5] = [
    Color32::from_rgb(0x1C, 0xC8, 0xEE), // #1CC8EE
    Color32::from_rgb(0x22, 0xC5, 0x5E), // #22C55E
    Color32::from_rgb(0xFF, 0xB3, 0x00), // #FFB300
    BRAND,                               // #FF6A00
    Color32::from_rgb(0xFF, 0x2E, 0x93), // #FF2E93
];

// v0.4.0 Solo-First Obsidian Forge Surface & Text Tokens.
pub const BG_TOPBAR: Color32 = Color32::from_rgb(0x08, 0x0C, 0x14);
pub const BG_WELL: Color32 = Color32::from_rgb(0x09, 0x0D, 0x15);
pub const BG_PLATE: Color32 = Color32::from_rgb(0x11, 0x18, 0x27);
pub const BG_PLATE_HI: Color32 = Color32::from_rgb(0x17, 0x21, 0x35);
pub const BORDER_V04: Color32 = Color32::from_rgb(0x22, 0x30, 0x49);
pub const BORDER_HI: Color32 = Color32::from_rgb(0x34, 0x47, 0x6B);
pub const CYAN_V04: Color32 = Color32::from_rgb(0x1C, 0xC8, 0xEE);
pub const GREEN_V04: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const GREEN_TXT: Color32 = Color32::from_rgb(0x86, 0xEF, 0xAC);
pub const GOLD_V04: Color32 = Color32::from_rgb(0xE6, 0xC1, 0x67);
pub const GOLD_TXT: Color32 = Color32::from_rgb(0xF7, 0xDF, 0xA0);

/// Loads a Windows system font from `%WINDIR%\Fonts` without bundling or
/// copying any third-party font files. Returns `None` on non-Windows platforms
/// or if the file is unavailable, falling back to `egui`'s embedded
/// `default_fonts`.
#[cfg(windows)]
fn load_windows_system_font(file: &str, weight: Option<f32>) -> Option<FontData> {
    let root = std::env::var_os("WINDIR")?;
    let bytes = std::fs::read(std::path::Path::new(&root).join("Fonts").join(file)).ok()?;
    let mut data = FontData::from_owned(bytes);
    if let Some(w) = weight {
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", w)]);
    }
    Some(data)
}

#[cfg(not(windows))]
fn load_windows_system_font(_file: &str, _weight: Option<f32>) -> Option<FontData> {
    None
}

/// Builds the complete `FontDefinitions` for `Nem PoE2 Companion`.
///
/// Starts from `egui::FontDefinitions::default()` (which embeds `default_fonts`:
/// Ubuntu-Light, Hack, emoji-icon-font, and NotoEmoji-Regular so tofu is
/// impossible from any working directory or OS) and prepends crisp Windows
/// system fonts (`Segoe UI`, `Cascadia Mono`/`Consolas`, and `Segoe UI Symbol`)
/// when available in `%WINDIR%\Fonts`.
pub fn build_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    let mut prop_prefix: Vec<String> = Vec::new();
    let mut mono_prefix: Vec<String> = Vec::new();

    if let Some(data) = load_windows_system_font("segoeui.ttf", None) {
        fonts
            .font_data
            .insert("sys_segoe_ui".into(), Arc::new(data));
        prop_prefix.push("sys_segoe_ui".into());
    }

    if let Some(data) = load_windows_system_font("CascadiaMono.ttf", Some(400.0))
        .or_else(|| load_windows_system_font("consola.ttf", None))
    {
        fonts.font_data.insert("sys_mono".into(), Arc::new(data));
        mono_prefix.push("sys_mono".into());
    }

    if let Some(data) = load_windows_system_font("seguisym.ttf", None) {
        fonts
            .font_data
            .insert("sys_segoe_sym".into(), Arc::new(data));
        prop_prefix.push("sys_segoe_sym".into());
        mono_prefix.push("sys_segoe_sym".into());
    }

    if !prop_prefix.is_empty() {
        let chain = fonts.families.entry(FontFamily::Proportional).or_default();
        for (idx, name) in prop_prefix.into_iter().enumerate() {
            chain.insert(idx, name);
        }
    }
    if !mono_prefix.is_empty() {
        let chain = fonts.families.entry(FontFamily::Monospace).or_default();
        for (idx, name) in mono_prefix.into_iter().enumerate() {
            chain.insert(idx, name);
        }
    }

    fonts
}

/// Configures proportional, monospace, and symbol fonts on the `egui::Context`.
pub fn configure_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_font_definitions());
}

/// Configures the global Obsidian Forge `egui` dark theme and fonts.
pub fn install_theme(ctx: &egui::Context) {
    configure_fonts(ctx);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_ELEVATED;
    visuals.extreme_bg_color = BG_VOID;
    visuals.faint_bg_color = BG_OBSIDIAN;
    visuals.override_text_color = Some(INK);
    visuals.hyperlink_color = CYAN;
    visuals.warn_fg_color = GOLD;
    visuals.error_fg_color = RED;

    visuals.widgets.noninteractive.bg_fill = BG_OBSIDIAN;
    visuals.widgets.noninteractive.weak_bg_fill = BG_OBSIDIAN;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, INK);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = BG_SURFACE;
    visuals.widgets.hovered.weak_bg_fill = BG_SURFACE;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, INK);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    visuals.widgets.active.bg_fill = BRAND_SOFT;
    visuals.widgets.active.weak_bg_fill = BRAND_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, BRAND);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, INK);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    visuals.selection.bg_fill = BRAND_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, BRAND);
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.window_corner_radius = CornerRadius::same(4);

    ctx.set_visuals(visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size = vec2(32.0, 24.0);
    });
}

/// Paints the 3px 5-spectrum Obsidian Forge accent bar across the full available width.
pub fn paint_spectrum_bar(ui: &mut Ui) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 3.0), Sense::hover());
    let painter = ui.painter();
    let seg_w = rect.width() / SPECTRUM_COLORS.len() as f32;
    for (idx, color) in SPECTRUM_COLORS.iter().enumerate() {
        let x0 = rect.left() + seg_w * idx as f32;
        let x1 = if idx + 1 == SPECTRUM_COLORS.len() {
            rect.right()
        } else {
            rect.left() + seg_w * (idx + 1) as f32
        };
        let seg =
            egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom()));
        painter.rect_filled(seg, 0.0, *color);
    }
}

/// Standard Obsidian Forge elevated card frame.
pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(14, 12))
}

/// Inner obsidian sub-panel frame (for skill blocks, KPI tiles, regex boxes).
pub fn plate_frame(border: Color32) -> Frame {
    Frame::new()
        .fill(BG_OBSIDIAN)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(10, 8))
}

/// Compact uppercase monospace badge pill.
pub fn tag_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(10.5)
                    .strong()
                    .color(fg),
            );
        });
}

/// Primary brand orange CTA button.
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(12.0).color(if enabled {
        BG_BASE
    } else {
        INK_DIM
    }))
    .fill(if enabled { BRAND } else { BG_SURFACE })
    .stroke(Stroke::new(1.0, if enabled { BRAND } else { BORDER }))
    .corner_radius(CornerRadius::same(3))
    .min_size(Vec2::new(0.0, 26.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Accent tinted button (Cyan, Purple, Green, or neutral Ghost).
pub fn accent_button(
    ui: &mut Ui,
    label: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(12.0).color(if enabled {
        fg
    } else {
        INK_DIM
    }))
    .fill(if enabled { bg } else { BG_OBSIDIAN })
    .stroke(Stroke::new(1.0, if enabled { border } else { BORDER }))
    .corner_radius(CornerRadius::same(3))
    .min_size(Vec2::new(0.0, 26.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Segmented selector button highlighting the active option with an accent border.
pub fn seg_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> bool {
    let btn = egui::Button::new(RichText::new(label).strong().size(11.5).color(if active {
        accent
    } else {
        INK_MUTED
    }))
    .fill(if active { BG_ELEVATED } else { BG_OBSIDIAN })
    .stroke(Stroke::new(
        if active { 1.5 } else { 1.0 },
        if active { accent } else { BORDER },
    ))
    .corner_radius(CornerRadius::same(2));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Section header label in Bronze uppercase styling matching Click 2 cards.
pub fn card_heading(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title.to_uppercase())
            .strong()
            .size(11.5)
            .color(BRONZE),
    );
}
