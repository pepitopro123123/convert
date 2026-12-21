//! Theme tokens and embedded typography for the desktop GUI.
//!
//! Every colour here is a direct translation of the CSS custom properties in the
//! original web app (`style.css`) plus the derived `color-mix()` values used by its
//! components. Fonts are the original Inter weights, embedded in the binary.

use eframe::egui::style::WidgetVisuals;
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Theme, ThemePreference, Visuals,
};
use std::sync::{Arc, OnceLock};

/// All colours used by the custom-painted widgets.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub primary: Color32,
    pub primary_transparent: Color32,
    pub selection: Color32,
    pub danger: Color32,
    pub danger_transparent: Color32,
    pub success: Color32,
    pub success_transparent: Color32,
    pub warning: Color32,
    pub log_plugin: Color32,
    pub bg_page: Color32,
    pub bg_card: Color32,
    pub bg_card_alt: Color32,
    pub bg_card_alt_hover: Color32,
    pub bg_section: Color32,
    pub bg_input: Color32,
    pub bg_light: Color32,
    pub bg_overlay: Color32,
    pub text_on_primary: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub text_muted: Color32,
    pub border_primary: Color32,
    pub border_secondary: Color32,
    pub btn_border: Color32,
    pub shadow: Color32,
    pub backdrop: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// `color-mix(in srgb, a p%, b)` in sRGB space.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix_ch = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix_ch(a.r(), b.r()),
        mix_ch(a.g(), b.g()),
        mix_ch(a.b(), b.b()),
        mix_ch(a.a(), b.a()),
    )
}

/// `color-mix(in srgb, color p%, transparent)`.
pub fn alpha(color: Color32, p: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        ((color.a() as f32) * p).round().clamp(0.0, 255.0) as u8,
    )
}

/// Palette for the given theme (tokens from `style.css`).
pub fn palette(dark: bool) -> Palette {
    let primary = rgb(0x2383e2);
    let danger = rgb(0xef4444);
    let success = rgb(0x16a34a);
    let text_on_primary = rgb(0xffffff);
    if dark {
        let bg_page = rgb(0x191919);
        let text_primary = mix(Color32::WHITE, bg_page, 0.20);
        let text_secondary = mix(Color32::WHITE, bg_page, 0.55);
        let text_tertiary = mix(Color32::WHITE, bg_page, 0.70);
        Palette {
            dark: true,
            primary,
            primary_transparent: alpha(primary, 0.30),
            selection: alpha(primary, 0.14),
            danger,
            danger_transparent: alpha(danger, 0.10),
            success,
            success_transparent: alpha(success, 0.30),
            warning: rgb(0xf59e0b),
            log_plugin: rgb(0xa855f7),
            bg_page,
            bg_card: rgb(0x202020),
            bg_card_alt: rgb(0x252525),
            bg_card_alt_hover: rgb(0x2f2f2f),
            bg_section: rgb(0x252525),
            bg_input: rgb(0x202020),
            bg_light: rgb(0x373737),
            bg_overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 153),
            text_on_primary,
            text_primary,
            text_secondary,
            text_tertiary,
            text_muted: text_tertiary,
            border_primary: rgb(0x373737),
            border_secondary: rgb(0x4d4d4d),
            btn_border: rgb(0x373737),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            backdrop: Color32::from_rgba_unmultiplied(0, 0, 0, 128),
        }
    } else {
        Palette {
            dark: false,
            primary,
            primary_transparent: alpha(primary, 0.30),
            selection: alpha(primary, 0.14),
            danger,
            danger_transparent: alpha(danger, 0.10),
            success,
            success_transparent: alpha(success, 0.30),
            warning: rgb(0xb45309),
            log_plugin: rgb(0x9333ea),
            bg_page: rgb(0xffffff),
            bg_card: rgb(0xffffff),
            bg_card_alt: rgb(0xf7f7f5),
            bg_card_alt_hover: rgb(0xefefed),
            bg_section: rgb(0xf7f7f5),
            bg_input: rgb(0xffffff),
            bg_light: rgb(0xeaeaec),
            bg_overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 102),
            text_on_primary,
            text_primary: rgb(0x37352f),
            text_secondary: rgb(0x787774),
            text_tertiary: rgb(0x9b9a97),
            text_muted: rgb(0x9b9a97),
            border_primary: rgb(0xeaeaec),
            border_secondary: rgb(0xd3d3d5),
            btn_border: rgb(0xeaeaec),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 30),
            backdrop: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
        }
    }
}

