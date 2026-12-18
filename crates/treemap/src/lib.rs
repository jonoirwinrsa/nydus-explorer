#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn squarify(weights: &[f64], bounds: Rect) -> Vec<Rect> {
    let origin = Rect {
        x: bounds.x,
        y: bounds.y,
        w: 0.0,
        h: 0.0,
    };
    let mut out = vec![origin; weights.len()];

    let mut order: Vec<usize> = (0..weights.len())
        .filter(|&i| weights[i].is_finite() && weights[i] > 0.0)
        .collect();
    let total: f64 = order.iter().map(|&i| weights[i]).sum();
    let (bw, bh) = (bounds.w as f64, bounds.h as f64);
    let positive = |v: f64| v.is_finite() && v > 0.0;
    if order.is_empty() || !positive(total) || !positive(bw) || !positive(bh) {
        return out;
    }
    order.sort_by(|&a, &b| weights[b].total_cmp(&weights[a]));

    let scale = bw * bh / total;
    let areas: Vec<f64> = order.iter().map(|&i| weights[i] * scale).collect();

    let (mut x, mut y, mut w, mut h) = (bounds.x as f64, bounds.y as f64, bw, bh);
    let mut start = 0;
    while start < areas.len() {
        let side = w.min(h);
        let side2 = side * side;
        let worst = |sum: f64, max: f64, min: f64| (side2 * max / (sum * sum)).max(sum * sum / (side2 * min));

        let mut end = start + 1;
        let mut sum = areas[start];
        let (mut max, mut min) = (areas[start], areas[start]);
        let mut current = worst(sum, max, min);
        while end < areas.len() {
            let a = areas[end];
            let (nsum, nmax, nmin) = (sum + a, max.max(a), min.min(a));
            let next = worst(nsum, nmax, nmin);
            if next > current {
                break;
            }
            sum = nsum;
            max = nmax;
            min = nmin;
            current = next;
            end += 1;
        }

        let last = end == areas.len();
        if w >= h {
            let rw = if last { w } else { (sum / h).min(w) };
            let mut cy = y;
            for k in start..end {
                let rh = if k + 1 == end { y + h - cy } else { areas[k] / rw };
                out[order[k]] = Rect {
                    x: x as f32,
                    y: cy as f32,
                    w: rw as f32,
                    h: rh.max(0.0) as f32,
                };
                cy += rh;
            }
            x += rw;
            w -= rw;
        } else {
            let rh = if last { h } else { (sum / w).min(h) };
            let mut cx = x;
            for k in start..end {
                let rw = if k + 1 == end { x + w - cx } else { areas[k] / rh };
                out[order[k]] = Rect {
                    x: cx as f32,
                    y: y as f32,
                    w: rw.max(0.0) as f32,
                    h: rh as f32,
                };
                cx += rw;
            }
            y += rh;
            h -= rh;
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-2;

    fn b(w: f32, h: f32) -> Rect {
        Rect {
            x: 10.0,
            y: 20.0,
            w,
            h,
        }
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }

        fn weight(&mut self) -> f64 {
            (self.next() % 1000) as f64 + 1.0
        }
    }

    fn inside(r: &Rect, bounds: &Rect) -> bool {
        r.x >= bounds.x - EPS
            && r.y >= bounds.y - EPS
            && r.x + r.w <= bounds.x + bounds.w + EPS
            && r.y + r.h <= bounds.y + bounds.h + EPS
    }

    fn overlap(a: &Rect, b: &Rect) -> f32 {
        let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        if w > 0.0 && h > 0.0 {
            w * h
        } else {
            0.0
        }
    }

    #[test]
    fn empty_input() {
        assert!(squarify(&[], b(100.0, 100.0)).is_empty());
    }

    #[test]
    fn length_matches() {
        let w = [3.0, 0.0, 1.0, f64::NAN, -2.0, 5.0];
        assert_eq!(squarify(&w, b(100.0, 50.0)).len(), w.len());
    }

    #[test]
    fn single_fills_bounds() {
        let bounds = b(320.0, 200.0);
        let r = squarify(&[7.0], bounds);
        assert_eq!(r.len(), 1);
        assert!((r[0].x - bounds.x).abs() < EPS);
        assert!((r[0].y - bounds.y).abs() < EPS);
        assert!((r[0].w - bounds.w).abs() < EPS);
        assert!((r[0].h - bounds.h).abs() < EPS);
    }

    #[test]
    fn all_zero_weights() {
        let bounds = b(100.0, 100.0);
        let r = squarify(&[0.0, 0.0, f64::NAN], bounds);
        assert_eq!(r.len(), 3);
        for q in r {
            assert_eq!(q.w, 0.0);
            assert_eq!(q.h, 0.0);
            assert_eq!(q.x, bounds.x);
            assert_eq!(q.y, bounds.y);
        }
    }

    #[test]
    fn invalid_weights_are_zero_rects_at_origin() {
        let bounds = b(100.0, 100.0);
        let r = squarify(&[4.0, 0.0, -1.0, f64::NAN, 4.0], bounds);
        for i in [1, 2, 3] {
            assert_eq!(
                r[i],
                Rect {
                    x: bounds.x,
                    y: bounds.y,
                    w: 0.0,
                    h: 0.0
                }
            );
        }
        let total: f32 = r.iter().map(|q| q.w * q.h).sum();
        assert!((total - 10000.0).abs() < 1.0);
    }

    #[test]
    fn equal_weights_reasonable_aspect() {
        let r = squarify(
            &[1.0; 6],
            Rect {
                x: 0.0,
                y: 0.0,
                w: 600.0,
                h: 400.0,
            },
        );
        for q in r {
            let a = (q.w / q.h).max(q.h / q.w);
            assert!(a < 2.0, "aspect {a}");
        }
    }

    #[test]
    fn preserves_input_order() {
        let r = squarify(&[1.0, 10.0, 5.0], b(100.0, 100.0));
        let areas: Vec<f32> = r.iter().map(|q| q.w * q.h).collect();
        assert!(areas[1] > areas[2] && areas[2] > areas[0]);
    }

    #[test]
    fn random_properties() {
        let mut rng = Lcg(42);
        for case in 0..50 {
            let n = 1 + (rng.next() % 40) as usize;
            let weights: Vec<f64> = (0..n)
                .map(|_| {
                    if rng.next().is_multiple_of(8) {
                        0.0
                    } else {
                        rng.weight()
                    }
                })
                .collect();
            let bounds = Rect {
                x: (rng.next() % 50) as f32,
                y: (rng.next() % 50) as f32,
                w: 50.0 + (rng.next() % 700) as f32,
                h: 50.0 + (rng.next() % 500) as f32,
            };
            let r = squarify(&weights, bounds);
            assert_eq!(r.len(), n);
            let sum: f64 = weights.iter().sum();
            let barea = (bounds.w * bounds.h) as f64;
            let mut total = 0.0f64;
            for (i, q) in r.iter().enumerate() {
                assert!(
                    inside(q, &bounds),
                    "case {case} rect {i} {q:?} outside {bounds:?}"
                );
                let area = (q.w * q.h) as f64;
                total += area;
                let expect = weights[i] / sum * barea;
                if weights[i] == 0.0 {
                    assert!(area == 0.0);
                } else {
                    assert!(
                        (area - expect).abs() / expect < 1e-3,
                        "case {case} item {i}: {area} vs {expect}"
                    );
                }
            }
            if sum > 0.0 {
                assert!((total - barea).abs() / barea < 1e-3, "case {case} total");
            }
            for i in 0..n {
                for j in (i + 1)..n {
                    let o = overlap(&r[i], &r[j]);
                    assert!(o < 0.05, "case {case}: {i} and {j} overlap by {o}");
                }
            }
        }
    }

    #[test]
    fn degenerate_bounds_do_not_panic() {
        for bounds in [b(0.0, 100.0), b(100.0, 0.0), b(0.0, 0.0)] {
            let r = squarify(&[1.0, 2.0, 3.0], bounds);
            assert_eq!(r.len(), 3);
            for q in r {
                assert!(q.w * q.h == 0.0);
                assert!(q.w.is_finite() && q.h.is_finite());
            }
        }
    }

    #[test]
    fn ten_thousand_items_fast() {
        let mut rng = Lcg(7);
        let weights: Vec<f64> = (0..10_000).map(|_| rng.weight()).collect();
        let start = std::time::Instant::now();
        let r = squarify(
            &weights,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 1920.0,
                h: 1080.0,
            },
        );
        let elapsed = start.elapsed();
        assert_eq!(r.len(), 10_000);
        assert!(elapsed.as_millis() < 50, "took {elapsed:?}");
    }
}
