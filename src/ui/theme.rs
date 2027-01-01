use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, TextStyle,
    Visuals,
};
use purr_top::{
    model::Status,
    templates::{Accent, Settings},
};

pub(super) fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub(crate) fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub(super) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub(super) fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub(super) fn metric() -> FontId {
    FontId::new(16., FontFamily::Name("metric".into()))
}

pub(crate) fn fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let faces: [(&str, &'static [u8], bool); 5] = [
        (
            "regular",
            include_bytes!("../../assets/fonts/Inter-Regular.otf"),
            false,
        ),
        (
            "medium",
            include_bytes!("../../assets/fonts/Inter-Medium.otf"),
            false,
        ),
        (
            "semibold",
            include_bytes!("../../assets/fonts/Inter-SemiBold.otf"),
            false,
        ),
        (
            "mono",
            include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
            true,
        ),
        (
            "metric",
            include_bytes!("../../assets/fonts/JetBrainsMono-SemiBold.ttf"),
            true,
        ),
    ];
    for (name, bytes, fixed) in faces {
        let data = FontData::from_static(bytes);
        defs.font_data.insert(name.into(), data.into());
        let family = if fixed {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        };
        let mut list = defs.families[&family].clone();
        list.insert(0, name.into());
        defs.families.insert(
            if matches!(name, "regular" | "mono") {
                family
            } else {
                FontFamily::Name(name.into())
            },
            list,
        );
    }
    ctx.set_fonts(defs);
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) light: bool,
    pub(crate) canvas: Color32,
    pub(super) bar: Color32,
    pub(crate) panel: Color32,
    pub(super) hover: Color32,
    pub(super) selected: Color32,
    pub(super) border_subtle: Color32,
    pub(crate) border_strong: Color32,
    pub(crate) text: Color32,
    pub(super) secondary: Color32,
    pub(super) muted: Color32,
    pub(crate) accent: Color32,
    pub(super) accent_text: Color32,
    pub(super) accent_hover: Color32,
    pub(super) accent_tint: Color32,
    pub(super) button: Color32,
    pub(super) button_text: Color32,
    pub(crate) danger: Color32,
    pub(super) tag: Color32,
    pub(super) metadata: Color32,
}

impl Palette {
    pub(crate) fn new(light: bool) -> Self {
        Self::with_accent(light, Accent::Amber)
    }

    pub(crate) fn current(ctx: &Context, s: &Settings) -> Self {
        let light = if s.follow_system {
            ctx.system_theme()
                .map(|v| v == egui::Theme::Light)
                .unwrap_or(s.light)
        } else {
            s.light
        };
        Self::with_accent(light, s.accent)
    }

    pub(super) fn with_accent(light: bool, choice: Accent) -> Self {
        let pair = |d, l| rgb(if light { l } else { d });
        // UI accents are independent of the scheduler's fixed status colors.
        let [dark, paper, hover, ink] = choice.colors();
        let accent = pair(
            dark,
            if choice == Accent::Amber {
                0xb97714
            } else {
                paper
            },
        );
        Self {
            light,
            canvas: pair(0x111214, 0xf6f5f2),
            bar: pair(0x151619, 0xffffff),
            panel: pair(0x1a1c20, 0xffffff),
            hover: pair(0x1e2126, 0xf0eee9),
            selected: pair(0x23272e, 0xeae6dd),
            border_subtle: pair(0x262930, 0xe2dfd7),
            border_strong: pair(0x3a3f4b, 0xc8c3b8),
            text: pair(0xeceef2, 0x18191c),
            secondary: pair(0x9ba1ae, 0x575b66),
            metadata: pair(0x686f7d, 0x858a96),
            // Preserve metadata pigment for marks. Small text needs stronger contrast.
            muted: pair(0x959daa, 0x606470),
            accent,
            accent_text: pair(hover, ink),
            accent_hover: pair(hover, ink),
            accent_tint: accent.gamma_multiply(if light { 0.10 } else { 0.13 }),
            button: pair(dark, paper),
            button_text: pair(0x151619, 0xffffff),
            danger: pair(0xff8290, 0xa41a32),
            tag: pair(0x212328, 0xeae8e2),
        }
    }

    pub(super) fn status(self, status: Status) -> Color32 {
        use Status::*;
        let (d, l) = match status {
            Running => (0x34d399, 0x0f8a5f),
            Guest => (0xa78bfa, 0x6d4aff),
            Pending => (0xe09f3e, 0xb97714),
            Preempted | Reclaimed => (0xf08060, 0xc94a29),
            Completed | Cancelled => (0x8b93a1, 0x5e6573),
            Failed => (0xef5a6f, 0xc52843),
        };
        rgb(if self.light { l } else { d })
    }

