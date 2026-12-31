pub use filedeck_core::theme::*;
use gpui_kit::{
    Anchor, App, Hsla, Rgba, Window, WindowAppearance,
    component::{Theme, ThemeMode},
    rgb,
};

impl Palette {
    pub fn for_appearance(appearance: &Appearance) -> Self {
        Palette {
            modern: appearance.style == UiStyle::Modern,
            ..Palette::from(appearance.choice.colors(appearance.custom))
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub modern: bool,
    pub canvas: Hsla,
    pub rail: Hsla,
    pub strip: Hsla,
    pub line: Hsla,
    #[cfg(windows)]
    pub row_line: Hsla,
    pub ink: Hsla,
    pub secondary: Hsla,
    pub metadata: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub selection: Hsla,
    pub focus_accent: Hsla,
    pub focused_path: Hsla,
    pub focused_selection: Hsla,
    pub retained_selection: Hsla,
    pub folder: Hsla,
    pub code: Hsla,
    pub image: Hsla,
    pub document: Hsla,
    pub warning: Hsla,
    pub error: Hsla,
    pub age: [Hsla; 6],
    mode: ThemeMode,
}

fn luminance(color: Rgba) -> f32 {
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    linear(color.r) * 0.2126 + linear(color.g) * 0.7152 + linear(color.b) * 0.0722
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl From<Colors> for Palette {
    fn from(colors: Colors) -> Self {
        let background = rgb(colors.background.rgb());
        let text = rgb(colors.text.rgb());
        let accent = rgb(colors.accent.rgb());
        let tint = |over: Rgba, opacity| background.blend(over.alpha(opacity)).into();
        let dark = luminance(background) < 0.179;
        // A custom accent can match the canvas. Keep the current path readable
        // and the selection edge visible even in that case.
        let accent_contrast = contrast(accent, background);
        let focus_accent = if accent_contrast < 4.5 && contrast(text, background) > accent_contrast
        {
            text
        } else {
            accent
        };
        // Lift dark accents for large fills while keeping the edge dark.
        let mut fill = Hsla::from(focus_accent);
        if !dark {
            fill.l = fill.l.max(0.4);
        }
        let (code, image, document, error) = if dark {
            (0x90c2c7, 0xb2a0d0, 0x9cbacc, 0xf3ae89)
        } else {
            (0x276d70, 0x75518b, 0x436681, 0x9c3d25)
        };
        let age = [0xdb7659, 0xc49b38, 0x77ae64, 0x4aa799, 0x5b97cd, 0x9a7abd]
            .map(|color| tint(rgb(color), if dark { 0.40 } else { 0.26 }));
        Self {
            modern: false,
            canvas: background.into(),
            rail: tint(text, 0.03),
            strip: tint(text, 0.065),
            line: tint(text, 0.15),
            #[cfg(windows)]
            row_line: tint(text, 0.05),
            ink: text.into(),
            secondary: tint(text, 0.78),
            metadata: tint(text, 0.70),
            muted: tint(text, 0.65),
            accent: accent.into(),
            selection: tint(accent, 0.19),
            focus_accent: focus_accent.into(),
            focused_path: tint(fill.into(), 0.10),
            focused_selection: tint(fill.into(), 0.22),
            retained_selection: tint(text, 0.11),
            folder: rgb(colors.folder.rgb()).into(),
            code: rgb(code).into(),
            image: rgb(image).into(),
            document: rgb(document).into(),
            warning: rgb(if dark { 0xe8b56d } else { 0x995916 }).into(),
            error: rgb(error).into(),
            age,
            mode: if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
        }
    }
}

impl Palette {
    pub fn frame(self) -> Hsla {
        if !self.modern {
            return self.canvas;
        }
        // On near-black custom backgrounds use a lighter seam instead.
        if self.canvas.l < 0.06 {
            return self.strip;
        }
        let shade = if self.mode.is_dark() { 0.32 } else { 0.075 };
        self.canvas.blend(Hsla::black().opacity(shade))
    }

    pub fn apply(self, _window: &Window, cx: &mut App) {
        #[cfg(target_os = "macos")]
        _window.set_traffic_light_position(self.traffic_light_position());

        cx.set_window_appearance(Some(if self.mode.is_dark() {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        }));
        Theme::change(self.mode, None, cx);
        Theme::update(cx, |theme| {
            theme.notification.placement = Anchor::BottomCenter;
            theme.focus_ring = false;
            let c = &mut theme.colors;
            c.background = self.canvas;
            c.foreground = self.ink;
            c.popover = self.rail;
            c.popover_foreground = self.ink;
            c.border = self.line;
            c.input = self.line;
            c.muted = self.strip;
            c.muted_foreground = self.muted;
            c.accent = self.selection;
            c.accent_foreground = self.ink;
            c.primary = self.accent;
            c.primary_foreground = if luminance(self.accent.into()) > 0.179 {
                rgb(0x000000).into()
            } else {
                rgb(0xffffff).into()
            };
            c.button_primary = c.primary;
            c.button_primary_foreground = c.primary_foreground;
            c.button_primary_hover = c.primary.blend(c.primary_foreground.opacity(0.08));
            c.button_primary_active = c.primary.blend(c.primary_foreground.opacity(0.14));
            c.button = self.strip;
            c.button_foreground = self.ink;
            c.button_hover = self.line;
            c.button_active = self.selection;
            c.ring = self.accent;
            c.caret = self.accent;
            c.drag_border = self.accent;
            c.selection = self.accent.opacity(0.30);
            c.list_hover = self.strip;
            c.list_active = self.selection;
            c.title_bar = self.rail;
            c.title_bar_border = self.line;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_focus_keeps_text_legible_in_each_preset() {
        for theme in ThemeChoice::ALL {
            let p = Palette::from(theme.colors(Colors::default()));
            assert_ne!(p.focused_path, p.strip);
            assert_ne!(p.focused_selection, p.retained_selection);
            assert_eq!(p.focus_accent, p.accent);
            assert!(contrast(p.focus_accent.into(), p.focused_path.into()) >= 4.5);
            for fill in [p.focused_selection, p.retained_selection] {
                assert!(contrast(p.ink.into(), fill.into()) >= 4.5);
            }
        }
    }

    #[test]
    fn style_changes_seams_without_replacing_theme_colors() {
        for choice in ThemeChoice::ALL {
            let mut appearance = Appearance {
                style: UiStyle::Classic,
                choice,
                ..Default::default()
            };
            let classic = Palette::for_appearance(&appearance);
            assert_eq!(classic.frame(), classic.canvas);
            appearance.style = UiStyle::Modern;
            let modern = Palette::for_appearance(&appearance);
            assert_ne!(modern.frame(), modern.canvas);
            assert_eq!(modern.canvas, classic.canvas);
            assert_eq!(modern.accent, classic.accent);
            assert!(contrast(modern.ink.into(), modern.frame().into()) >= 4.5);
        }
    }

    #[test]
    fn matching_custom_background_and_accent_still_show_focus() {
        let p = Palette::from(Colors::new(0xffffff, 0x222222, 0xffffff, 0x357294));
        assert_eq!(p.focus_accent, p.ink);
        assert_ne!(p.focused_path, p.canvas);
        assert_ne!(p.focused_selection, p.retained_selection);
    }
}
