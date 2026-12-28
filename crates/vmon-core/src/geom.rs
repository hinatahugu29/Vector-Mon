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
    /// 平行移動。
    pub fn translate(dx: f64, dy: f64) -> Affine {
        Affine([1.0, 0.0, 0.0, 1.0, dx, dy])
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
    Ellipse { c: P, rx: f64, ry: f64 },
    /// 直線と円弧をつないだ一般の輪郭（角丸の折れ線・閉じた円弧・トリムした図形）。
    /// `base` は元の図形で、代表点・寸法・拘束はそちらで扱う（描くのは `segs`）。
    Path { start: P, segs: Vec<Seg>, closed: bool, base: Box<Geom> },
}

/// 輪郭の 1 区間。円弧は中心・半径・開始角と、符号付きの掃引角（度。正が時計回り）。
/// パス（`type: "path"`）は、部分パスの始まり（`Move`）・3 次ベジェ曲線（`Cubic`）・
/// 部分パスを閉じる（`Close`、閉じた先＝部分パスの始まりの点を持つ）も使う。
#[derive(Debug, Clone, PartialEq)]
pub enum Seg {
    Line(P),
    Arc { c: P, r: f64, start: f64, sweep: f64 },
    Cubic { c1: P, c2: P, to: P },
    Move(P),
    Close(P),
}

impl Seg {
    pub fn end(&self) -> P {
        match self {
            Seg::Line(q) | Seg::Move(q) | Seg::Close(q) => *q,
            Seg::Arc { c, r, start, sweep } => polar(*c, *r, start + sweep),
            Seg::Cubic { to, .. } => *to,
        }
    }
}

/// 点を順に通るなめらかな曲線（Catmull-Rom）の取っ手（入る側, 出る側）。開いた線の両端の外側は取っ手なし。
pub fn smooth_handles(pts: &[P], closed: bool) -> Vec<(Option<P>, Option<P>)> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let prev = if i > 0 { Some(pts[i - 1]) } else if closed && n > 2 { Some(pts[n - 1]) } else { None };
            let next = if i + 1 < n { Some(pts[i + 1]) } else if closed && n > 2 { Some(pts[0]) } else { None };
            match (prev, next) {
                (Some(a), Some(b)) => {
                    let t = b.sub(a).scale(1.0 / 6.0);
                    (Some(pts[i].sub(t)), Some(pts[i].add(t)))
                }
                _ => (None, None),
            }
        })
        .collect()
}

/// 節点（位置・入る側・出る側の取っ手）をつないだ輪郭（パスの評価と、作図中の表示に使う）。
pub fn bezier_segs(nodes: &[(P, Option<P>, Option<P>)], closed: bool, segs: &mut Vec<Seg>) {
    let n = nodes.len();
    let count = if closed { n } else { n.saturating_sub(1) };
    for i in 0..count {
        let (a, b) = (&nodes[i], &nodes[(i + 1) % n]);
        segs.push(if a.2.is_some() || b.1.is_some() {
            Seg::Cubic { c1: a.2.unwrap_or(a.0), c2: b.1.unwrap_or(b.0), to: b.0 }
        } else {
            Seg::Line(b.0)
        });
    }
    if closed && n > 0 {
        segs.push(Seg::Close(nodes[0].0));
    }
}

/// 点を通るなめらかな曲線の形（作図中の表示用）。
pub fn smooth_geom(pts: &[P], closed: bool) -> Option<Geom> {
    let first = *pts.first()?;
    let nodes: Vec<(P, Option<P>, Option<P>)> = pts.iter().zip(smooth_handles(pts, closed)).map(|(q, (i, o))| (*q, i, o)).collect();
    let mut segs = Vec::new();
    bezier_segs(&nodes, closed, &mut segs);
    Some(Geom::Path { start: first, segs, closed: false, base: Box::new(Geom::Polyline { pts: pts.to_vec(), closed: false }) })
}