    pub(super) fn ink(self, status: Status) -> Color32 {
        use Status::*;
        let (d, l) = match status {
            Running => (0x55dba9, 0x095d40),
            Guest => (0xc3acff, 0x4e30ba),
            Pending => (0xf1b45a, 0x784803),
            Preempted | Reclaimed => (0xfc9475, 0x9f3217),
            Completed | Cancelled => (0xabb4c3, 0x494f59),
            Failed => return self.danger,
        };
        rgb(if self.light { l } else { d })
    }

    pub(super) fn tint(self, status: Status) -> Color32 {
        self.status(status)
            .gamma_multiply(if self.light { 0.075 } else { 0.105 })
    }

    pub(crate) fn apply(self, ctx: &Context) {
        let mut v = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        v.panel_fill = self.canvas;
        v.window_fill = self.panel;
        v.window_corner_radius = 8.into();
        v.window_stroke = Stroke::new(1_f32, self.border_strong);
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow::NONE;
        v.faint_bg_color = self.bar;
        v.extreme_bg_color = self.canvas;
        v.text_edit_bg_color = Some(self.canvas);
        v.weak_text_color = Some(self.muted);
        v.warn_fg_color = self.ink(Status::Pending);
        v.error_fg_color = self.danger;
        v.hyperlink_color = self.accent_text;
        v.selection.bg_fill = self.selected;
        v.selection.stroke = Stroke::new(1_f32, self.accent);
        v.text_cursor.stroke = Stroke::new(1.5_f32, self.accent);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.bg_stroke = Stroke::new(1_f32, self.border_strong);
            w.bg_fill = self.tag;
            w.weak_bg_fill = self.tag;
            w.fg_stroke = Stroke::new(1_f32, self.text);
            w.expansion = 0.;
            w.corner_radius = 6.into();
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, self.border_subtle);
        v.widgets.hovered.weak_bg_fill = self.hover;
        v.widgets.hovered.bg_fill = self.hover;
        v.widgets.active.bg_stroke = Stroke::new(1_f32, self.accent);
        v.widgets.open.bg_stroke = Stroke::new(1_f32, self.accent);
        ctx.set_visuals(v);
        ctx.global_style_mut(|s| {
            s.text_styles.insert(TextStyle::Body, regular(12.5));
            s.text_styles.insert(TextStyle::Button, medium(12.));
            s.text_styles.insert(TextStyle::Small, medium(11.));
            s.text_styles.insert(TextStyle::Monospace, mono(12.));
            s.text_styles.insert(TextStyle::Heading, semibold(17.));
            s.spacing.item_spacing = egui::vec2(8., 8.);
            s.spacing.button_padding = egui::vec2(12., 6.);
            s.spacing.interact_size.y = 28.;
            s.spacing.scroll.bar_width = 6.;
            s.animation_time = 0.15;
            s.interaction.tooltip_delay = 0.38;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(c: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        r * 0.2126 + g * 0.7152 + b * 0.0722
    }
    fn check(ink: Color32, bg: Color32) {
        let a = luminance(ink);
        let b = luminance(bg);
        let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(ratio >= 4.5, "{ink:?} over {bg:?} gives {ratio}");
    }
    #[test]
    fn accent_controls_remain_readable_and_leave_states_alone() {
        for light in [false, true] {
            for choice in [
                Accent::Amber,
                Accent::Vermilion,
                Accent::Blue,
                Accent::Teal,
                Accent::Slate,
            ] {
                let p = Palette::with_accent(light, choice);
                check(p.button_text, p.button);
                check(p.button_text, p.accent_hover);
                for background in [p.panel, p.bar, p.canvas, p.selected] {
                    check(p.accent_text, background);
                }
                for state in Status::ALL {
                    assert_eq!(p.status(state), Palette::new(light).status(state));
                }
            }
        }
    }

    #[test]
    fn text_and_pill_contrast() {
        for p in [Palette::new(true), Palette::new(false)] {
            check(p.button_text, p.button);
            check(p.button_text, p.accent_hover);
            for bg in [p.canvas, p.bar, p.panel, p.hover, p.selected, p.tag] {
                for fg in [p.text, p.secondary, p.muted, p.danger] {
                    check(fg, bg);
                }
                for state in Status::ALL {
                    let tint = p.tint(state);
                    let pixel = |s: u8, d: u8| {
                        s.saturating_add((d as f32 * (1. - tint.a() as f32 / 255.)).round() as u8)
                    };
                    check(
                        p.ink(state),
                        Color32::from_rgb(
                            pixel(tint.r(), bg.r()),
                            pixel(tint.g(), bg.g()),
                            pixel(tint.b(), bg.b()),
                        ),
                    );
                }
            }
        }
    }
}