/// Inter weights embedded in the binary (assets/Inter-*.ttf, SIL OFL).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Thin = 100,
    ExtraLight = 200,
    Light = 300,
    Regular = 400,
    Medium = 500,
    SemiBold = 600,
    Bold = 700,
    ExtraBold = 800,
}

impl Weight {
    pub const ALL: [Weight; 8] = [
        Weight::Thin,
        Weight::ExtraLight,
        Weight::Light,
        Weight::Regular,
        Weight::Medium,
        Weight::SemiBold,
        Weight::Bold,
        Weight::ExtraBold,
    ];

    pub fn index(self) -> usize {
        (self as usize / 100).saturating_sub(1)
    }

    pub fn data_name(self) -> &'static str {
        match self {
            Weight::Thin => "inter-100",
            Weight::ExtraLight => "inter-200",
            Weight::Light => "inter-300",
            Weight::Regular => "inter-400",
            Weight::Medium => "inter-500",
            Weight::SemiBold => "inter-600",
            Weight::Bold => "inter-700",
            Weight::ExtraBold => "inter-800",
        }
    }

    fn family_name(self) -> &'static str {
        match self {
            Weight::Thin => "Inter Thin",
            Weight::ExtraLight => "Inter ExtraLight",
            Weight::Light => "Inter Light",
            Weight::Regular => "Inter Regular",
            Weight::Medium => "Inter Medium",
            Weight::SemiBold => "Inter SemiBold",
            Weight::Bold => "Inter Bold",
            Weight::ExtraBold => "Inter ExtraBold",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Weight::Thin => include_bytes!("../assets/Inter-Thin.ttf"),
            Weight::ExtraLight => include_bytes!("../assets/Inter-ExtraLight.ttf"),
            Weight::Light => include_bytes!("../assets/Inter-Light.ttf"),
            Weight::Regular => include_bytes!("../assets/Inter-Regular.ttf"),
            Weight::Medium => include_bytes!("../assets/Inter-Medium.ttf"),
            Weight::SemiBold => include_bytes!("../assets/Inter-SemiBold.ttf"),
            Weight::Bold => include_bytes!("../assets/Inter-Bold.ttf"),
            Weight::ExtraBold => include_bytes!("../assets/Inter-ExtraBold.ttf"),
        }
    }
}

fn family_arcs() -> &'static [Arc<str>; 8] {
    static ARCS: OnceLock<[Arc<str>; 8]> = OnceLock::new();
    ARCS.get_or_init(|| {
        let names = Weight::ALL.map(|w| Arc::<str>::from(w.family_name()));
        [
            names[0].clone(),
            names[1].clone(),
            names[2].clone(),
            names[3].clone(),
            names[4].clone(),
            names[5].clone(),
            names[6].clone(),
            names[7].clone(),
        ]
    })
}

/// `Weight::ALL` indexed by `Weight::index()`; helper for lookups.
fn weight_for_index(index: usize) -> Weight {
    Weight::ALL[index]
}

/// Font id in the Inter weight family.
pub fn font(weight: Weight, size: f32) -> FontId {
    FontId::new(
        size,
        FontFamily::Name(family_arcs()[weight.index()].clone()),
    )
}

/// Font id for the log viewer (Consolas when present, bundled mono otherwise).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn read_system_font(file: &str) -> Option<Vec<u8>> {
    let windir = std::env::var_os("WINDIR")?;
    let path = std::path::PathBuf::from(windir).join("Fonts").join(file);
    std::fs::read(path).ok()
}

