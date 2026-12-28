use super::*;

// GPUI tints the alpha mask with the theme color. Keep the same silhouette
// at every size and vary the stroke in the 24-unit view box.
macro_rules! folder_svg {
    ($stroke:literal, $fill:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">
            <path fill="black" stroke="black" stroke-linejoin="round" stroke-width=""#,
            $stroke, r#"" fill-opacity=""#, $fill,
            r#"" d="M2.1 18.3V5.8a2 2 0 0 1 2-2h4.1c.9 0 1.35.24 1.88.91l1.42 1.8c.38.48.86.64 1.47.64h6.93a2 2 0 0 1 2 2v9.15a2 2 0 0 1-2 2H4.1a2 2 0 0 1-2-2Z"/>
            </svg>"#
        ).as_bytes()
    };
}

fn folder(edge: f32) -> &'static [u8] {
    match edge {
        // 1.67, 2, 2.5 and 3 logical pixels in the four grid sizes.
        32. => folder_svg!(1.25, 0.12),
        64. => folder_svg!(0.75, 0.12),
        96. => folder_svg!(0.625, 0.12),
        144. => folder_svg!(0.5, 0.12),
        17. => folder_svg!(1.8, 0.12),
        _ => folder_svg!(2, 0),
    }
}

pub(crate) fn glyph(name: &'static str, edge: f32, color: Hsla) -> Svg {
    let image = match name {
        "folder" => svg().data(folder(edge)),
        _ => svg().path(format!("icons/{name}.svg")),
    };
    image.size(px(edge)).flex_shrink_0().text_color(color)
}

pub(super) fn file_mark(
    dir: bool,
    extension: Option<&str>,
    colors: Palette,
) -> (&'static str, Hsla) {
    if dir {
        return ("folder", colors.folder);
    }
    match extension.unwrap_or_default() {
        "RS" | "JS" | "MJS" | "CJS" | "JSX" | "TS" | "TSX" | "PY" | "HTML" | "CSS" | "JSON"
        | "TOML" | "YAML" | "YML" | "SH" | "GO" | "C" | "H" | "CPP" | "JAVA" | "SWIFT" | "XML"
        | "SQL" | "VUE" => ("file-code", colors.code),
        ext if crate::image_preview::supported(ext) => ("file-image", colors.image),
        "ZIP" | "GZ" | "TAR" | "TGZ" | "7Z" | "RAR" | "XZ" | "BZ2" => {
            ("file-archive", colors.folder)
        }
        "MD" | "TXT" | "RTF" | "PDF" | "DOC" | "DOCX" | "CSV" | "LOG" => {
            ("file-text", colors.document)
        }
        _ => ("file", colors.secondary),
    }
}

pub(crate) fn path_glyph(path: &Path, dir: bool, edge: f32, colors: Palette) -> Svg {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_uppercase);
    let (name, color) = file_mark(dir, ext.as_deref(), colors);
    glyph(name, edge, color)
}

#[cfg(test)]
mod tests {
    use super::{IconSize, Palette, file_mark, folder};
    use resvg::{tiny_skia, usvg};

    #[test]
    fn folder_masks_keep_translucent_interiors_at_all_file_sizes() {
        for edge in std::iter::once(17.).chain(IconSize::ALL.map(IconSize::edge)) {
            let tree = usvg::Tree::from_data(folder(edge), &usvg::Options::default()).unwrap();
            let size = edge as u32 * 2;
            let mut bitmap = tiny_skia::Pixmap::new(size, size).unwrap();
            let scale = size as f32 / tree.size().width();
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut bitmap.as_mut(),
            );
            let alpha = |x| bitmap.pixel(x, size / 2).unwrap().alpha();
            assert_eq!(alpha(0), 0);
            assert!((29..=32).contains(&alpha(size / 2)));
            let stroke = (0..size / 2).filter(|&x| alpha(x) > 128).count();
            assert!(
                (2..=6).contains(&stroke),
                "{edge}px folder outline is {stroke} physical pixels"
            );
        }
    }

    #[test]
    fn file_marks_distinguish_types_and_prioritize_folders() {
        let colors = Palette::from(crate::theme::Colors::default());
        for (ext, name) in [
            ("MJS", "file-code"),
            ("JSON", "file-code"),
            ("SVG", "file-image"),
            ("TGZ", "file-archive"),
            ("MD", "file-text"),
            ("UNKNOWN", "file"),
        ] {
            assert_eq!(file_mark(false, Some(ext), colors).0, name);
            assert_eq!(file_mark(true, Some(ext), colors).0, "folder");
        }
        assert_eq!(file_mark(false, None, colors).0, "file");
    }
}
