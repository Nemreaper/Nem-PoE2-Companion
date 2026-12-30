//! Canonical Nem-Obsidian Orange visual tokens, C2 Forged Skill Gem app icon
//! loaders, and `Nem-PvP-Coach`-aligned typography stack (`Round 4` locked spec).
//!
//! All neutral surfaces follow the strictly achromatic Nem-Obsidian ladder
//! (`R == G == B`, zero navy/cool-blue drift). Domain semantic colors (PoE 2
//! rarity, STR/DEX/INT, Fire/Cold/Lightning/Chaos, Gold, Green, Red) are
//! preserved strictly for functional data.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Sense, Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, Ui, Vec2, pos2,
    vec2,
};

/// Embedded `256x256` C2 Forged Skill Gem PNG used for the top-left `28x28` brand lockup.
pub const APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../../../assets/AppIcon.png");
/// Embedded `64x64` raw RGBA window & taskbar icon (`64 * 64 * 4 = 16,384` bytes).
pub const WINDOW_ICON_RGBA_BYTES: &[u8] = include_bytes!("../../../assets/icon_64.rgba");
pub const WINDOW_ICON_SIZE: u32 = 64;

/// Canonical hard minimum font floor (`12px`) across the Nem desktop suite.
pub const MIN_FONT_SIZE: f32 = 12.0;

// ---------------------------------------------------------------------------
// Canonical Nem-Obsidian Neutral Surface Ladder (Strictly Achromatic: R==G==B)
// ---------------------------------------------------------------------------

/// Deepest inset well, tab-bar well, passive tree canvas (`#090909`).
pub const BG_VOID: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);
/// Deepest inset well alias (`#090909`).
pub const BG_WELL: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);
/// Deep stage / dark ink on solid brand orange (`#0B0B0B`).
pub const BG_STAGE: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0B);
/// Main window canvas (`#0D0D0D`).
pub const BG_BASE: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x0D);
/// Recessed input / dropdown / resist-cell well (`#0F0F0F`).
pub const BG_INPUT: Color32 = Color32::from_rgb(0x0F, 0x0F, 0x0F);
/// Top navigation bar and fixed side rail (`#111111`).
pub const BG_TOPBAR: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
/// Side rail / obsidian surface alias (`#111111`).
pub const BG_OBSIDIAN: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
/// Subtle recessed row fill (`#141414`).
pub const BG_PLATE_ALT: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
/// Primary panels and content panes (`#161616`).
pub const BG_PLATE: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
/// Panel header & footer bar (`#181818`).
pub const BG_PANEL_HEADER: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
/// Elevated inner cards, interactive buttons, popovers (`#1E1E1E`).
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x1E);
/// Hover fill for buttons/rows and subtle gridlines (`#262626`).
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
/// Elevated hover alias (`#262626`).
pub const BG_PLATE_HI: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
/// Neutral support gem chip background (`#282828`).
pub const BG_CHIP: Color32 = Color32::from_rgb(0x28, 0x28, 0x28);

/// Hairline row separator & section divider (`#222222`).
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
/// Panel and card border (`#2D2D2D`).
pub const BORDER: Color32 = Color32::from_rgb(0x2D, 0x2D, 0x2D);
/// Panel border alias (`#2D2D2D`).
pub const BORDER_V04: Color32 = Color32::from_rgb(0x2D, 0x2D, 0x2D);
/// Control/input borders and focused containers (`#424242`).
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x42, 0x42, 0x42);
/// Control border alias (`#424242`).
pub const BORDER_HI: Color32 = Color32::from_rgb(0x42, 0x42, 0x42);

// ---------------------------------------------------------------------------
// Neutral Ink Hierarchy (Strictly Achromatic)
// ---------------------------------------------------------------------------

