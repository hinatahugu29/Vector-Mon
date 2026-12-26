//! 2 つの図形を選んだときに付けられる拘束の候補（「関係を付ける」）。
//!
//! 図形の種類から意味のある拘束だけを挙げる。点どうしの一致は、いちばん近い代表点の組を選ぶ。

use crate::eval::Evaluation;
use crate::geom::{Geom, P};
use crate::recipe::{Constraint, Recipe};

/// 拘束の候補（表示名, 拘束）。
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub label: String,
    pub constraint: Constraint,
}

fn c(kind: &str, a: String, b: Option<String>, note: &str) -> Constraint {
    Constraint {
        kind: kind.into(),
        a: Some(a),
        b,
        enabled: true,
        note: Some(note.into()),
        ..Constraint::default()
    }
}

/// 線分として扱える参照（直線なら id、2 点の折れ線なら id.s0）。
fn line_ref(id: &str, g: &Geom) -> Option<String> {
    match g {
        Geom::Line { .. } => Some(id.to_string()),
        Geom::Polyline { pts, closed: false } if pts.len() == 2 => Some(format!("{id}.s0")),
        _ => None,
    }
}

fn is_circle(g: &Geom) -> bool {
    matches!(g, Geom::Circle { .. } | Geom::Arc { .. })
}

/// いちばん近い代表点の組（名前, 名前, 距離）。
fn nearest_points(ga: &Geom, gb: &Geom) -> Option<(String, String, f64)> {
    let pa = ga.named_points();
    let pb = gb.named_points();
    let mut best: Option<(String, String, f64)> = None;
    for (na, qa) in &pa {
        for (nb, qb) in &pb {
            let d = qa.dist(*qb);
            if best.as_ref().is_none_or(|b| d < b.2) {
                best = Some((na.clone(), nb.clone(), d));
            }
        }
    }
    best
}

fn nearest_named(g: &Geom, q: P) -> Option<String> {
    g.named_points()
        .into_iter()
        .min_by(|a, b| a.1.dist(q).total_cmp(&b.1.dist(q)))
        .map(|(n, _)| n)
}

/// 1 つの図形に付けられる拘束（水平・垂直など）。
pub fn suggest_single(recipe: &Recipe, ev: &Evaluation, a: usize) -> Vec<Suggestion> {
    let (Some(ea), Some(Ok(va))) = (recipe.entities.get(a), ev.entities.get(a)) else {
        return Vec::new();
    };
    let g = va.geom.base();
    let mut v = Vec::new();
    if let Some(l) = line_ref(&ea.id, g) {
        v.push(Suggestion { label: "水平にする".into(), constraint: c("horizontal", l.clone(), None, "水平") });
        v.push(Suggestion { label: "垂直にする".into(), constraint: c("vertical", l, None, "垂直") });
    }
    v
}

/// 2 つの図形に付けられる拘束の候補。`a` が基準（先に選んだ図形）。
pub fn suggest_pair(recipe: &Recipe, ev: &Evaluation, a: usize, b: usize) -> Vec<Suggestion> {
    if a == b {
        return Vec::new();
    }
    let (Some(ea), Some(eb)) = (recipe.entities.get(a), recipe.entities.get(b)) else {
        return Vec::new();
    };
    let (Some(Ok(va)), Some(Ok(vb))) = (ev.entities.get(a), ev.entities.get(b)) else {
        return Vec::new();
    };
    let (ga, gb) = (va.geom.base(), vb.geom.base());
    let (ia, ib) = (ea.id.as_str(), eb.id.as_str());
    let mut v = Vec::new();
    let mut push = |label: &str, k: &str, x: String, y: Option<String>, note: &str| {
        v.push(Suggestion { label: label.into(), constraint: c(k, x, y, note) });
    };
    let (la, lb) = (line_ref(ia, ga), line_ref(ib, gb));
    if let (Some(la), Some(lb)) = (&la, &lb) {
        push("平行にする", "parallel", la.clone(), Some(lb.clone()), "平行");
        push("直角にする", "perpendicular", la.clone(), Some(lb.clone()), "直角");
        push("長さをそろえる", "equal", format!("{ia}.length"), Some(format!("{ib}.length")), "長さが同じ");
    }
    if is_circle(ga) && is_circle(gb) {
        push("中心をそろえる（同心）", "concentric", ia.into(), Some(ib.into()), "同心");
        push("半径をそろえる", "equal", format!("{ia}.r"), Some(format!("{ib}.r")), "半径が同じ");
        push("接する", "tangent", ia.into(), Some(ib.into()), "接する");
    }
    match (&la, &lb, is_circle(ga), is_circle(gb)) {
        (Some(l), None, false, true) => {
            push("線を円に接する", "tangent", l.clone(), Some(ib.into()), "接する");
            push("円の中心を線上に", "point_on", format!("{ib}.center"), Some(l.clone()), "中心が線上");
        }
        (None, Some(l), true, false) => {
            push("線を円に接する", "tangent", l.clone(), Some(ia.into()), "接する");
            push("円の中心を線上に", "point_on", format!("{ia}.center"), Some(l.clone()), "中心が線上");
        }
        _ => {}
    }
    // 点の一致: いちばん近い代表点どうし
    if let Some((na, nb, _)) = nearest_points(ga, gb) {
        push(
            &format!("点を重ねる（{ia}.{na} と {ib}.{nb}）"),
            "coincident",
            format!("{ia}.{na}"),
            Some(format!("{ib}.{nb}")),
            "点が一致",
        );
        // a の点を b の線・円の上に
        if lb.is_some() || is_circle(gb) {
            let target = lb.clone().unwrap_or_else(|| ib.into());
            let q = gb.point(&nb).unwrap_or_default();
            if let Some(n) = nearest_named(ga, q) {
                push(&format!("{ia}.{n} を {ib} の上に"), "point_on", format!("{ia}.{n}"), Some(target), "点が線・円の上");
            }
        }
    }
    v
}
