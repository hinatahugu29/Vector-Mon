//! 小さいサイズでの見え方: 水平・垂直の辺が画素の境目に乗っているか（にじまないか）を調べる。
//!
//! 線の辺は「中心 ± 線幅/2」、塗りだけの図形の辺はその位置そのもの。どちらも、指定の大きさに
//! 縮めたときに整数の画素位置へ来れば、その辺はにじまない。斜めの線は対象外（どのみち
//! アンチエイリアスがかかる）。2 px より短い辺は無視する。
//!
//! 曲線（円・楕円・円弧・3 次ベジェ）は、接線が水平・垂直になる点（円の上下左右の端など）を「曲線の端」として同じように調べる。
//! 端の近くは辺に近い形になるので、ここが画素の境目からずれると、そこだけ太く・ぼやけて見える。
//! 曲がり方がきつい端（曲率の半径が 2 px 未満）は調べない。変換が 90° 単位の回転・反転でないときも調べない。

use crate::eval::{Evaluation, Paint};
use crate::geom::{Affine, Geom, P, Seg, polar};

/// 1 つの図形について見つかったずれ。
#[derive(Debug, Clone, PartialEq)]
pub struct PixelIssue {
    pub entity: usize,
    pub id: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PixelReport {
    pub size: u32,
    /// 1 キャンバス単位あたりの画素数。
    pub scale: f64,
    pub issues: Vec<PixelIssue>,
    /// 曲線の端（円の上下左右など）のずれ。辺ほどはっきりにじまないので、目安として分けておく。
    pub curve_issues: Vec<PixelIssue>,
    /// 全体への注意（線幅が画素の整数倍でない など）。
    pub notes: Vec<String>,
}

/// 画素の境目からのずれ（0〜0.5 px）とみなす許容値。
const TOL: f64 = 0.05;

fn frac(v: f64) -> f64 {
    (v - v.round()).abs()
}

fn fmt(v: f64) -> String {
    crate::recipe::fmt_num((v * 1000.0).round() / 1000.0)
}

/// 図形の直線部分（変換後の座標）。`closed` は塗りの縁になりうるか。
fn segments(g: &Geom) -> Vec<(P, P)> {
    match g {
        Geom::Line { a, b } => vec![(*a, *b)],
        Geom::Polyline { pts, closed } => {
            let mut v: Vec<(P, P)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
            if *closed && pts.len() > 2 {
                v.push((pts[pts.len() - 1], pts[0]));
            }
            v
        }
        Geom::Rect { x, y, w, h, r } => {
            let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
            let (x0, y0, x1, y1) = (*x, *y, x + w, y + h);
            vec![
                (P { x: x0 + r, y: y0 }, P { x: x1 - r, y: y0 }),
                (P { x: x1, y: y0 + r }, P { x: x1, y: y1 - r }),
                (P { x: x1 - r, y: y1 }, P { x: x0 + r, y: y1 }),
                (P { x: x0, y: y1 - r }, P { x: x0, y: y0 + r }),
            ]
        }
        Geom::Path { start, segs, .. } => {
            // 直線の区間だけ（円弧は対象外）
            let mut prev = *start;
            let mut v = Vec::new();
            for s in segs {
                let e = s.end();
                if matches!(s, crate::geom::Seg::Line(_) | crate::geom::Seg::Close(_)) {
                    v.push((prev, e));
                }
                prev = e;
            }
            v
        }
        Geom::Circle { .. } | Geom::Arc { .. } | Geom::Ellipse { .. } => Vec::new(),
    }
}

/// 曲線の端: （x の端なら true, 位置の点, 曲率の半径）。円弧は掃引の内側にある端だけ（両端の点は除く）。
fn curve_extrema(g: &Geom) -> Vec<(bool, P, f64)> {
    let mut v = Vec::new();
    let arc = |v: &mut Vec<(bool, P, f64)>, c: P, r: f64, s: f64, e: f64| {
        let (s, e) = (s.min(e), s.max(e));
        let mut k = (s / 90.0).floor() as i64;
        while (k as f64) * 90.0 <= e + 1e-9 {
            let a = k as f64 * 90.0;
            if a > s + 1e-6 && a < e - 1e-6 || (e - s) >= 360.0 - 1e-9 {
                // 0°・180° は左右の端（x）、90°・270° は上下の端（y）
                v.push((k.rem_euclid(2) == 0, polar(c, r, a), r));
            }
            k += 1;
        }
    };
    match g {
        Geom::Circle { c, r } => arc(&mut v, *c, *r, 0.0, 360.0),
        Geom::Ellipse { c, rx, ry } => {
            if *rx > 1e-9 && *ry > 1e-9 {
                for sx in [-1.0, 1.0] {
                    v.push((true, P { x: c.x + sx * rx, y: c.y }, ry * ry / rx));
                }
                for sy in [-1.0, 1.0] {
                    v.push((false, P { x: c.x, y: c.y + sy * ry }, rx * rx / ry));
                }
            }
        }
        Geom::Arc { c, r, start, end } => {
            let (s, e) = crate::geom::normalized_sweep(*start, *end);
            arc(&mut v, *c, *r, s, e);
        }
        Geom::Path { start, segs, .. } => {
            let mut prev = *start;
            for sg in segs {
                match sg {
                    Seg::Arc { c, r, start, sweep } => arc(&mut v, *c, *r, *start, start + sweep),
                    Seg::Cubic { c1, c2, to } => {
                        for (is_x, t) in cubic_extrema(prev, *c1, *c2, *to) {
                            let q = crate::geom::cubic_at(prev, *c1, *c2, *to, t);
                            let r = cubic_radius(prev, *c1, *c2, *to, t);
                            v.push((is_x, q, r));
                        }
                    }
                    _ => {}
                }
                prev = sg.end();
            }
        }
        _ => {}
    }
    v
}

/// 3 次ベジェ曲線で、接線が垂直（x の端、true）・水平（y の端、false）になる t（0 と 1 は除く）。
fn cubic_extrema(a: P, b: P, c: P, d: P) -> Vec<(bool, f64)> {
    let mut out = Vec::new();
    for (is_x, (p0, p1, p2, p3)) in [(true, (a.x, b.x, c.x, d.x)), (false, (a.y, b.y, c.y, d.y))] {
        // 導関数 3[(p1-p0)(1-t)^2 + 2(p2-p1)(1-t)t + (p3-p2)t^2] = 0
        let (k0, k1, k2) = (p1 - p0, p2 - p1, p3 - p2);
        let qa = k0 - 2.0 * k1 + k2;
        let qb = 2.0 * (k1 - k0);
        let qc = k0;
        let mut ts = Vec::new();
        if qa.abs() < 1e-12 {
            if qb.abs() > 1e-12 {
                ts.push(-qc / qb);
            }
        } else {
            let disc = qb * qb - 4.0 * qa * qc;
            if disc >= 0.0 {
                let r = disc.sqrt();
                ts.push((-qb + r) / (2.0 * qa));
                ts.push((-qb - r) / (2.0 * qa));
            }
        }
        for t in ts {
            if t > 1e-4 && t < 1.0 - 1e-4 && !out.iter().any(|(x, u): &(bool, f64)| *x == is_x && (u - t).abs() < 1e-6) {
                out.push((is_x, t));
            }
        }
    }
    out
}

/// 3 次ベジェ曲線の t での曲率の半径（まっすぐなら大きな値）。
fn cubic_radius(a: P, b: P, c: P, d: P, t: f64) -> f64 {
    let u = 1.0 - t;
    let d1 = |p0: f64, p1: f64, p2: f64, p3: f64| 3.0 * ((p1 - p0) * u * u + 2.0 * (p2 - p1) * u * t + (p3 - p2) * t * t);
    let d2 = |p0: f64, p1: f64, p2: f64, p3: f64| 6.0 * ((p2 - 2.0 * p1 + p0) * u + (p3 - 2.0 * p2 + p1) * t);
    let (vx, vy) = (d1(a.x, b.x, c.x, d.x), d1(a.y, b.y, c.y, d.y));
    let (ax, ay) = (d2(a.x, b.x, c.x, d.x), d2(a.y, b.y, c.y, d.y));
    let cross = (vx * ay - vy * ax).abs();
    let speed = (vx * vx + vy * vy).sqrt();
    if cross < 1e-12 { f64::INFINITY } else { speed.powi(3) / cross }
}

/// 変換が 90° 単位の回転・反転（と移動・一様な拡大）なら、x と y が入れ替わるか。そうでなければ None。
fn axis_swap(t: &Affine) -> Option<bool> {
    let [a, b, c, d, ..] = t.0;
    if b.abs() < 1e-9 && c.abs() < 1e-9 {
        Some(false)
    } else if a.abs() < 1e-9 && d.abs() < 1e-9 {
        Some(true)
    } else {
        None
    }
}

/// `size` px（長辺）に縮めたときの、水平・垂直の辺のずれを調べる。
pub fn check_pixels(recipe: &crate::recipe::Recipe, ev: &Evaluation, size: u32) -> PixelReport {
    let long = ev.width.max(ev.height);
    let mut rep = PixelReport { size, scale: if long > 0.0 { size as f64 / long } else { 0.0 }, ..Default::default() };
    if long <= 0.0 {
        return rep;
    }
    let s = rep.scale;
    if (ev.width - ev.height).abs() > 1e-9 {
        rep.notes.push("正方形でないキャンバスは中央に置かれるため、この判定は目安です".into());
    }
    let mut widths: Vec<f64> = Vec::new();
    // entity ごとに、ずれている辺の (軸, 位置) を集める
    let mut found: Vec<(usize, Vec<String>, Vec<String>)> = Vec::new();
    let mut found_curve: Vec<(usize, Vec<String>, Vec<String>)> = Vec::new();
    for item in &ev.scene {
        if item.construction || item.cutter {
            continue;
        }
        let stroked = item.style.stroke != Paint::None && item.style.width > 0.0;
        let filled = item.style.fill != Paint::None;
        if !stroked && !(filled && item.geom.is_closed()) {
            continue;
        }
        // 変換で線幅も拡大縮小される（回転・ミラーなら 1）
        let t = &item.transform;
        let o = t.apply(P { x: 0.0, y: 0.0 });
        let ux = t.apply(P { x: 1.0, y: 0.0 });
        let k = ((ux.x - o.x).powi(2) + (ux.y - o.y).powi(2)).sqrt();
        let w = item.style.width * k;
        if stroked && !widths.iter().any(|x| (x - w).abs() < 1e-9) {
            widths.push(w);
        }
        let mut msgs = Vec::new();
        let mut fixes = Vec::new();
        for (a, b) in segments(&item.geom) {
            let (a, b) = (t.apply(a), t.apply(b));
            let horiz = (a.y - b.y).abs() < 1e-6;
            let vert = (a.x - b.x).abs() < 1e-6;
            if !(horiz ^ vert) {
                continue;
            }
            let len = if horiz { (a.x - b.x).abs() } else { (a.y - b.y).abs() };
            if len * s < 2.0 {
                continue;
            }
            let (axis, c) = if horiz { ("y", a.y) } else { ("x", a.x) };
            let edges: Vec<f64> = if stroked { vec![c - w / 2.0, c + w / 2.0] } else { vec![c] };
            let off: Vec<f64> = edges.iter().map(|e| frac(e * s)).collect();
            if off.iter().all(|f| *f <= TOL) {
                continue;
            }
            let worst = off.iter().cloned().fold(0.0, f64::max);
            let m = format!("{axis}={} の辺が {} px ずれ", fmt(c), fmt(worst));
            if !msgs.contains(&m) {
                msgs.push(m);
            }
            // 線幅が整数画素なら、位置をずらせば揃う
            let fix = if !stroked || frac(w * s) <= TOL {
                let px = edges[0] * s;
                let d = (px.round() - px) / s;
                let d = if d.abs() < 1e-9 { (px.ceil() - px) / s } else { d };
                format!("{axis} を {}{} ずらす", if d > 0.0 { "+" } else { "" }, fmt(d))
            } else {
                format!("線幅 {} は {size} px で {} px（整数画素でない）", fmt(w), fmt(w * s))
            };
            if !fixes.contains(&fix) {
                fixes.push(fix);
            }
        }
        // 曲線の端
        let (mut cmsgs, mut cfixes) = (Vec::new(), Vec::new());
        if let Some(swap) = axis_swap(t) {
            for (is_x, q, r) in curve_extrema(&item.geom) {
                if r * k * s < 2.0 {
                    continue;
                }
                let q = t.apply(q);
                let is_x = is_x != swap;
                let (axis, c) = if is_x { ("x", q.x) } else { ("y", q.y) };
                let edges: Vec<f64> = if stroked { vec![c - w / 2.0, c + w / 2.0] } else { vec![c] };
                let off: Vec<f64> = edges.iter().map(|e| frac(e * s)).collect();
                if off.iter().all(|f| *f <= TOL) {
                    continue;
                }
                let worst = off.iter().cloned().fold(0.0, f64::max);
                let m = format!("曲線の端 {axis}={} が {} px ずれ", fmt(c), fmt(worst));
                if !cmsgs.contains(&m) {
                    cmsgs.push(m);
                }
                let fix = if !stroked || frac(w * s) <= TOL {
                    let px = edges[0] * s;
                    let d = (px.round() - px) / s;
                    let d = if d.abs() < 1e-9 { (px.ceil() - px) / s } else { d };
                    format!("端の {axis} が {}{} 動くように、位置か寸法を変える", if d > 0.0 { "+" } else { "" }, fmt(d))
                } else {
                    format!("線幅 {} は {size} px で {} px（整数画素でない）", fmt(w), fmt(w * s))
                };
                if !cfixes.contains(&fix) {
                    cfixes.push(fix);
                }
            }
        }
        merge_found(&mut found, item.entity, msgs, fixes);
        merge_found(&mut found_curve, item.entity, cmsgs, cfixes);
    }
    for w in widths {
        if frac(w * s) > TOL {
            rep.notes.push(format!(
                "線幅 {} は {size} px で {} px です。整数画素でないと、水平・垂直の線の片側が必ずにじみます",
                fmt(w),
                fmt(w * s)
            ));
        }
    }
    let to_issues = |found: Vec<(usize, Vec<String>, Vec<String>)>| -> Vec<PixelIssue> {
        found
            .into_iter()
            .map(|(entity, msgs, fixes)| PixelIssue {
                entity,
                id: recipe.entities.get(entity).map(|e| e.id.clone()).unwrap_or_default(),
                message: format!("{}（候補: {}）", msgs.join("、"), fixes.join(" / ")),
            })
            .collect()
    };
    rep.issues = to_issues(found);
    rep.curve_issues = to_issues(found_curve);
    rep
}

/// 図形ごとのずれの集まりに、見つかったものを重ねずに足す。
fn merge_found(found: &mut Vec<(usize, Vec<String>, Vec<String>)>, entity: usize, msgs: Vec<String>, fixes: Vec<String>) {
    if msgs.is_empty() {
        return;
    }
    match found.iter_mut().find(|(e, _, _)| *e == entity) {
        Some((_, m, f)) => {
            for x in msgs {
                if !m.contains(&x) {
                    m.push(x);
                }
            }
            for x in fixes {
                if !f.contains(&x) {
                    f.push(x);
                }
            }
        }
        None => found.push((entity, msgs, fixes)),
    }
}