/// Primary high-contrast ink (`#F3F3F3`, >= 15.5:1 on `#161616`).
pub const INK: Color32 = Color32::from_rgb(0xF3, 0xF3, 0xF3);
/// Body copy ink (`#DCDCDC`).
pub const INK_BODY: Color32 = Color32::from_rgb(0xDC, 0xDC, 0xDC);
/// Secondary body copy ink (`#C8C8C8`, >= 10.5:1).
pub const INK_SECONDARY: Color32 = Color32::from_rgb(0xC8, 0xC8, 0xC8);
/// Labels & metadata ink (`#9E9E9E`, >= 6.3:1 WCAG AA+).
pub const INK_MUTED: Color32 = Color32::from_rgb(0x9E, 0x9E, 0x9E);
/// Quiet dim metadata ink (`#929292`).
pub const INK_DIM: Color32 = Color32::from_rgb(0x92, 0x92, 0x92);
/// Crisp dark ink on solid `#FF6A00` primary CTA buttons (`#0B0B0B`).
pub const INK_ON_BRAND: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0B);

// ---------------------------------------------------------------------------
// Brand Accents (Nem Blaze Orange + Forged Bronze + Soft Ember)
// ---------------------------------------------------------------------------

/// Active focal point & primary CTA (`#FF6A00`).
pub const BRAND: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x00);
/// Primary CTA hover (`#FF8229`).
pub const BRAND_HOVER: Color32 = Color32::from_rgb(0xFF, 0x82, 0x29);
/// Soft ~12% ember tint for active rows & tabs (`#261810`).
pub const BRAND_SOFT: Color32 = Color32::from_rgb(0x26, 0x18, 0x10);
/// Secondary warm highlight & sub-accent (`#E09548`).
pub const BRONZE: Color32 = Color32::from_rgb(0xE0, 0x95, 0x48);
/// Warm orange-tinted foreground text on ember surfaces (`#FFB673`).
pub const BRAND_TEXT_LIGHT: Color32 = Color32::from_rgb(0xFF, 0xB6, 0x73);
/// Soft translucent orange border (`rgba(255,106,0,0.55)` premultiplied).
pub const BRAND_BORDER: Color32 = Color32::from_rgba_premultiplied(140, 58, 0, 140);

// ---------------------------------------------------------------------------
// Protected PoE 2 Domain Semantic Colors (Data Only — Never UI Chrome)
// ---------------------------------------------------------------------------

/// Strength gem / attribute semantic red (`#F26B6B`).
pub const ATTR_STR: Color32 = Color32::from_rgb(0xF2, 0x6B, 0x6B);
/// Dexterity gem / attribute semantic green (`#4ADE80`).
pub const ATTR_DEX: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
/// Intelligence gem / attribute semantic blue (`#66B2FF`).
pub const ATTR_INT: Color32 = Color32::from_rgb(0x66, 0xB2, 0xFF);

/// Fire resistance semantic red (`#F87171`).
pub const RES_FIRE: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
/// Cold resistance semantic ice blue (`#7DD3FC`).
pub const RES_COLD: Color32 = Color32::from_rgb(0x7D, 0xD3, 0xFC);
/// Lightning resistance semantic yellow (`#FACC15`).
pub const RES_LIGHT: Color32 = Color32::from_rgb(0xFA, 0xCC, 0x15);
/// Chaos resistance semantic purple (`#C084FC`).
pub const RES_CHAOS: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);

pub const PURPLE: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);
pub const PURPLE_SOFT: Color32 = Color32::from_rgb(0x23, 0x18, 0x2E);
pub const CYAN: Color32 = Color32::from_rgb(0x7D, 0xD3, 0xFC);
pub const CYAN_V04: Color32 = Color32::from_rgb(0x7D, 0xD3, 0xFC);
pub const CYAN_SOFT: Color32 = Color32::from_rgb(0x13, 0x22, 0x29);
pub const BLUE: Color32 = Color32::from_rgb(0x66, 0xB2, 0xFF);
pub const BLUE_SOFT: Color32 = Color32::from_rgb(0x14, 0x20, 0x2E);
pub const GREEN: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const GREEN_V04: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const GREEN_TXT: Color32 = Color32::from_rgb(0x86, 0xEF, 0xAC);
pub const GREEN_SOFT: Color32 = Color32::from_rgb(0x12, 0x26, 0x1A);
pub const GOLD: Color32 = Color32::from_rgb(0xF0, 0xC4, 0x51);
pub const GOLD_V04: Color32 = Color32::from_rgb(0xF0, 0xC4, 0x51);
pub const GOLD_TXT: Color32 = Color32::from_rgb(0xF7, 0xD9, 0x7C);
pub const GOLD_SOFT: Color32 = Color32::from_rgb(0x26, 0x20, 0x10);
pub const RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
pub const RED_SOFT: Color32 = Color32::from_rgb(0x2B, 0x15, 0x17);

