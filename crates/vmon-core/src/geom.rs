//! 評価済みの幾何（点・変換・図形プリミティブ）と、その計算。

use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

pub const fn p(x: f64, y: f64) -> P {
    P { x, y }
}

#[allow(clippy::should_implement_trait)]
impl P {
    pub fn sub(self, o: P) -> P {
        p(self.x - o.x, self.y - o.y)
    }
    pub fn add(self, o: P) -> P {
        p(self.x + o.x, self.y + o.y)
    }
    pub fn scale(self, k: f64) -> P {
        p(self.x * k, self.y * k)
    }
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: P) -> f64 {
        self.sub(o).len()
    }
    pub fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: P) -> f64 {
        self.x * o.y - self.y * o.x
    }
}

/// SVG の `matrix(a b c d e f)` と同じアフィン変換。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine(pub [f64; 6]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn rotate_about(deg: f64, c: P) -> Affine {
        let (s, co) = deg.to_radians().sin_cos();
        // T(c) R T(-c)
        Affine([co, s, -s, co, c.x - co * c.x + s * c.y, c.y - s * c.x - co * c.y])
    }
    /// 縦の線 x = at で左右反転。
    pub fn mirror_x(at: f64) -> Affine {
        Affine([-1.0, 0.0, 0.0, 1.0, 2.0 * at, 0.0])
    }
    /// 横の線 y = at で上下反転。
    pub fn mirror_y(at: f64) -> Affine {
        Affine([1.0, 0.0, 0.0, -1.0, 0.0, 2.0 * at])
    }
    /// self を適用した後に o を適用する変換。
    pub fn then(self, o: Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = o.0;
        Affine([
            a2 * a + c2 * b,
            b2 * a + d2 * b,
            a2 * c + c2 * d,
            b2 * c + d2 * d,
            a2 * e + c2 * f + e2,
            b2 * e + d2 * f + f2,
        ])
    }
    pub fn apply(&self, q: P) -> P {
        let [a, b, c, d, e, f] = self.0;
        p(a * q.x + c * q.y + e, b * q.x + d * q.y + f)
    }
    pub fn inverse(&self) -> Option<Affine> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            return None;
        }
        let ia = d / det;
        let ib = -b / det;
        let ic = -c / det;
        let id = a / det;
        Some(Affine([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)]))
    }
    pub fn is_identity(&self) -> bool {
        self.0
            .iter()
            .zip(Self::IDENTITY.0.iter())
            .all(|(a, b)| (a - b).abs() < 1e-9)
    }
}

/// 評価済みの図形プリミティブ。
#[derive(Debug, Clone, PartialEq)]
pub enum Geom {
    Line { a: P, b: P },
    Polyline { pts: Vec<P>, closed: bool },
    Rect { x: f64, y: f64, w: f64, h: f64, r: f64 },
    Circle { c: P, r: f64 },
    /// 角度は度。右が 0、y 下向き座標で時計回りが正。`end > start` の向きに描く。
    Arc { c: P, r: f64, start: f64, end: f64 },
}

fn polar(c: P, r: f64, deg: f64) -> P {
    let (s, co) = deg.to_radians().sin_cos();
    p(c.x + r * co, c.y + r * s)
}

impl Geom {
    /// 名前付きの代表点（拘束・参照・ドラッグ用）。
    pub fn named_points(&self) -> Vec<(String, P)> {
        match self {
            Geom::Line { a, b } => vec![
                ("p1".into(), *a),
                ("p2".into(), *b),
                ("mid".into(), a.add(*b).scale(0.5)),
            ],
            Geom::Polyline { pts, .. } => pts
                .iter()
                .enumerate()
                .map(|(i, q)| (format!("p{i}"), *q))
                .collect(),
            Geom::Rect { x, y, w, h, .. } => vec![
                ("tl".into(), p(*x, *y)),
                ("tr".into(), p(x + w, *y)),
                ("br".into(), p(x + w, y + h)),
                ("bl".into(), p(*x, y + h)),
                ("center".into(), p(x + w / 2.0, y + h / 2.0)),
            ],
            Geom::Circle { c, .. } => vec![("center".into(), *c)],
            Geom::Arc { c, r, start, end } => vec![
                ("center".into(), *c),
                ("start".into(), polar(*c, *r, *start)),
                ("end".into(), polar(*c, *r, *end)),
                ("mid".into(), polar(*c, *r, (start + end) / 2.0)),
            ],
        }
    }