/// Registers Inter (plus system symbol/monospace fallbacks) on the egui context.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for weight in Weight::ALL {
        fonts.font_data.insert(
            weight.data_name().to_owned(),
            Arc::new(FontData::from_static(weight.bytes())),
        );
    }

    let mut has_sym = false;
    if let Some(bytes) = read_system_font("seguisym.ttf") {
        fonts
            .font_data
            .insert("seguisym".to_owned(), Arc::new(FontData::from_owned(bytes)));
        has_sym = true;
    }
    let mut has_mono = false;
    if let Some(bytes) = read_system_font("consola.ttf") {
        fonts
            .font_data
            .insert("consola".to_owned(), Arc::new(FontData::from_owned(bytes)));
        has_mono = true;
    }

    // Keep egui's bundled fallbacks behind our fonts so missing glyphs (CJK, emoji,
    // arrows) still resolve.
    let default_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let default_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    for weight in Weight::ALL {
        let mut list = vec![weight.data_name().to_owned()];
        if has_sym {
            list.push("seguisym".to_owned());
        }
        list.extend(default_prop.iter().cloned());
        let family = FontFamily::Name(family_arcs()[weight.index()].clone());
        fonts.families.insert(family, list);
    }

    let mut prop = vec![Weight::Regular.data_name().to_owned()];
    if has_sym {
        prop.push("seguisym".to_owned());
    }
    prop.extend(default_prop);
    fonts.families.insert(FontFamily::Proportional, prop);

    let mut mono = Vec::new();
    if has_mono {
        mono.push("consola".to_owned());
    }
    if has_sym {
        mono.push("seguisym".to_owned());
    }
    mono.extend(default_mono);
    fonts.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(fonts);
    // Touch the helper so the weight table stays exercised for debug builds.
    debug_assert_eq!(weight_for_index(3), Weight::Regular);
}

fn widget_visuals(bg: Color32, stroke: Stroke, fg: Color32, radius: u8) -> WidgetVisuals {
    WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: bg,
        bg_stroke: stroke,
        fg_stroke: Stroke::new(1.0, fg),
        corner_radius: CornerRadius::same(radius),
        expansion: 0.0,
    }
}

fn visuals_for(p: &Palette) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = p.dark;
    v.panel_fill = p.bg_page;
    v.window_fill = p.bg_card;
    v.window_stroke = Stroke::new(1.0, p.border_primary);
    v.extreme_bg_color = p.bg_section;
    v.faint_bg_color = p.bg_section;
    v.override_text_color = Some(p.text_primary);
    v.hyperlink_color = p.primary;
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.primary);
    v.text_cursor.stroke = Stroke::new(1.5, p.text_primary);
    v.widgets.noninteractive = widget_visuals(p.bg_card, Stroke::NONE, p.text_muted, 6);
    v.widgets.inactive = widget_visuals(p.bg_section, Stroke::NONE, p.text_primary, 6);
    v.widgets.hovered = widget_visuals(p.bg_card, Stroke::NONE, p.text_primary, 6);
    v.widgets.active = widget_visuals(p.bg_card, Stroke::NONE, p.text_primary, 6);
    v.widgets.open = widget_visuals(p.bg_card, Stroke::NONE, p.text_primary, 6);
    v
}

/// Applies the palette and base text styles for the chosen theme.
pub fn apply(ctx: &egui::Context, dark: bool) -> Palette {
    let p = palette(dark);
    ctx.set_visuals_of(Theme::Dark, visuals_for(&palette(true)));
    ctx.set_visuals_of(Theme::Light, visuals_for(&palette(false)));
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.interact_size = egui::vec2(28.0, 24.0);
        style
            .text_styles
            .insert(TextStyle::Body, font(Weight::Regular, 14.0));
        style
            .text_styles
            .insert(TextStyle::Button, font(Weight::SemiBold, 13.0));
        style
            .text_styles
            .insert(TextStyle::Small, font(Weight::Regular, 11.5));
        style
            .text_styles
            .insert(TextStyle::Heading, font(Weight::ExtraBold, 19.2));
        style.text_styles.insert(TextStyle::Monospace, mono(12.0));
    });
    ctx.set_theme(if dark {
        ThemePreference::Dark
    } else {
        ThemePreference::Light
    });
    p
}