/// Returns `true` when `c` is strictly achromatic (`R == G == B`).
pub const fn is_achromatic(c: Color32) -> bool {
    c.r() == c.g() && c.g() == c.b()
}

/// Returns the `64x64` RGBA window & taskbar icon (`C2 Forged Skill Gem`).
pub fn window_icon_data() -> egui::IconData {
    egui::IconData {
        rgba: WINDOW_ICON_RGBA_BYTES.to_vec(),
        width: WINDOW_ICON_SIZE,
        height: WINDOW_ICON_SIZE,
    }
}

/// Decodes and uploads the embedded `AppIcon.png` (`C2 Forged Skill Gem`) as a
/// crisp GPU texture for the top-left `28x28` header lockup.
pub fn load_brand_icon_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let image = crate::paper_doll_icons::decode_png_to_color_image(APP_ICON_PNG_BYTES).ok()?;
    Some(ctx.load_texture("nem_poe2_brand_icon", image, TextureOptions::LINEAR))
}

// ---------------------------------------------------------------------------
// Canonical Typography Helpers (`Nem-PvP-Coach` Benchmark Chain)
// ---------------------------------------------------------------------------

pub fn body(size: f32) -> FontId {
    FontId::new(size.max(MIN_FONT_SIZE), FontFamily::Proportional)
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size.max(MIN_FONT_SIZE), FontFamily::Name("semi".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size.max(MIN_FONT_SIZE), FontFamily::Name("display".into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size.max(MIN_FONT_SIZE), FontFamily::Monospace)
}

pub fn monob(size: f32) -> FontId {
    FontId::new(size.max(MIN_FONT_SIZE), FontFamily::Name("monob".into()))
}

/// Loads a Windows system font from `%WINDIR%\Fonts` without bundling or
/// copying any proprietary font files.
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

/// Builds the canonical Nem desktop suite `FontDefinitions` matching
/// `Nem-PvP-Coach`'s `theme::install`:
/// - `Proportional`: `Segoe UI` -> bundled `Barlow Medium` -> `IBM Plex Mono` -> symbols/emoji
/// - `semi`: `Segoe UI Semibold` (`seguisb.ttf`) -> bundled `Barlow SemiBold` -> `IBM Plex Mono`
/// - `display`: `Bahnschrift Bold` (`wght=700`) -> bundled `Barlow SemiCondensed Bold` -> `IBM Plex Mono`
/// - `Monospace`: `Cascadia Mono` (`wght=400`) -> bundled `IBM Plex Mono Regular` -> `Barlow`
/// - `monob`: `Cascadia Mono` (`wght=700`) -> bundled `IBM Plex Mono SemiBold` -> `Barlow`
pub fn build_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let default_prop_tail = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let bundled: [(&str, &'static [u8]); 5] = [
        (
            "barlow",
            include_bytes!("../assets/fonts/Barlow-Medium.ttf"),
        ),
        (
            "barlow-semi",
            include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"),
        ),
        (
            "barlow-bold",
            include_bytes!("../assets/fonts/BarlowSemiCondensed-Bold.ttf"),
        ),
        (
            "plex",
            include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        ),
        (
            "plex-bold",
            include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
        ),
    ];
    for (name, bytes) in bundled {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }

    let mut symbol_fallbacks: Vec<String> = Vec::new();
    for (name, file) in [
        ("sys_sym_mono", "CascadiaMono.ttf"),
        ("sys_sym_ui", "seguisym.ttf"),
    ] {
        if let Some(data) = load_windows_system_font(file, None) {
            fonts.font_data.insert(name.into(), Arc::new(data));
            symbol_fallbacks.push(name.into());
        }
    }

    let families = [
        (
            FontFamily::Proportional,
            "segoeui.ttf",
            None,
            "barlow",
            "plex",
        ),
        (
            FontFamily::Name("semi".into()),
            "seguisb.ttf",
            None,
            "barlow-semi",
            "plex",
        ),
        (
            FontFamily::Name("display".into()),
            "bahnschrift.ttf",
            Some(700.0),
            "barlow-bold",
            "plex",
        ),
        (
            FontFamily::Monospace,
            "CascadiaMono.ttf",
            Some(400.0),
            "plex",
            "barlow",
        ),
        (
            FontFamily::Name("monob".into()),
            "CascadiaMono.ttf",
            Some(700.0),
            "plex-bold",
            "barlow",
        ),
    ];

    for (i, (family, file, weight, fallback, last)) in families.into_iter().enumerate() {
        let mut chain = vec![fallback.to_string(), last.to_string()];
        if let Some(data) = load_windows_system_font(file, weight) {
            let name = format!("sys_font_{i}");
            fonts.font_data.insert(name.clone(), Arc::new(data));
            chain.insert(0, name);
        }
        for sym in &symbol_fallbacks {
            if !chain.contains(sym) {
                chain.push(sym.clone());
            }
        }
        for tail in &default_prop_tail {
            if !chain.contains(tail) {
                chain.push(tail.clone());
            }
        }
        fonts.families.insert(family, chain);
    }

    fonts
}

/// Configures proportional, semibold, display, monospace, and symbol fonts on `ctx`.
pub fn configure_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_font_definitions());
}

