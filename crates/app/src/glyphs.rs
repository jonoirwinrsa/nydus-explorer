#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }

    #[test]
    fn every_drawn_glyph_exists_in_the_default_fonts() {
        let h = egui_kittest::Harness::new_ui(|_ui| {});
        let ctx = h.ctx.clone();
        let font = egui::FontId::proportional(12.0);
        let mut files = Vec::new();
        sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let missing: BTreeSet<char> = files
            .iter()
            .flat_map(|s| s.chars())
            .filter(|c| !c.is_ascii() && !ctx.fonts_mut(|f| f.has_glyph(&font, *c)))
            .collect();
        assert!(
            missing.is_empty(),
            "glyphs missing from the default fonts: {missing:?}"
        );
    }
}
