use super::*;
use cpui::Theme;
use filedeck_core::theme::UiStyle;
#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color,
    pub ink: Color,
    pub accent: Color,
    pub folder: Color,
    pub rail: Color,
    pub strip: Color,
    pub line: Color,
    pub secondary: Color,
    pub meta: Color,
    pub muted: Color,
    pub frame: Color,
    pub focused: Color,
    pub retained: Color,
    pub path: Color,
    pub code: Color,
    pub image: Color,
    pub doc: Color,
    pub warning: Color,
    pub age: [Color; 6],
    pub modern: bool,
    pub dark: bool,
    pub nav: f32,
    pub files: f32,
    pub ui: f32,
    pub preview: f32,
}
impl Palette {
    pub fn new(settings: &Settings) -> Self {
        let a = &settings.appearance;
        let colors = a.choice.colors(a.custom);
        let [canvas, ink, accent, folder] =
            [colors.background, colors.text, colors.accent, colors.folder]
                .map(|v| Color::hex(v.rgb()));
        let luma = |c: Color| {
            let f = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            f(c.r) * 0.2126 + f(c.g) * 0.7152 + f(c.b) * 0.0722
        };
        let dark = luma(canvas) < 0.179;
        let contrast = |c| {
            let x = luma(c) + 0.05;
            let y = luma(canvas) + 0.05;
            x.max(y) / x.min(y)
        };
        let accent = if contrast(accent) < 4.5 && contrast(ink) > contrast(accent) {
            ink
        } else {
            accent
        };
        let tint = |opacity| canvas.mix(ink, opacity);
        let modern = a.style == UiStyle::Modern;
        let frame = if !modern {
            tint(0.15)
        } else if canvas.r.max(canvas.g).max(canvas.b) < 0.06 {
            tint(0.065)
        } else {
            canvas.mix(Color::hex(0), if dark { 0.32 } else { 0.075 })
        };
        let [code, image, doc, warning] = if dark {
            [0x90c2c7, 0xb2a0d0, 0x9cbacc, 0xe8b56d]
        } else {
            [0x276d70, 0x75518b, 0x436681, 0x995916]
        }
        .map(Color::hex);
        let age = [0xdb7659, 0xc49b38, 0x77ae64, 0x4aa799, 0x5b97cd, 0x9a7abd]
            .map(|v| canvas.mix(Color::hex(v), if dark { 0.4 } else { 0.26 }));
        let f = &settings.fonts;
        use filedeck_core::fonts::*;
        let valid = |size: Option<u8>, max, default| {
            size.filter(|n| (10..=max).contains(n)).unwrap_or(default)
        };
        let ui = valid(f.ui.size, UI_MAX, BASE_SIZE);
        Self {
            canvas,
            ink,
            accent,
            folder,
            rail: tint(0.03),
            strip: tint(0.065),
            line: tint(0.15),
            secondary: tint(0.78),
            meta: tint(0.70),
            muted: tint(0.65),
            frame,
            focused: canvas.mix(accent, 0.22),
            retained: tint(0.11),
            path: canvas.mix(accent, 0.10),
            code,
            image,
            doc,
            warning,
            age,
            modern,
            dark,
            nav: valid(f.navigation.size, NAV_MAX, ui) as f32,
            files: valid(f.files.size, FILE_MAX, ui) as f32,
            ui: ui as f32,
            preview: valid(f.preview.size, PREVIEW_MAX, PREVIEW_SIZE) as f32,
        }
    }
    // Let the window clear the gaps between panes. A full-sized background
    // container would repaint this layer behind every scrolling list.
    pub fn window_theme(self) -> Theme {
        let mut theme = self.theme();
        theme.background = self.frame;
        theme
    }
    pub fn theme(self) -> Theme {
        let mut theme = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        }
        .with_font_size(self.ui)
        .with_radius(7)
        .with_accent(self.accent);
        theme.background = self.canvas;
        theme.surface = self.rail;
        theme.foreground = self.ink;
        theme.muted = self.strip;
        theme.muted_foreground = self.muted;
        theme.border = self.line;
        theme.secondary = self.strip;
        theme.secondary_foreground = self.ink;
        theme
    }
    pub fn gap(self) -> f32 {
        if self.modern { 6. } else { 2. }
    }
    pub fn radius(self) -> f32 {
        if self.modern { 11. } else { 0. }
    }
    pub fn tab_height(self) -> f32 {
        if self.modern { 40. } else { 36. }
    }
    pub fn selected(self, active: bool) -> Color {
        if active { self.focused } else { self.retained }
    }
    pub fn glyph(self, e: &Entry) -> (Icon, Color) {
        if e.unavailable {
            return (Icon::Alert, self.warning);
        }
        if e.dir {
            return (Icon::Folder, self.folder);
        }
        match e.extension.as_deref().unwrap_or_default() {
            ext if filedeck_core::image_preview::supported(ext) => (Icon::FileImage, self.image),
            "RS" | "JS" | "MJS" | "CJS" | "TSX" | "JSX" | "H" | "SQL" | "XML" | "VUE" | "SWIFT"
            | "TS" | "CSS" | "HTML" | "PY" | "GO" | "JAVA" | "C" | "CPP" | "JSON" | "TOML"
            | "SH" | "YAML" | "YML" => (Icon::FileCode, self.code),
            "ZIP" | "TAR" | "GZ" | "7Z" | "RAR" | "TGZ" | "XZ" | "BZ2" => {
                (Icon::FileArchive, self.folder)
            }
            "PDF" | "TXT" | "MD" | "DOCX" | "DOC" | "RTF" | "CSV" | "LOG" => {
                (Icon::FileText, self.doc)
            }
            _ => (Icon::File, self.secondary),
        }
    }
}
pub fn tag_color(tag: Tag) -> Color {
    Color::hex(
        [
            0xf45656, 0xff943b, 0xf5c52b, 0x38bf72, 0x388afa, 0xad65e8, 0x96969c,
        ][tag as usize],
    )
}