    pub fn point(&self, name: &str) -> Option<P> {
        let name = if name == "c" { "center" } else { name };
        self.named_points()
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, q)| q)
    }

    /// 派生した寸法（`@id.length` など）。
    pub fn derived_scalar(&self, name: &str) -> Option<f64> {
        match (self, name) {
            (Geom::Line { a, b }, "length") => Some(a.dist(*b)),
            (Geom::Line { a, b }, "angle") => Some((b.y - a.y).atan2(b.x - a.x).to_degrees()),
            (Geom::Rect { x, w, .. }, "right") => Some(x + w),
            (Geom::Rect { y, h, .. }, "bottom") => Some(y + h),
            (Geom::Rect { x, w, .. }, "cx") => Some(x + w / 2.0),
            (Geom::Rect { y, h, .. }, "cy") => Some(y + h / 2.0),
            (Geom::Circle { c, r } | Geom::Arc { c, r, .. }, n) => match n {
                "left" => Some(c.x - r),
                "right" => Some(c.x + r),
                "top" => Some(c.y - r),
                "bottom" => Some(c.y + r),
                "d" | "diameter" => Some(2.0 * r),
                _ => None,
            },
            _ => None,
        }
    }

    /// 円・円弧なら中心と半径。
    pub fn as_circle(&self) -> Option<(P, f64)> {
        match self {
            Geom::Circle { c, r } | Geom::Arc { c, r, .. } => Some((*c, *r)),
            _ => None,
        }
    }

    /// 線分なら 2 点。
    pub fn as_line(&self) -> Option<(P, P)> {
        match self {
            Geom::Line { a, b } => Some((*a, *b)),
            _ => None,
        }
    }

    /// 輪郭を折れ線へ近似する（表示・当たり判定用）。`tol` は許容誤差（ワールド単位）。
    /// 内側を持つ図形か（円・矩形・閉じた折れ線）。
    pub fn is_closed(&self) -> bool {
        matches!(self, Geom::Circle { .. } | Geom::Rect { .. } | Geom::Polyline { closed: true, .. })
    }

    pub fn flatten(&self, tol: f64) -> Vec<(Vec<P>, bool)> {
        match self {
            Geom::Line { a, b } => vec![(vec![*a, *b], false)],
            Geom::Polyline { pts, closed } => vec![(pts.clone(), *closed)],
            Geom::Circle { c, r } => vec![(arc_points(*c, *r, 0.0, 360.0, tol), true)],
            Geom::Arc { c, r, start, end } => {
                let (s, e) = normalized_sweep(*start, *end);
                vec![(arc_points(*c, *r, s, e, tol), false)]
            }
            Geom::Rect { x, y, w, h, r } => {
                let (x, y, w, h) = norm_rect(*x, *y, *w, *h);
                let r = clamp_radius(*r, w, h);
                if r <= 1e-9 {
                    return vec![(vec![p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)], true)];
                }
                let mut v = Vec::new();
                v.extend(arc_points(p(x + w - r, y + r), r, -90.0, 0.0, tol));
                v.extend(arc_points(p(x + w - r, y + h - r), r, 0.0, 90.0, tol));
                v.extend(arc_points(p(x + r, y + h - r), r, 90.0, 180.0, tol));
                v.extend(arc_points(p(x + r, y + r), r, 180.0, 270.0, tol));
                vec![(v, true)]
            }
        }
    }

    /// 輪郭（線）までの距離。
    pub fn outline_distance(&self, q: P) -> f64 {
        match self {
            Geom::Circle { c, r } => (q.dist(*c) - r).abs(),
            _ => self
                .flatten(0.05)
                .iter()
                .map(|(pts, closed)| polyline_distance(pts, *closed, q))
                .fold(f64::INFINITY, f64::min),
        }
    }

    /// 閉じた図形の内側か。
    pub fn contains(&self, q: P) -> bool {
        match self {
            Geom::Circle { c, r } => q.dist(*c) <= *r,
            Geom::Line { .. } | Geom::Arc { .. } => false,
            Geom::Polyline { closed: false, .. } => false,
            _ => self
                .flatten(0.05)
                .iter()
                .any(|(pts, _)| point_in_polygon(pts, q)),
        }
    }
}