/// 3 次ベジェ曲線を t で 2 つに分ける（de Casteljau）。前半 (a, c1, c2, m) と後半 (m, d1, d2, b) の制御点 [c1, c2, m, d1, d2]。
pub fn split_cubic(a: P, c1: P, c2: P, b: P, t: f64) -> [P; 5] {
    let lerp = |u: P, v: P| u.add(v.sub(u).scale(t));
    let (p01, p12, p23) = (lerp(a, c1), lerp(c1, c2), lerp(c2, b));
    let (p012, p123) = (lerp(p01, p12), lerp(p12, p23));
    let m = lerp(p012, p123);
    [p01, p012, m, p123, p23]
}

/// 3 次ベジェ曲線上の点（t = 0〜1）。
pub fn cubic_at(a: P, c1: P, c2: P, b: P, t: f64) -> P {
    let u = 1.0 - t;
    let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    p(k0 * a.x + k1 * c1.x + k2 * c2.x + k3 * b.x, k0 * a.y + k1 * c1.y + k2 * c2.y + k3 * b.y)
}

/// 3 次ベジェ曲線を折れ線にする（始点は含めない）。分割数は制御点の折れ線の長さと許容誤差から決める。
pub fn cubic_points(a: P, c1: P, c2: P, b: P, tol: f64) -> Vec<P> {
    let len = a.dist(c1) + c1.dist(c2) + c2.dist(b);
    // 曲がり具合（制御点が弦から離れている量）で分割数を決める（√(d / 8tol) 程度で誤差が tol 以下）
    let dev = c1.dist(a.add(b.sub(a).scale(1.0 / 3.0))).max(c2.dist(a.add(b.sub(a).scale(2.0 / 3.0))));
    let n = if dev < 1e-9 { 1 } else { ((dev * 6.0 / tol.max(1e-6)).sqrt().ceil() as usize).clamp(2, 256) };
    let n = if len < 1e-9 { 1 } else { n };
    (1..=n).map(|i| cubic_at(a, c1, c2, b, i as f64 / n as f64)).collect()
}

pub fn polar(c: P, r: f64, deg: f64) -> P {
    let (s, co) = deg.to_radians().sin_cos();
    p(c.x + r * co, c.y + r * s)
}

