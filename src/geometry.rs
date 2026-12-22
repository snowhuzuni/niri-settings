//! Anordnung der Bildschirme in logischen Pixeln.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    fn r(&self) -> i32 {
        self.x + self.w
    }
    fn b(&self) -> i32 {
        self.y + self.h
    }
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.r() && o.x < self.r() && self.y < o.b() && o.y < self.b()
    }
    /// Gemeinsame Kante, über die der Zeiger wandern kann.
    pub fn touches(&self, o: &Rect) -> bool {
        let v = self.y < o.b() && o.y < self.b();
        let h = self.x < o.r() && o.x < self.r();
        (v && (self.r() == o.x || o.r() == self.x)) || (h && (self.b() == o.y || o.b() == self.y))
    }
}

/// Logische Größe wie in niri: gerundet nach Skalierung und Drehung.
pub fn logical_size(w: i32, h: i32, scale: f64, transform: &str) -> (i32, i32) {
    let s = (scale * 120.).round() / 120.;
    let f = |v: i32| (v as f64 / s).round() as i32;
    if transform.ends_with("90") || transform.ends_with("270") { (f(h), f(w)) } else { (f(w), f(h)) }
}

/// Automatische Skalierung wie in niri (übernommen aus utils/scale.rs).
pub fn guess_scale(phys: Option<(i32, i32)>, w: i32, h: i32) -> f64 {
    let Some((pw, ph)) = phys.filter(|p| p.0 > 0 && p.1 > 0) else { return 1. };
    let diag = ((pw * pw + ph * ph) as f64).sqrt() / 25.4;
    let target = if diag < 20. { 135. } else { 110. };
    let perfect = ((w as f64).powi(2) + (h as f64).powi(2)).sqrt() / diag / target;
    (4..=16)
        .map(|x| x as f64 / 4.)
        .filter(|s| (w as f64 / s).round() * (h as f64 / s).round() >= 800. * 480.)
        .min_by(|a, b| (a - perfect).abs().total_cmp(&(b - perfect).abs()))
        .unwrap_or(1.)
}

/// Beim Ziehen an Kanten und Mitten einrasten.
pub fn snap(mut m: Rect, others: &[Rect], dist: i32) -> Rect {
    let best = |v: i32, c: &[i32]| c.iter().copied().filter(|x| (x - v).abs() < dist).min_by_key(|x| (x - v).abs()).unwrap_or(v);
    let xs: Vec<i32> = others.iter().flat_map(|o| [o.r(), o.x - m.w, o.x, o.r() - m.w, o.x + (o.w - m.w) / 2]).collect();
    let ys: Vec<i32> = others.iter().flat_map(|o| [o.b(), o.y - m.h, o.y, o.b() - m.h, o.y + (o.h - m.h) / 2]).collect();
    m.x = best(m.x, &xs);
    m.y = best(m.y, &ys);
    m
}

/// `m` so wenig wie möglich verschieben, dass er nichts überdeckt und einen anderen berührt.
pub fn attach(m: Rect, others: &[Rect]) -> Rect {
    let good = |r: &Rect| !others.iter().any(|o| o.overlaps(r)) && others.iter().any(|o| o.touches(r));
    if others.is_empty() || good(&m) {
        return m;
    }
    let mut c = vec![];
    for o in others {
        // Entlang der Kante verschieben, aber mindestens ein Stück gemeinsame Kante lassen.
        let keep = |lo: i32, len: i32, size: i32, v: i32| {
            let k = (len.min(size) / 4).max(1);
            v.clamp(lo - size + k, lo + len - k)
        };
        let ys: Vec<i32> = others.iter().flat_map(|p| [p.y, p.b(), p.y - m.h]).chain([keep(o.y, o.h, m.h, m.y)]).collect();
        let xs: Vec<i32> = others.iter().flat_map(|p| [p.x, p.r(), p.x - m.w]).chain([keep(o.x, o.w, m.w, m.x)]).collect();
        for y in ys {
            c.push(Rect { x: o.r(), y, ..m });
            c.push(Rect { x: o.x - m.w, y, ..m });
        }
        for x in xs {
            c.push(Rect { y: o.b(), x, ..m });
            c.push(Rect { y: o.y - m.h, x, ..m });
        }
    }
    let d = |r: &Rect| ((r.x - m.x) as i64).pow(2) + ((r.y - m.y) as i64).pow(2);
    c.into_iter().filter(good).min_by_key(d).unwrap_or_else(|| {
        let x = others.iter().map(Rect::r).max().unwrap_or(0);
        Rect { x, y: others[0].y, ..m }
    })
}

