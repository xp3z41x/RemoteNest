use crate::glass::{self, Material, Palette};
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Id,
    Margin, RichText, Shadow, Stroke, TextStyle, Theme, ThemePreference,
    emath::easing,
    epaint::{FontColorTransferFunction, text::VariationCoords},
    style::{ScrollAnimation, ScrollStyle},
    vec2,
};
use std::sync::Arc;

pub struct Look {
    pub palette: Palette,
    pub strong: Color32,
    pub weak: Color32,
    pub danger: Color32,
    pub focus: Color32,
    pub rim: Color32,
    pub hover: Color32,
    pub scrim: Color32,
    pub surface: Material,
    pub dialog: Material,
    pub chip: Material,
    pub field: Material,
    pub selected: Material,
    pub primary: Material,
    pub destructive: Material,
    dark: f32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Look {
    pub fn new(dark: f32) -> Self {
        let color = |on_dark, on_light| rgb(on_light).lerp_to_gamma(rgb(on_dark), dark);
        let amount = |on_dark: f32, on_light: f32| on_light + (on_dark - on_light) * dark;
        let ink_mix = ((dark - 0.4) / 0.2).clamp(0.0, 1.0);
        let ink = |on_dark, on_light| rgb(on_light).lerp_to_gamma(rgb(on_dark), ink_mix);
        let edge = color(0xFF_FFFF, 0x24_4E58);

        let surface = Material {
            radius: 18.0,
            tint: (color(0x12_2028, 0xFF_FFFF), amount(0.52, 0.66)),
            rim: (edge, amount(0.16, 0.16)),
            frosted: true,
        };
        let chip = Material {
            radius: 10.0,
            tint: (color(0xFF_FFFF, 0xFF_FFFF), amount(0.08, 0.80)),
            rim: (edge, amount(0.18, 0.22)),
            frosted: false,
        };
        let solid = |fill| Material {
            tint: (rgb(fill), 1.0),
            rim: (Color32::WHITE, 0.22),
            ..chip
        };

        Self {
            palette: Palette {
                top: color(0x0B_1A24, 0xF4_F9FA),
                bottom: color(0x08_1118, 0xEC_F2F4),
                lights: [
                    (color(0x17_7F86, 0xA8_E4E6), amount(0.60, 0.70)),
                    (color(0x9A_4A34, 0xFF_D3B4), amount(0.55, 0.75)),
                    (color(0x2F_B7BC, 0x6F_D3D8), amount(0.70, 0.80)),
                    (color(0xFF_A64D, 0xFF_BE72), amount(0.78, 0.85)),
                ],
            },
            strong: ink(0xF1_F7F8, 0x10_232B),
            weak: ink(0xAE_C0C6, 0x44_5A64),
            danger: ink(0xFF_A49A, 0xA9_2B2B),
            focus: color(0x8F_E4EA, 0x0E_6A70),
            rim: edge.gamma_multiply(amount(0.16, 0.18)),
            hover: color(0xFF_FFFF, 0x17_606A).gamma_multiply(amount(0.07, 0.09)),
            scrim: color(0x02_080C, 0x2C_5A66).gamma_multiply(amount(0.55, 0.30)),
            dialog: Material {
                radius: 22.0,
                tint: (color(0x14_242D, 0xFF_FFFF), amount(0.70, 0.84)),
                rim: (edge, amount(0.24, 0.24)),
                ..surface
            },
            field: Material {
                tint: (color(0x03_0A0E, 0xFF_FFFF), amount(0.36, 0.86)),
                rim: (edge, amount(0.16, 0.30)),
                ..chip
            },
            selected: Material {
                radius: 11.0,
                tint: (color(0x5F_D3DA, 0xFF_FFFF), amount(0.18, 0.92)),
                rim: (color(0x9C_E9EE, 0x14_787E), amount(0.38, 0.42)),
                ..chip
            },
            primary: solid(0x14_787E),
            destructive: solid(0xBE_3F3C),
            surface,
            chip,
            dark,
        }
    }

    pub fn darkness(&self) -> f32 {
        self.dark
    }
}

pub fn animate(context: &Context, dark: bool) -> Look {
    let id = Id::unique("theme");
    let shown = context.animate_bool_with_time_and_easing(id, dark, 0.45, easing::cubic_in_out);
    let look = Look::new(shown);
    let styled = context.data(|data| data.get_temp::<(f32, f32)>(id));
    let line = glass::hairline(context);
    if styled != Some((shown, line)) {
        context.data_mut(|data| data.insert_temp(id, (shown, line)));
        restyle(context, &look, line);
    }
    look
}

pub fn install(context: &Context) {
    context.set_fonts(fonts());
    context.options_mut(|options| {
        options.theme_preference = ThemePreference::Dark;
        options.zoom_with_keyboard = false;
    });
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let bytes = shadcn_egui_font_figtree::FONT.face(400).data;
    for (name, family, weight) in [
        ("regular", FontFamily::Proportional, 430.0),
        ("medium", FontFamily::Name("medium".into()), 560.0),
        ("bold", FontFamily::Name("bold".into()), 680.0),
    ] {
        let tweak = FontTweak {
            coords: VariationCoords::new([("wght", weight)]),
            hinting: Some(true),
            subpixel_binning: Some(true),
            ..Default::default()
        };
        let data = FontData::from_static(bytes).tweak(tweak);
        fonts.font_data.insert(name.into(), Arc::new(data));
        let mut names = vec![name.to_owned()];
        names.extend(fallback.iter().cloned());
        fonts.families.insert(family, names);
    }
    let icons = FontData::from_static(egui_phosphor::Variant::Regular.font_bytes());
    fonts.font_data.insert("icons".into(), Arc::new(icons));
    fonts
        .families
        .insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    fonts
}

fn restyle(context: &Context, look: &Look, line: f32) {
    context.style_mut_of(Theme::Dark, |style| {
        let visuals = &mut style.visuals;
        visuals.dark_mode = look.dark > 0.5;
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = look.palette.top;
        visuals.window_stroke = Stroke::new(1.0, look.rim);
        visuals.popup_shadow = Shadow::NONE;
        visuals.menu_corner_radius = CornerRadius::same(10);
        visuals.weak_text_color = Some(look.weak);
        visuals.selection.bg_fill = look.focus.gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(1.0, look.strong);
        visuals.text_cursor.stroke.color = look.focus;
        let text = &mut visuals.text_options;
        text.font_hinting = true;
        text.subpixel_binning = true;
        text.color_transfer_function = if look.dark > 0.5 {
            FontColorTransferFunction::TwoCoverageMinusCoverageSq
        } else {
            FontColorTransferFunction::Off
        };

        let (fill, strength) = look.field.tint;
        let (rim, rim_strength) = look.field.rim;
        visuals.extreme_bg_color = fill.gamma_multiply(strength);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, look.strong);
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, look.rim);
        for (state, border) in [
            (&mut widgets.inactive, rim.gamma_multiply(rim_strength)),
            (&mut widgets.hovered, look.focus.gamma_multiply(0.6)),
            (&mut widgets.active, look.focus),
            (&mut widgets.open, look.focus),
        ] {
            state.bg_fill = fill.gamma_multiply(strength);
            state.weak_bg_fill = state.bg_fill;
            state.bg_stroke = Stroke::new(line, border);
            state.fg_stroke = Stroke::new(1.0, look.strong);
            state.corner_radius = CornerRadius::same(look.field.radius as u8);
            state.expansion = 0.0;
        }

        style.animation_time = 0.2;
        style.scroll_animation = ScrollAnimation::duration(0.28);
        style.interaction.selectable_labels = false;
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(8.0, 8.0);
        spacing.button_padding = vec2(12.0, 7.0);
        spacing.interact_size = vec2(72.0, 36.0);
        spacing.extra_text_line_spacing = 0.6;
        spacing.menu_margin = Margin::same(8);
        spacing.scroll = ScrollStyle::floating();
        spacing.scroll.bar_width = 8.0;
        spacing.scroll.floating_width = 3.0;
        spacing.scroll.handle_min_length = 32.0;
        spacing.scroll.dormant_handle_opacity = 0.0;
        spacing.scroll.active_handle_opacity = 0.45;
        spacing.scroll.interact_handle_opacity = 0.8;
        spacing.scroll.active_background_opacity = 0.0;
        spacing.scroll.interact_background_opacity = 0.0;
        spacing.scroll.fade.strength = 0.0;
        style.text_styles = [
            (TextStyle::Small, 12.5),
            (TextStyle::Body, 14.5),
            (TextStyle::Button, 14.5),
            (TextStyle::Heading, 28.0),
            (TextStyle::Monospace, 13.5),
        ]
        .map(|(name, size)| (name, FontId::proportional(size)))
        .into();
    });
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn title(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(bold(size))
}