/// Configures the global Nem-Obsidian Orange `egui` dark theme and fonts.
pub fn install_theme(ctx: &egui::Context) {
    configure_fonts(ctx);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_PLATE;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_OBSIDIAN;
    visuals.override_text_color = Some(INK);
    visuals.hyperlink_color = BRONZE;
    visuals.warn_fg_color = GOLD;
    visuals.error_fg_color = RED;

    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(6);
    }

    visuals.widgets.noninteractive.bg_fill = BG_OBSIDIAN;
    visuals.widgets.noninteractive.weak_bg_fill = BG_OBSIDIAN;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK_SECONDARY);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, INK_BODY);

    visuals.widgets.hovered.bg_fill = BG_SURFACE;
    visuals.widgets.hovered.weak_bg_fill = BG_SURFACE;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x5A, 0x5A, 0x5A));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, INK);

    visuals.widgets.active.bg_fill = BRAND_SOFT;
    visuals.widgets.active.weak_bg_fill = BRAND_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, BRAND);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, INK);

    visuals.widgets.open.bg_fill = BG_ELEVATED;
    visuals.widgets.open.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, INK);

    visuals.selection.bg_fill = BRAND_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, BRAND);
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.window_corner_radius = CornerRadius::same(10);

    ctx.set_visuals(visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles.insert(TextStyle::Body, body(14.0));
        style.text_styles.insert(TextStyle::Button, semi(13.0));
        style.text_styles.insert(TextStyle::Small, body(12.0));
        style.text_styles.insert(TextStyle::Monospace, mono(13.0));
        style.text_styles.insert(TextStyle::Heading, display(20.0));
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size = vec2(32.0, 26.0);
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating = false;
    });
}

/// Standard Nem-Obsidian elevated panel frame (`#161616`, `1px #2D2D2D`, `10px` radius).
pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_PLATE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 12))
}

/// Inner obsidian sub-panel frame (`#1E1E1E`, `8px` radius).
pub fn plate_frame(border: Color32) -> Frame {
    Frame::new()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
}

