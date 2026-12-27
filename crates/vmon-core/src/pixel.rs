//! 小さいサイズでの見え方: 水平・垂直の辺が画素の境目に乗っているか（にじまないか）を調べる。
//!
//! 線の辺は「中心 ± 線幅/2」、塗りだけの図形の辺はその位置そのもの。どちらも、指定の大きさに
//! 縮めたときに整数の画素位置へ来れば、その辺はにじまない。斜めの線と曲線は対象外（どのみち
//! アンチエイリアスがかかる）。2 px より短い辺は無視する。

use crate::eval::{Evaluation, Paint};
use crate::geom::{Geom, P};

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
        if msgs.is_empty() {
            continue;
        }
        match found.iter_mut().find(|(e, _, _)| *e == item.entity) {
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
            None => found.push((item.entity, msgs, fixes)),
        }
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
    for (entity, msgs, fixes) in found {
        let id = recipe.entities.get(entity).map(|e| e.id.clone()).unwrap_or_default();
        rep.issues.push(PixelIssue {
            entity,
            id,
            message: format!("{}（候補: {}）", msgs.join("、"), fixes.join(" / ")),
        });
    }
    rep
}
