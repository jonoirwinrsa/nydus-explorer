use egui::{CornerRadius, Frame, Margin, RichText, Ui};
use ne_model::Image;

use crate::data::Loaded;
use crate::help;
use crate::logic;
use crate::theme;

pub fn show(ui: &mut Ui, loaded: &Loaded) {
    let img: &Image = &loaded.image;
    let a = &loaded.analysis;
    let saved = a.dedup.logical_bytes.saturating_sub(a.dedup.unique_bytes);
    let pct = if a.dedup.logical_bytes > 0 {
        100.0 * saved as f64 / a.dedup.logical_bytes as f64
    } else {
        0.0
    };
    use help::summary as s;
    let items: Vec<(&str, String, &str)> = vec![
        ("RAFS", format!("{:?}", img.rafs_version), s::RAFS),
        ("Compressor", img.compressor.clone(), s::COMPRESSOR),
        ("Digester", img.digester.clone(), s::DIGESTER),
        (
            "Chunk size",
            logic::format_bytes(img.chunk_size as u64),
            s::CHUNK_SIZE,
        ),
        (
            "Files",
            logic::format_count(loaded.files(ne_model::ROOT)),
            s::FILES,
        ),
        (
            "Total size",
            logic::format_bytes(loaded.size(ne_model::ROOT)),
            s::TOTAL,
        ),
        ("Blobs", img.blobs.len().to_string(), s::BLOBS),
        (
            "Compressed",
            logic::format_bytes(loaded.derived.compressed_total),
            s::COMPRESSED,
        ),
        (
            "Dedup savings",
            format!("{} ({pct:.1}%)", logic::format_bytes(saved)),
            s::DEDUP,
        ),
        (
            "Prefetch",
            format!(
                "{} · {}",
                logic::format_count(img.prefetch.len() as u64),
                logic::format_bytes(a.prefetch_bytes)
            ),
            s::PREFETCH,
        ),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for (k, v, text) in items {
            let card = Frame::new()
                .fill(theme::CARD)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        let key = ui.add(
                            egui::Label::new(RichText::new(k).size(11.0).color(theme::TEXT_DIM))
                                .selectable(false),
                        );
                        help::dotted_underline(ui, key.rect, false);
                        ui.label(RichText::new(v).size(14.0).strong());
                    });
                });
            help::explain(card.response, text);
        }
    });
}