/// Linke obere Ecke der ganzen Anordnung auf 0,0 setzen.
pub fn normalize(r: &mut [Rect]) {
    let (x, y) = (r.iter().map(|r| r.x).min().unwrap_or(0), r.iter().map(|r| r.y).min().unwrap_or(0));
    for r in r {
        r.x -= x;
        r.y -= y;
    }
}

/// Anordnung reparieren: von links oben nach rechts unten jeden an die schon platzierten anlegen.
pub fn repair(rects: &mut [Rect]) {
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by_key(|&i| (rects[i].x, rects[i].y));
    let mut done: Vec<Rect> = vec![];
    for i in order {
        rects[i] = attach(rects[i], &done);
        done.push(rects[i]);
    }
    normalize(rects);
}

/// Bildschirm `i` ändert seine Größe: Nachbarn rechts und darunter rücken mit.
pub fn resize(rects: &mut [Rect], i: usize, w: i32, h: i32) {
    let old = rects[i];
    for (k, r) in rects.iter_mut().enumerate() {
        if k != i {
            if r.x >= old.r() {
                r.x += w - old.w;
            } else if r.y >= old.b() {
                r.y += h - old.h;
            }
        }
    }
    rects[i] = Rect { w, h, ..old };
    repair(rects);
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    fn valid(v: &[Rect]) {
        for (i, a) in v.iter().enumerate() {
            assert!(v.iter().enumerate().all(|(k, b)| k == i || !a.overlaps(b)), "{v:?}");
            assert!(v.len() == 1 || v.iter().enumerate().any(|(k, b)| k != i && a.touches(b)), "{v:?}");
        }
        assert_eq!(v.iter().map(|r| r.x).min(), Some(0));
        assert_eq!(v.iter().map(|r| r.y).min(), Some(0));
    }
    #[test]
    fn sizes() {
        assert_eq!(logical_size(3840, 2160, 1.5, "normal"), (2560, 1440));
        assert_eq!(logical_size(1920, 1080, 1.0, "flipped-90"), (1080, 1920));
        assert_eq!(logical_size(1920, 1080, 1.25, "180"), (1536, 864));
        for (p, w, h, s) in [((65, 129), 720, 1440, 1.5), ((290, 180), 3840, 2400, 2.5), ((598, 336), 3840, 2160, 1.5), ((309, 174), 1920, 1080, 1.25), ((509, 286), 1920, 1080, 1.)] {
            assert_eq!(guess_scale(Some(p), w, h), s, "{p:?}");
        }
    }
    #[test]
    fn attach_never_overlaps() {
        let o = [r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440), r(0, 1080, 1080, 1920)];
        for x in (-4000..6000).step_by(370) {
            for y in (-3000..4000).step_by(290) {
                let m = attach(r(x, y, 1600, 900), &o);
                assert!(o.iter().all(|b| !b.overlaps(&m)) && o.iter().any(|b| b.touches(&m)), "{x},{y} -> {m:?}");
            }
        }
    }
    #[test]
    fn resizing_keeps_order() {
        let mut v = [r(0, 0, 1920, 1080), r(1920, 0, 2560, 1440), r(4480, 0, 1920, 1080)];
        resize(&mut v, 1, 1707, 960);
        valid(&v);
        assert_eq!((v[1].x, v[2].x), (1920, 3627));
        resize(&mut v, 0, 1080, 1920);
        valid(&v);
        assert_eq!(v[1].x, 1080);
    }
    #[test]
    fn repair_fixes_everything() {
        let mut v = [r(0, 0, 1920, 1080), r(0, 0, 1920, 1080), r(9000, 500, 800, 600)];
        repair(&mut v);
        valid(&v);
        let mut v = [r(-500, 300, 1920, 1080)];
        repair(&mut v);
        assert_eq!(v[0], r(0, 0, 1920, 1080));
    }
    #[test]
    fn snapping() {
        assert_eq!(snap(r(1900, 12, 1000, 500), &[r(0, 0, 1920, 1080)], 40), r(1920, 0, 1000, 500));
    }
}