/// Paints the canonical `3px` vertical Blaze Orange section accent bar inline.
pub fn section_accent_title(ui: &mut Ui, title: &str, font_size: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (bar_r, _) = ui.allocate_exact_size(vec2(3.0, font_size.max(12.0)), Sense::hover());
        ui.painter()
            .rect_filled(bar_r, CornerRadius::same(1), BRAND);
        ui.label(
            RichText::new(title)
                .font(semi(font_size.max(MIN_FONT_SIZE)))
                .color(INK),
        );
    });
}

/// Compact uppercase monospace badge pill (`12px` floor).
/// Painted directly via `allocate_exact_size` so it wraps cleanly inside `ui.horizontal_wrapped`.
pub fn tag_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), monob(12.0), fg));
    let sz = Vec2::new(galley.size().x + 14.0, (galley.size().y + 4.0).max(20.0));
    let (rect, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    p.galley(
        pos2(rect.left() + 7.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

/// Primary brand orange CTA button (`#FF6A00` fill, `#0B0B0B` bold dark ink).
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).font(semi(13.0)).color(if enabled {
        INK_ON_BRAND
    } else {
        INK_DIM
    }))
    .fill(if enabled { BRAND } else { BG_SURFACE })
    .stroke(Stroke::new(1.0, if enabled { BRAND } else { BORDER }))
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(0.0, 30.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Accent tinted or ghost button (`13px` semibold).
pub fn accent_button(
    ui: &mut Ui,
    label: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).font(semi(13.0)).color(if enabled {
        fg
    } else {
        INK_DIM
    }))
    .fill(if enabled { bg } else { BG_ELEVATED })
    .stroke(Stroke::new(1.0, if enabled { border } else { BORDER }))
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(0.0, 30.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Quiet neutral obsidian button (`#1E1E1E`, `#424242` border, `#DCDCDC` ink).
pub fn obsidian_button(ui: &mut Ui, label: &str, height: f32, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).font(semi(13.0)).color(if enabled {
        INK_BODY
    } else {
        INK_DIM
    }))
    .fill(BG_ELEVATED)
    .stroke(Stroke::new(1.0, BORDER_STRONG))
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(0.0, height));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Segmented selector button highlighting the active option in solid orange or accent.
pub fn seg_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> bool {
    let is_brand = accent == BRAND;
    let btn = egui::Button::new(RichText::new(label).font(semi(12.0)).color(if active {
        if is_brand { INK_ON_BRAND } else { INK }
    } else {
        INK_MUTED
    }))
    .fill(if active {
        if is_brand { BRAND } else { BRAND_SOFT }
    } else {
        BG_ELEVATED
    })
    .stroke(Stroke::new(1.0, if active { accent } else { BORDER }))
    .corner_radius(CornerRadius::same(6))
    .min_size(Vec2::new(0.0, 26.0));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Section header label in Bronze uppercase styling (`12px` floor).
pub fn card_heading(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title.to_uppercase())
            .font(semi(12.0))
            .color(BRONZE),
    );
}

/// Draws a crisp `size x size` obsidian checkbox (`#0F0F0F` well when unchecked,
/// solid `#FF6A00` fill with dark checkmark when checked).
pub fn paint_obsidian_checkbox(
    painter: &egui::Painter,
    rect: egui::Rect,
    checked: bool,
    hovered: bool,
) {
    let fill = if checked { BRAND } else { BG_INPUT };
    let border = if checked {
        BRAND
    } else if hovered {
        Color32::from_rgb(0x70, 0x70, 0x70)
    } else {
        Color32::from_rgb(0x5A, 0x5A, 0x5A)
    };
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.5, border),
        StrokeKind::Inside,
    );
    if checked {
        let s = rect.width();
        let p0 = pos2(rect.left() + s * 0.22, rect.top() + s * 0.52);
        let p1 = pos2(rect.left() + s * 0.42, rect.top() + s * 0.72);
        let p2 = pos2(rect.left() + s * 0.78, rect.top() + s * 0.28);
        painter.line_segment([p0, p1], Stroke::new(2.0, INK_ON_BRAND));
        painter.line_segment([p1, p2], Stroke::new(2.0, INK_ON_BRAND));
    }
}
