//! 吸着: ほかの図形の点、2 つの図形の交点、線の上（いちばん近い位置）。
//!
//! 優先は 点 → 交点 → 線の上。線・折れ線・矩形・多角形の辺と円はそのままの式で計算し、
//! 円弧・楕円・角丸などの曲線は細かい折れ線にして計算する。

use crate::edit::{SnapKind, SnapTarget, nearest_target, snap_targets};
use crate::eval::Evaluation;
use crate::geom::{Geom, P, p};
use crate::recipe::Recipe;

/// 曲線を折れ線にするときの許容誤差（ワールド座標）。
const FLATTEN_TOL: f64 = 0.005;

#[derive(Debug, Clone)]
enum Curve {
    Seg(P, P),
    Circle(P, f64),
}

#[derive(Debug, Clone)]
struct Item {
    /// ラベルに使う図形の id（複製なら「（複製）」付き）。
    label: String,
    /// 同じ図形どうしの交点は取らないための番号。
    owner: usize,
    curve: Curve,
}

/// 吸着先をまとめたもの（ドラッグ中は毎フレーム作り直す）。
#[derive(Debug, Clone, Default)]
pub struct SnapScene {
    /// 点の吸着先（図形を動かすときの吸着はこれだけを使う）。
    pub points: Vec<SnapTarget>,
    items: Vec<Item>,
}

/// 吸着先を作る。`exclude` の図形（動かしている図形）は含めない。`curves` が false なら点だけ。
pub fn snap_scene(recipe: &Recipe, ev: &Evaluation, exclude: Option<usize>, include_construction: bool, curves: bool) -> SnapScene {
    let points = snap_targets(recipe, ev, exclude, include_construction);
    let mut items = Vec::new();
    if !curves {
        return SnapScene { points, items };
    }
    for (k, item) in ev.scene.iter().enumerate() {
        if Some(item.entity) == exclude || (item.construction && !include_construction) {
            continue;
        }
        let id = recipe.entities.get(item.entity).map(|e| e.id.as_str()).unwrap_or("?");
        let label = if item.copy { format!("{id}（複製）") } else { id.to_string() };
        let t = &item.transform;
        match &item.geom {
            Geom::Circle { c, r } => {
                // 複製の変換は回転・鏡映（大きさは変えない）なので、半径は変換後の点の距離で求める
                let tc = t.apply(*c);
                let tr = tc.dist(t.apply(p(c.x + r, c.y)));
                items.push(Item { label, owner: k, curve: Curve::Circle(tc, tr) });
            }
            g => {
                for (pts, closed) in g.flatten(FLATTEN_TOL) {
                    let tp: Vec<P> = pts.iter().map(|q| t.apply(*q)).collect();
                    let n = tp.len();
                    let segs = if closed && n > 2 { n } else { n.saturating_sub(1) };
                    for i in 0..segs {
                        let (a, b) = (tp[i], tp[(i + 1) % n]);
                        if a.dist(b) > 1e-12 {
                            items.push(Item { label: label.clone(), owner: k, curve: Curve::Seg(a, b) });
                        }
                    }
                }
            }
        }
    }
    SnapScene { points, items }
}

