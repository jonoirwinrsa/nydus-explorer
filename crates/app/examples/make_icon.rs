use image::{imageops, Rgba, RgbaImage};

const SIZE: u32 = 1024;
const BODY: f32 = 824.0 / 1024.0;
const CORNER_N: f32 = 2.0;
const CORNER: f32 = 185.0 / 824.0;
const SHADOW_OFFSET: f32 = 10.0 / 1024.0;
const SHADOW_BLUR: f32 = 18.0 / 1024.0;
const SHADOW_ALPHA: f32 = 0.35;
const GAP: f32 = 0.025;

type Rgb = [f32; 3];

fn hex(v: u32) -> Rgb {
    [
        ((v >> 16) & 255) as f32,
        ((v >> 8) & 255) as f32,
        (v & 255) as f32,
    ]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

struct Shape {
    min: (f32, f32),
    max: (f32, f32),
    radius: f32,
}

impl Shape {
    fn coverage(&self, x: f32, y: f32) -> f32 {
        let c = ((self.min.0 + self.max.0) / 2.0, (self.min.1 + self.max.1) / 2.0);
        let h = ((self.max.0 - self.min.0) / 2.0, (self.max.1 - self.min.1) / 2.0);
        let q = (
            (x - c.0).abs() - h.0 + self.radius,
            (y - c.1).abs() - h.1 + self.radius,
        );
        let outside = (q.0.max(0.0).powi(2) + q.1.max(0.0).powi(2)).sqrt();
        let d = outside + q.0.max(q.1).min(0.0) - self.radius;
        (0.5 - d).clamp(0.0, 1.0)
    }
}

struct AppShape {
    center: (f32, f32),
    half: f32,
}

impl AppShape {
    fn distance(&self, x: f32, y: f32) -> f32 {
        let r = self.half * 2.0 * CORNER;
        let ax = (x - self.center.0).abs() - self.half + r;
        let ay = (y - self.center.1).abs() - self.half + r;
        let (qx, qy) = (ax.max(0.0), ay.max(0.0));
        (qx.powf(CORNER_N) + qy.powf(CORNER_N)).powf(1.0 / CORNER_N) + ax.max(ay).min(0.0) - r
    }

    fn coverage(&self, x: f32, y: f32) -> f32 {
        (0.5 - self.distance(x, y)).clamp(0.0, 1.0)
    }
}

struct Tile {
    rect: (f32, f32, f32, f32),
    color: Rgb,
}

fn split(rect: (f32, f32, f32, f32), cells: &[(f32, f32, f32, f32)], shades: &[Rgb], gap: f32) -> Vec<Tile> {
    let (x0, y0, x1, y1) = rect;
    let (w, h) = (x1 - x0, y1 - y0);
    cells
        .iter()
        .zip(shades)
        .map(|(c, s)| Tile {
            rect: (
                x0 + c.0 * w + gap / 2.0,
                y0 + c.1 * h + gap / 2.0,
                x0 + c.2 * w - gap / 2.0,
                y0 + c.3 * h - gap / 2.0,
            ),
            color: *s,
        })
        .collect()
}

fn tiles() -> Vec<Tile> {
    let blue = hex(0x82aaff);
    let blue_light = mix(blue, hex(0xffffff), 0.28);
    let blue_deep = mix(blue, hex(0x011627), 0.22);
    let layout: [((f32, f32, f32, f32), Rgb); 5] = [
        ((0.56, 0.0, 1.0, 0.30), hex(0xc792ea)),
        ((0.56, 0.30, 1.0, 0.62), hex(0xffeb95)),
        ((0.56, 0.62, 1.0, 1.0), hex(0x22da6e)),
        ((0.0, 0.62, 0.30, 1.0), hex(0x7fdbca)),
        ((0.30, 0.62, 0.56, 1.0), hex(0xef5350)),
    ];
    let mut out: Vec<Tile> = layout
        .iter()
        .map(|(r, c)| Tile {
            rect: (r.0 + GAP / 2.0, r.1 + GAP / 2.0, r.2 - GAP / 2.0, r.3 - GAP / 2.0),
            color: *c,
        })
        .collect();
    out.extend(split(
        (0.0, 0.0, 0.56, 0.62),
        &[
            (0.0, 0.0, 0.5, 1.0),
            (0.5, 0.0, 1.0, 0.5),
            (0.5, 0.5, 0.75, 1.0),
            (0.75, 0.5, 1.0, 1.0),
        ],
        &[blue, blue_light, blue_deep, blue],
        GAP,
    ));
    out
}

fn render() -> RgbaImage {
    let size = SIZE as f32;
    let side = size * BODY;
    let margin = (size - side) / 2.0;
    let body = AppShape {
        center: (size / 2.0, size / 2.0),
        half: side / 2.0,
    };
    let shadow = AppShape {
        center: (size / 2.0, size / 2.0 + size * SHADOW_OFFSET),
        half: side / 2.0,
    };
    let blur = size * SHADOW_BLUR;
    let pad = side * 0.13;
    let area = side - 2.0 * pad;
    let origin = margin + pad;
    let tile_radius = area * 0.045;
    let shapes: Vec<(Shape, Rgb)> = tiles()
        .into_iter()
        .map(|t| {
            let s = Shape {
                min: (origin + t.rect.0 * area, origin + t.rect.1 * area),
                max: (origin + t.rect.2 * area, origin + t.rect.3 * area),
                radius: tile_radius,
            };
            (s, t.color)
        })
        .collect();
    let top = hex(0x0b2942);
    let bottom = hex(0x011627);
    let mut img = RgbaImage::new(SIZE, SIZE);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let alpha = body.coverage(x, y);
            let shade = SHADOW_ALPHA * (1.0 - (shadow.distance(x, y) / blur).clamp(0.0, 1.0)).powi(2);
            if alpha <= 0.0 {
                if shade > 0.0 {
                    img.put_pixel(px, py, Rgba([0, 0, 0, (shade * 255.0).round() as u8]));
                }
                continue;
            }
            let t = ((y - margin) / side).clamp(0.0, 1.0);
            let mut c = mix(top, bottom, t);
            for (s, col) in &shapes {
                let cov = s.coverage(x, y);
                if cov > 0.0 {
                    c = mix(c, *col, cov);
                }
            }
            img.put_pixel(
                px,
                py,
                Rgba([
                    c[0].round() as u8,
                    c[1].round() as u8,
                    c[2].round() as u8,
                    ((alpha + shade * (1.0 - alpha)) * 255.0).round() as u8,
                ]),
            );
        }
    }
    img
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir).expect("create assets dir");
    let full = render();
    full.save(dir.join("icon.png")).expect("write icon.png");
    imageops::resize(&full, 256, 256, imageops::FilterType::Lanczos3)
        .save(dir.join("icon-256.png"))
        .expect("write icon-256.png");
}