pub fn norm_rect(x: f64, y: f64, w: f64, h: f64) -> (f64, f64, f64, f64) {
    let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
    let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
    (x, y, w, h)
}

pub fn clamp_radius(r: f64, w: f64, h: f64) -> f64 {
    r.max(0.0).min(w / 2.0).min(h / 2.0)
}

/// 円弧の向きを `start <= end`、幅 360 以下にそろえる。
pub fn normalized_sweep(start: f64, end: f64) -> (f64, f64) {
    let mut e = end;
    while e < start {
        e += 360.0;
    }
    if e - start > 360.0 {
        e = start + 360.0;
    }
    (start, e)
}

pub fn arc_points(c: P, r: f64, start: f64, end: f64, tol: f64) -> Vec<P> {
    let sweep = (end - start).abs().to_radians();
    let r = r.abs();
    let step = if r > tol {
        2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos()
    } else {
        PI / 4.0
    }
    .max(0.02);
    let n = ((sweep / step).ceil() as usize).clamp(1, 720);
    (0..=n)
        .map(|i| polar(c, r, start + (end - start) * i as f64 / n as f64))
        .collect()
}

pub fn segment_distance(a: P, b: P, q: P) -> f64 {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    if l2 < 1e-18 {
        return q.dist(a);
    }
    let t = (q.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
    q.dist(a.add(ab.scale(t)))
}

/// 無限直線 ab までの符号なし距離。
pub fn line_distance(a: P, b: P, q: P) -> f64 {
    let ab = b.sub(a);
    let l = ab.len();
    if l < 1e-12 {
        return q.dist(a);
    }
    (ab.cross(q.sub(a)) / l).abs()
}

fn polyline_distance(pts: &[P], closed: bool, q: P) -> f64 {
    if pts.len() == 1 {
        return q.dist(pts[0]);
    }
    let mut d = f64::INFINITY;
    for w in pts.windows(2) {
        d = d.min(segment_distance(w[0], w[1], q));
    }
    if closed && pts.len() > 2 {
        d = d.min(segment_distance(pts[pts.len() - 1], pts[0], q));
    }
    d
}

fn point_in_polygon(pts: &[P], q: P) -> bool {
    let mut inside = false;
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > q.y) != (b.y > q.y) && q.x < (b.x - a.x) * (q.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 円弧を 3 次ベジェへ分割する（90° 以下ずつ）。戻り値は (制御点1, 制御点2, 終点) の列。
pub fn arc_to_cubics(c: P, r: f64, start: f64, end: f64) -> Vec<(P, P, P)> {
    let total = end - start;
    let n = ((total.abs() / 90.0).ceil() as usize).max(1);
    let seg = total / n as f64;
    let k = 4.0 / 3.0 * (seg.to_radians() / 4.0).tan();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a0 = (start + seg * i as f64).to_radians();
        let a1 = (start + seg * (i + 1) as f64).to_radians();
        let p0 = p(c.x + r * a0.cos(), c.y + r * a0.sin());
        let p3 = p(c.x + r * a1.cos(), c.y + r * a1.sin());
        let c1 = p(p0.x - k * r * a0.sin(), p0.y + k * r * a0.cos());
        let c2 = p(p3.x + k * r * a1.sin(), p3.y - k * r * a1.cos());
        out.push((c1, c2, p3));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_roundtrip() {
        let t = Affine::rotate_about(30.0, p(12.0, 12.0)).then(Affine::mirror_x(10.0));
        let q = p(3.0, 4.0);
        let back = t.inverse().unwrap().apply(t.apply(q));
        assert!(back.dist(q) < 1e-9);
        let r = Affine::rotate_about(90.0, p(12.0, 12.0)).apply(p(12.0, 2.0));
        assert!(r.dist(p(22.0, 12.0)) < 1e-9, "{r:?}");
    }

    #[test]
    fn distances() {
        let c = Geom::Circle { c: p(12.0, 12.0), r: 5.0 };
        assert!((c.outline_distance(p(12.0, 2.0)) - 5.0).abs() < 1e-9);
        let r = Geom::Rect { x: 2.0, y: 2.0, w: 10.0, h: 10.0, r: 0.0 };
        assert!(r.contains(p(5.0, 5.0)));
        assert!((r.outline_distance(p(5.0, 0.0)) - 2.0).abs() < 1e-9);
    }
}
