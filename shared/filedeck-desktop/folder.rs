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

pub fn folder(edge: f32) -> &'static [u8] {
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