impl Geom {
    /// 元の図形（`Path` なら `base`、ほかは自分）。代表点・拘束・参照はこちらで扱う。
    pub fn base(&self) -> &Geom {
        match self {
            Geom::Path { base, .. } => base.base(),
            g => g,
        }
    }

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
            Geom::Ellipse { c, rx, ry } => vec![
                ("center".into(), *c),
                ("right".into(), p(c.x + rx, c.y)),
                ("bottom".into(), p(c.x, c.y + ry)),
            ],
            Geom::Path { base, .. } => base.named_points(),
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
            (Geom::Polyline { pts, closed }, "length") => {
                let mut l: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
                if *closed && pts.len() > 2 {
                    l += pts[pts.len() - 1].dist(pts[0]);
                }
                Some(l)
            }
            (Geom::Arc { r, start, end, .. }, "length") => {
                let (s, e) = normalized_sweep(*start, *end);
                Some(r * (e - s).to_radians())
            }
            (Geom::Rect { x, w, .. }, "right") => Some(x + w),
            (Geom::Rect { y, h, .. }, "bottom") => Some(y + h),
            (Geom::Rect { x, w, .. }, "cx") => Some(x + w / 2.0),
            (Geom::Rect { y, h, .. }, "cy") => Some(y + h / 2.0),
            (Geom::Rect { x, .. }, "left") => Some(*x),
            (Geom::Rect { y, .. }, "top") => Some(*y),
            (Geom::Circle { c, r } | Geom::Arc { c, r, .. }, n) => match n {
                "left" => Some(c.x - r),
                "right" => Some(c.x + r),
                "top" => Some(c.y - r),
                "bottom" => Some(c.y + r),
                "d" | "diameter" => Some(2.0 * r),
                _ => None,
            },
            (Geom::Ellipse { c, rx, ry }, n) => match n {
                "left" => Some(c.x - rx),
                "right" => Some(c.x + rx),
                "top" => Some(c.y - ry),
                "bottom" => Some(c.y + ry),
                _ => None,
            },
            // パス（type: "path"）の長さは曲線に沿って測る
            (g @ Geom::Path { segs, .. }, "length") if segs.iter().any(|s| matches!(s, Seg::Cubic { .. } | Seg::Move(_) | Seg::Close(_))) => Some(
                g.flatten(0.001)
                    .iter()
                    .map(|(pts, closed)| {
                        let l: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
                        l + if *closed && pts.len() > 2 { pts[pts.len() - 1].dist(pts[0]) } else { 0.0 }
                    })
                    .sum(),
            ),
            // 曲線のあるパスの端は、節点でなく曲線の端
            (Geom::Path { start, segs, .. }, "left" | "right" | "top" | "bottom" | "cx" | "cy") if segs.iter().any(|s| matches!(s, Seg::Cubic { .. })) => {
                edge_of(&curve_extremes(*start, segs), name)
            }
            (Geom::Path { base, .. }, n) => base.derived_scalar(n),
            (Geom::Line { a, b }, n) => edge_of(&[*a, *b], n),
            (Geom::Polyline { pts, .. }, n) => edge_of(pts, n),
            _ => None,
        }
    }

    /// 円・円弧なら中心と半径。
    pub fn as_circle(&self) -> Option<(P, f64)> {
        match self {
            Geom::Circle { c, r } | Geom::Arc { c, r, .. } => Some((*c, *r)),
            Geom::Path { base, .. } => base.as_circle(),
            _ => None,
        }
    }

    /// 線分なら 2 点。
    pub fn as_line(&self) -> Option<(P, P)> {
        match self {
            Geom::Line { a, b } => Some((*a, *b)),
            Geom::Path { base, .. } => base.as_line(),
            _ => None,
        }
    }

    /// 内側を持つ図形か（円・楕円・矩形・閉じた折れ線・閉じた輪郭・閉じた部分パスのあるパス）。
    pub fn is_closed(&self) -> bool {
        match self {
            Geom::Path { closed, segs, .. } => *closed || segs.iter().any(|s| matches!(s, Seg::Close(_))),
            g => matches!(g, Geom::Circle { .. } | Geom::Ellipse { .. } | Geom::Rect { .. } | Geom::Polyline { closed: true, .. }),
        }
    }

    /// 輪郭を折れ線へ近似する（表示・当たり判定・合成用）。`tol` は許容誤差（ワールド単位）。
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
            Geom::Ellipse { c, rx, ry } => {
                let r = rx.abs().max(ry.abs());
                let n = arc_points(*c, r, 0.0, 360.0, tol).len().max(8);
                let v = (0..n)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / n as f64;
                        p(c.x + rx * a.cos(), c.y + ry * a.sin())
                    })
                    .collect();
                vec![(v, true)]
            }
            Geom::Path { start, segs, closed, .. } => {
                // 部分パスごとに分ける（`Move` で次へ、`Close` で閉じる）
                let mut out = Vec::new();
                let mut v = vec![*start];
                for s in segs {
                    let last = *v.last().unwrap_or(start);
                    match s {
                        Seg::Line(q) => v.push(*q),
                        Seg::Arc { c, r, start, sweep } => v.extend(arc_points(*c, *r, *start, start + sweep, tol).into_iter().skip(1)),
                        Seg::Cubic { c1, c2, to } => v.extend(cubic_points(last, *c1, *c2, *to, tol)),
                        Seg::Move(q) => {
                            if v.len() >= 2 {
                                out.push((std::mem::take(&mut v), false));
                            }
                            v = vec![*q];
                        }
                        Seg::Close(q) => {
                            // 閉じる点（始まり）と同じ点で終わっていれば、重ねない
                            if v.len() > 1 && v.last().is_some_and(|l| l.dist(*q) < 1e-9) {
                                v.pop();
                            }
                            if v.len() >= 2 {
                                out.push((std::mem::take(&mut v), true));
                            }
                            v = vec![*q];
                        }
                    }
                }
                if v.len() >= 2 {
                    out.push((v, *closed));
                }
                out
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
            Geom::Path { .. } if !self.is_closed() => false,
            // 閉じた輪郭がいくつあっても、偶数回なら外（穴の中）とする
            _ => self
                .flatten(0.05)
                .iter()
                .filter(|(pts, closed)| *closed && point_in_polygon(pts, q))
                .count()
                % 2
                == 1,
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

/// 角度差を (-180, 180] にそろえる。
fn wrap180(d: f64) -> f64 {
    let mut d = d % 360.0;
    if d > 180.0 {
        d -= 360.0;
    }
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

/// 折れ線の角を半径 `r` で丸めた輪郭（始点と区間）。辺が短いときは半径を小さくする。
/// 閉じていなければ両端の点はそのまま。
pub fn rounded_polyline(pts: &[P], closed: bool, r: f64) -> (P, Vec<Seg>) {
    rounded_polyline_each(pts, closed, &vec![r; pts.len()])
}

/// 角ごとに半径を変えた角丸（`radii[i]` が i 番目の角。足りない角は丸めない）。
pub fn rounded_polyline_each(pts: &[P], closed: bool, radii: &[f64]) -> (P, Vec<Seg>) {
    let n = pts.len();
    // 各角の (入りの接点, 円弧) 。丸めない角は None
    let corner = |i: usize| -> Option<(P, Seg)> {
        let r = radii.get(i).copied().unwrap_or(0.0);
        if r <= 1e-9 || n < 3 || (!closed && (i == 0 || i == n - 1)) {
            return None;
        }
        let b = pts[i];
        let a = pts[(i + n - 1) % n];
        let c = pts[(i + 1) % n];
        let (la, lc) = (a.dist(b), c.dist(b));
        if la < 1e-9 || lc < 1e-9 {
            return None;
        }
        let u = a.sub(b).scale(1.0 / la);
        let v = c.sub(b).scale(1.0 / lc);
        let cos = u.dot(v).clamp(-1.0, 1.0);
        let theta = cos.acos();
        if theta < 1e-6 || (std::f64::consts::PI - theta) < 1e-6 {
            return None;
        }
        let half = theta / 2.0;
        // 接点までの距離は辺の半分まで（隣の角と重ならないように）
        let t = (r / half.tan()).min(la / 2.0).min(lc / 2.0);
        let rr = t * half.tan();
        let t1 = b.add(u.scale(t));
        let t2 = b.add(v.scale(t));
        let w = u.add(v);
        let w = w.scale(1.0 / w.len());
        let center = b.add(w.scale(rr / half.sin()));
        let a1 = (t1.y - center.y).atan2(t1.x - center.x).to_degrees();
        let a2 = (t2.y - center.y).atan2(t2.x - center.x).to_degrees();
        Some((t1, Seg::Arc { c: center, r: rr, start: a1, sweep: wrap180(a2 - a1) }))
    };
    let mut segs = Vec::new();
    if closed {
        let last = corner(n - 1).map(|(_, s)| s.end()).unwrap_or(pts[n - 1]);
        for (i, q) in pts.iter().enumerate() {
            match corner(i) {
                Some((t1, arc)) => {
                    segs.push(Seg::Line(t1));
                    segs.push(arc);
                }
                None => segs.push(Seg::Line(*q)),
            }
        }
        (last, segs)
    } else {
        for (i, q) in pts.iter().enumerate().skip(1) {
            match corner(i) {
                Some((t1, arc)) => {
                    segs.push(Seg::Line(t1));
                    segs.push(arc);
                }
                None => segs.push(Seg::Line(*q)),
            }
        }
        (pts[0], segs)
    }
}

/// 円弧の閉じ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcClose {
    /// 開いたまま（線だけ）。
    Open,
    /// 両端を直線で結ぶ（弓形。180° なら半円）。
    Chord,
    /// 両端を中心と結ぶ（扇形）。
    Pie,
}

/// 閉じた円弧の輪郭。
pub fn closed_arc(c: P, r: f64, start: f64, end: f64, close: ArcClose) -> (P, Vec<Seg>, bool) {
    let (s, e) = normalized_sweep(start, end);
    let mut segs = vec![Seg::Arc { c, r, start: s, sweep: e - s }];
    if close == ArcClose::Pie {
        segs.push(Seg::Line(c));
    }
    (polar(c, r, s), segs, close != ArcClose::Open)
}

/// 正多角形・星の頂点。`rotation` は最初の頂点の角度（度。-90 で真上）。
/// `inner` が Some なら星（外側 `r` と内側 `inner` を交互に、頂点は 2 × sides）。
pub fn polygon_points(c: P, r: f64, sides: usize, rotation: f64, inner: Option<f64>) -> Vec<P> {
    match inner {
        None => (0..sides).map(|i| polar(c, r, rotation + 360.0 * i as f64 / sides as f64)).collect(),
        Some(ri) => (0..sides * 2)
            .map(|i| polar(c, if i % 2 == 0 { r } else { ri }, rotation + 180.0 * i as f64 / sides as f64))
            .collect(),
    }
}

/// 開いた折れ線を、長さの割合 `from`〜`to`（0〜1）の部分だけにする。
pub fn trim_polyline(pts: &[P], from: f64, to: f64) -> Vec<P> {
    let lens: Vec<f64> = pts.windows(2).map(|w| w[0].dist(w[1])).collect();
    let total: f64 = lens.iter().sum();
    if total <= 1e-12 || pts.len() < 2 {
        return pts.to_vec();
    }
    let (d0, d1) = (from.clamp(0.0, 1.0) * total, to.clamp(0.0, 1.0) * total);
    let at = |d: f64| -> (usize, P) {
        let mut acc = 0.0;
        for (i, l) in lens.iter().enumerate() {
            if d <= acc + l || i == lens.len() - 1 {
                let t = if *l > 0.0 { ((d - acc) / l).clamp(0.0, 1.0) } else { 0.0 };
                return (i, pts[i].add(pts[i + 1].sub(pts[i]).scale(t)));
            }
            acc += l;
        }
        (0, pts[0])
    };
    let (i0, p0) = at(d0);
    let (i1, p1) = at(d1);
    let mut out = vec![p0];
    out.extend(pts[i0 + 1..=i1].iter().copied());
    out.push(p1);
    out.dedup_by(|a, b| a.dist(*b) < 1e-12);
    out
}

/// 円弧の向きを `start <= end`、幅 360 以下にそろえる。
pub fn normalized_sweep(start: f64, end: f64) -> (f64, f64) {
    let mut e = end;
    if e < start {
        // 1 周ずつ足すと、桁外れの角度で終わらない（足しても値が変わらない）
        e = start + (end - start).rem_euclid(360.0);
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

/// 始点 `a`・通過点 `m`・終点 `b` を通る円弧（中心, 半径, 開始角, 終了角）。
/// 角度は `start` から `end` へ時計回り（y 下向き）に描いて `m` を通る向き。3 点が一直線なら None。
pub fn arc_through(a: P, m: P, b: P) -> Option<(P, f64, f64, f64)> {
    let d = 2.0 * (a.x * (m.y - b.y) + m.x * (b.y - a.y) + b.x * (a.y - m.y));
    if d.abs() < 1e-9 {
        return None;
    }
    let (a2, m2, b2) = (a.dot(a), m.dot(m), b.dot(b));
    let c = p(
        (a2 * (m.y - b.y) + m2 * (b.y - a.y) + b2 * (a.y - m.y)) / d,
        (a2 * (b.x - m.x) + m2 * (a.x - b.x) + b2 * (m.x - a.x)) / d,
    );
    let ang = |q: P| (q.y - c.y).atan2(q.x - c.x).to_degrees();
    let (sa, sm, sb) = (ang(a), ang(m), ang(b));
    let cw = |from: f64, to: f64| (to - from).rem_euclid(360.0);
    // 時計回りに a → m → b なら a から b、そうでなければ b から a
    let (start, end) = if cw(sa, sm) <= cw(sa, sb) { (sa, sa + cw(sa, sb)) } else { (sb, sb + cw(sb, sa)) };
    Some((c, a.dist(c), start, end))
}

/// トリムに使う線: 図形の輪郭を、始まりから終わりまでたどる折れ線にしたもの（閉じた形は最初の点に戻る）。
/// 始まりは、円・楕円は右（0°）、矩形は左上（角丸なら上の辺の左端）、多角形・折れ線は最初の点、パスは最初の節点。
/// 向きは時計回り（パスは節点の順）。部分パスが 2 つ以上のパスは None。
pub fn trim_track(g: &Geom) -> Option<Vec<P>> {
    const TOL: f64 = 0.002;
    let close = |mut v: Vec<P>| {
        if let Some(f) = v.first().copied()
            && v.last().is_some_and(|l| l.dist(f) > 1e-12)
        {
            v.push(f);
        }
        v
    };
    match g {
        Geom::Line { a, b } => Some(vec![*a, *b]),
        Geom::Polyline { pts, closed } => Some(if *closed { close(pts.clone()) } else { pts.clone() }),
        Geom::Rect { x, y, w, h, r } => {
            let (x, y, w, h) = norm_rect(*x, *y, *w, *h);
            let r = clamp_radius(*r, w, h);
            let mut v = g.flatten(TOL).into_iter().next()?.0;
            // 左上（角丸なら上の辺の左端）から始める
            let s = p(x + r, y);
            let k = (0..v.len()).min_by(|&i, &j| v[i].dist(s).total_cmp(&v[j].dist(s)))?;
            v.rotate_left(k);
            Some(close(v))
        }
        _ => {
            let mut f = g.flatten(TOL);
            if f.len() != 1 {
                return None;
            }
            let (v, closed) = f.pop()?;
            Some(if closed { close(v) } else { v })
        }
    }
}

/// 開いた線（直線・円弧・折れ線）の、長さの割合 `t`（0〜1）の位置。閉じた形・パスは [`trim_track`] の上。
pub fn point_at_fraction(g: &Geom, t: f64) -> Option<P> {
    let t = t.clamp(0.0, 1.0);
    match g {
        Geom::Line { a, b } => Some(a.add(b.sub(*a).scale(t))),
        Geom::Arc { c, r, start, end } => {
            let (s, e) = normalized_sweep(*start, *end);
            Some(polar(*c, *r, s + (e - s) * t))
        }
        Geom::Polyline { pts, closed: false } => trim_polyline(pts, 0.0, t).last().copied(),
        _ => trim_polyline(&trim_track(g)?, 0.0, t).last().copied(),
    }
}

/// 点 `q` に最も近い、線の上の位置を長さの割合（0〜1）で返す（閉じた形・パスは [`trim_track`] の上）。
pub fn nearest_fraction(g: &Geom, q: P) -> Option<f64> {
    match g {
        Geom::Line { .. } | Geom::Arc { .. } | Geom::Polyline { closed: false, .. } => {}
        _ => return nearest_fraction(&Geom::Polyline { pts: trim_track(g)?, closed: false }, q),
    }
    match g {
        Geom::Line { a, b } => {
            let ab = b.sub(*a);
            let l2 = ab.dot(ab);
            (l2 > 1e-18).then(|| (q.sub(*a).dot(ab) / l2).clamp(0.0, 1.0))
        }
        Geom::Arc { c, start, end, .. } => {
            let (s, e) = normalized_sweep(*start, *end);
            let sweep = e - s;
            if sweep <= 0.0 {
                return None;
            }
            let a = (q.y - c.y).atan2(q.x - c.x).to_degrees();
            let d = (a - s).rem_euclid(360.0);
            // 弧の外なら近い端へ
            if d <= sweep {
                Some(d / sweep)
            } else if d - sweep < 360.0 - d {
                Some(1.0)
            } else {
                Some(0.0)
            }
        }
        Geom::Polyline { pts, closed: false } => {
            let lens: Vec<f64> = pts.windows(2).map(|w| w[0].dist(w[1])).collect();
            let total: f64 = lens.iter().sum();
            if total <= 1e-12 {
                return None;
            }
            let mut best = (f64::INFINITY, 0.0);
            let mut acc = 0.0;
            for (i, w) in pts.windows(2).enumerate() {
                let ab = w[1].sub(w[0]);
                let l2 = ab.dot(ab);
                let t = if l2 > 1e-18 { (q.sub(w[0]).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let d = q.dist(w[0].add(ab.scale(t)));
                if d < best.0 {
                    best = (d, (acc + t * lens[i]) / total);
                }
                acc += lens[i];
            }
            Some(best.1)
        }
        _ => None,
    }
}

/// 軸固定: `from` から `to` への動きのうち、大きい方の軸だけを残す（横なら y を、縦なら x を `from` にそろえる）。
/// 2 つ目は横に固定したかどうか。
pub fn lock_axis(from: P, to: P) -> (P, bool) {
    if (to.x - from.x).abs() >= (to.y - from.y).abs() {
        (p(to.x, from.y), true)
    } else {
        (p(from.x, to.y), false)
    }
}

/// 角度の固定: `from` から `to` への動きを、0° / 45° / 90° / 135° のうちいちばん近い向きの線に乗せる
/// （その線への正射影。縦横なら `lock_axis` と同じ）。2 つ目はその向きの単位ベクトル。
/// 斜めのときは、`step` があれば縦横のずれをその刻みに丸める（グリッドに乗せる）。
pub fn lock_angle(from: P, to: P, step: Option<f64>) -> (P, P) {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let d = p(to.x - from.x, to.y - from.y);
    let dirs = [p(1.0, 0.0), p(h, h), p(0.0, 1.0), p(-h, h)];
    let dir = dirs
        .into_iter()
        .max_by(|a, b| (a.x * d.x + a.y * d.y).abs().total_cmp(&(b.x * d.x + b.y * d.y).abs()))
        .unwrap_or(dirs[0]);
    let t = dir.x * d.x + dir.y * d.y;
    let mut off = p(dir.x * t, dir.y * t);
    if dir.x != 0.0 && dir.y != 0.0 && let Some(s) = step.filter(|s| *s > 0.0) {
        let k = (off.x.abs() / s).round() * s;
        off = p(k * off.x.signum(), k * off.y.signum());
    }
    (p(from.x + off.x, from.y + off.y), dir)
}

/// 円の半径を刻みにそろえる: `b` を `a` からの向きのまま、距離が `step` の倍数になる点へ動かす。
pub fn round_radius(a: P, b: P, step: f64) -> P {
    let d = a.dist(b);
    if d < 1e-12 || step <= 0.0 {
        return b;
    }
    let r = ((d / step).round() * step).max(step);
    p(a.x + (b.x - a.x) * r / d, a.y + (b.y - a.y) * r / d)
}

/// `a` を角にした正方形の向かいの角（`b` の向きのまま、長い方の辺にそろえる）。
pub fn square_corner(a: P, b: P) -> P {
    let s = (b.x - a.x).abs().max((b.y - a.y).abs());
    let sx = if b.x < a.x { -1.0 } else { 1.0 };
    let sy = if b.y < a.y { -1.0 } else { 1.0 };
    p(a.x + sx * s, a.y + sy * s)
}

/// 点の集まりの端と中央（`left` / `right` / `top` / `bottom` / `cx` / `cy`）。
fn edge_of(pts: &[P], name: &str) -> Option<f64> {
    let first = pts.first()?;
    let (mut lo, mut hi) = (*first, *first);
    for q in pts {
        lo = p(lo.x.min(q.x), lo.y.min(q.y));
        hi = p(hi.x.max(q.x), hi.y.max(q.y));
    }
    match name {
        "left" => Some(lo.x),
        "right" => Some(hi.x),
        "top" => Some(lo.y),
        "bottom" => Some(hi.y),
        "cx" => Some((lo.x + hi.x) / 2.0),
        "cy" => Some((lo.y + hi.y) / 2.0),
        _ => None,
    }
}

/// 輪郭の節点と、3 次ベジェ曲線の上下左右の端（傾きが 0 になる点）。
fn curve_extremes(start: P, segs: &[Seg]) -> Vec<P> {
    let mut v = vec![start];
    let mut last = start;
    for s in segs {
        if let Seg::Cubic { c1, c2, to } = s {
            for (p0, p1, p2, p3) in [(last.x, c1.x, c2.x, to.x), (last.y, c1.y, c2.y, to.y)] {
                // 導関数 a t² + b t + c = 0 の解
                let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
                let b = 2.0 * (p0 - 2.0 * p1 + p2);
                let c = p1 - p0;
                let roots = if a.abs() < 1e-12 {
                    if b.abs() < 1e-12 { vec![] } else { vec![-c / b] }
                } else {
                    let d = b * b - 4.0 * a * c;
                    if d < 0.0 { vec![] } else { vec![(-b + d.sqrt()) / (2.0 * a), (-b - d.sqrt()) / (2.0 * a)] }
                };
                v.extend(roots.into_iter().filter(|t| *t > 0.0 && *t < 1.0).map(|t| cubic_at(last, *c1, *c2, *to, t)));
            }
        }
        last = s.end();
        v.push(last);
    }
    v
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