impl SnapScene {
    /// `q` から `tol` 以内の吸着先（点 → 交点 → 線の上の順に探す）。
    pub fn find(&self, q: P, tol: f64) -> Option<SnapTarget> {
        if let Some(t) = nearest_target(&self.points, q, tol) {
            return Some(t.clone());
        }
        // 近くを通る線だけを相手にする（交点も線の上も、q から tol 以内にしかできないので）
        let near: Vec<&Item> = self.items.iter().filter(|it| curve_dist(&it.curve, q) <= tol).collect();
        let mut best: Option<(f64, SnapTarget)> = None;
        for (i, a) in near.iter().enumerate() {
            for b in &near[i + 1..] {
                if a.owner == b.owner {
                    continue;
                }
                for x in intersect(&a.curve, &b.curve) {
                    let d = x.dist(q);
                    if d <= tol && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                        let label = format!("{} × {}", a.label, b.label);
                        best = Some((d, SnapTarget { pos: x, label, kind: SnapKind::Intersection }));
                    }
                }
            }
        }
        if let Some((_, t)) = best {
            return Some(t);
        }
        near.iter()
            .map(|it| (it, closest(&it.curve, q)))
            .min_by(|a, b| a.1.dist(q).total_cmp(&b.1.dist(q)))
            .map(|(it, pos)| SnapTarget { pos, label: format!("{}（線上）", it.label), kind: SnapKind::OnCurve })
    }

    /// 吸着先がないか（吸着を切っているとき）。
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.items.is_empty()
    }
}

fn closest(c: &Curve, q: P) -> P {
    match *c {
        Curve::Seg(a, b) => {
            let ab = b.sub(a);
            let t = (q.sub(a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
            a.add(ab.scale(t))
        }
        Curve::Circle(c, r) => {
            let d = q.sub(c);
            let l = d.len();
            if l < 1e-12 { p(c.x + r, c.y) } else { c.add(d.scale(r / l)) }
        }
    }
}

fn curve_dist(c: &Curve, q: P) -> f64 {
    closest(c, q).dist(q)
}

/// 2 つの線・円の交点。
fn intersect(a: &Curve, b: &Curve) -> Vec<P> {
    match (a, b) {
        (Curve::Seg(p1, p2), Curve::Seg(q1, q2)) => seg_seg(*p1, *p2, *q1, *q2).into_iter().collect(),
        (Curve::Seg(s1, s2), Curve::Circle(c, r)) | (Curve::Circle(c, r), Curve::Seg(s1, s2)) => seg_circle(*s1, *s2, *c, *r),
        (Curve::Circle(c1, r1), Curve::Circle(c2, r2)) => circle_circle(*c1, *r1, *c2, *r2),
    }
}

fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}

fn seg_seg(p1: P, p2: P, q1: P, q2: P) -> Option<P> {
    let (r, s) = (p2.sub(p1), q2.sub(q1));
    let den = cross(r, s);
    if den.abs() < 1e-12 {
        return None; // 平行（重なっていても交点は 1 つに決まらない）
    }
    let w = q1.sub(p1);
    let (t, u) = (cross(w, s) / den, cross(w, r) / den);
    let e = 1e-9;
    ((-e..=1.0 + e).contains(&t) && (-e..=1.0 + e).contains(&u)).then(|| p1.add(r.scale(t)))
}

fn seg_circle(a: P, b: P, c: P, r: f64) -> Vec<P> {
    let d = b.sub(a);
    let f = a.sub(c);
    let (qa, qb, qc) = (d.dot(d), 2.0 * f.dot(d), f.dot(f) - r * r);
    let disc = qb * qb - 4.0 * qa * qc;
    if qa < 1e-18 || disc < 0.0 {
        return Vec::new();
    }
    let sq = disc.sqrt();
    let mut v = Vec::new();
    for t in [(-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa)] {
        if (-1e-9..=1.0 + 1e-9).contains(&t) {
            let x = a.add(d.scale(t));
            if !v.iter().any(|y: &P| y.dist(x) < 1e-9) {
                v.push(x);
            }
        }
    }
    v
}

fn circle_circle(c1: P, r1: f64, c2: P, r2: f64) -> Vec<P> {
    let d = c1.dist(c2);
    if d < 1e-12 || d > r1 + r2 + 1e-9 || d < (r1 - r2).abs() - 1e-9 {
        return Vec::new();
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let u = c2.sub(c1).scale(1.0 / d);
    let m = c1.add(u.scale(a));
    let n = p(-u.y, u.x);
    if h < 1e-9 { vec![m] } else { vec![m.add(n.scale(h)), m.sub(n.scale(h))] }
}
