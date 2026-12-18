use egui::Color32;

pub const BG: Color32 = Color32::from_rgb(0x01, 0x16, 0x27);
pub const PANEL: Color32 = Color32::from_rgb(0x0b, 0x29, 0x42);
pub const CARD: Color32 = Color32::from_rgb(0x0e, 0x2a, 0x47);
pub const BORDER: Color32 = Color32::from_rgb(0x1d, 0x3b, 0x53);
pub const HOVER: Color32 = Color32::from_rgb(0x14, 0x38, 0x5a);
pub const PRESSED: Color32 = Color32::from_rgb(0x1a, 0x48, 0x72);
pub const STRIPE: Color32 = Color32::from_rgb(0x05, 0x1e, 0x33);
pub const SELECTION: Color32 = Color32::from_rgb(0x09, 0x3b, 0x5e);
pub const ERROR_BG: Color32 = Color32::from_rgb(0x3a, 0x1c, 0x2e);

pub const TEXT: Color32 = Color32::from_rgb(0xcc, 0xcc, 0xcc);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8d, 0xa3, 0xb8);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x5f, 0x7e, 0x97);
pub const WHITE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

pub const ACCENT: Color32 = Color32::from_rgb(0x82, 0xaa, 0xff);
pub const MAGENTA: Color32 = Color32::from_rgb(0xc7, 0x92, 0xea);
pub const CYAN: Color32 = Color32::from_rgb(0x21, 0xc7, 0xa8);
pub const YELLOW: Color32 = Color32::from_rgb(0xc5, 0xe4, 0x78);
pub const BRIGHT_YELLOW: Color32 = Color32::from_rgb(0xff, 0xeb, 0x95);
pub const BRIGHT_CYAN: Color32 = Color32::from_rgb(0x7f, 0xdb, 0xca);
pub const WARN: Color32 = Color32::from_rgb(0xef, 0x53, 0x50);
pub const OK: Color32 = Color32::from_rgb(0x22, 0xda, 0x6e);

pub const ACCENTS: [Color32; 7] = [ACCENT, BRIGHT_YELLOW, MAGENTA, OK, BRIGHT_CYAN, WARN, YELLOW];

pub const DIR: Color32 = Color32::from_rgb(0x16, 0x34, 0x4d);
pub const DIR_HEADER: Color32 = BORDER;
pub const TILE_DIM: Color32 = Color32::from_rgb(0x0f, 0x2e, 0x48);
pub const TILE_UNIQUE: Color32 = Color32::from_rgb(0x1f, 0x42, 0x60);
pub const TREEMAP_BG: Color32 = Color32::from_rgb(0x00, 0x10, 0x1e);

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn accent(i: usize) -> Color32 {
    let base = ACCENTS[i % ACCENTS.len()];
    let round = (i / ACCENTS.len()) % 3;
    mix(base, BG, 0.2 * round as f32)
}

pub fn faint(c: Color32) -> Color32 {
    mix(BG, c, 0.28)
}
