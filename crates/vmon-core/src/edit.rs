//! キャンバス上の編集（代表点・図形のドラッグ、式を数値に固定）。
//!
//! 方針（docs/design.md「ドラッグとパラメータ式の競合」）:
//! 式で決まっている項目はドラッグで書き換えない（その軸だけ動かない）。数値の項目だけ動かす。
//! 式を数値へ置き換えるのは [`freeze_field`] による明示操作だけ。

use crate::eval::Evaluation;
use crate::geom::{Geom, P, p};
use crate::recipe::{Num, Recipe};

#[derive(Debug, Clone, PartialEq)]
pub enum HandleKind {
    /// 点そのもの（x, y の項目）。
    Point { x: String, y: String },
    /// 矩形の右下（w, h を変える）。
    RectSize,
    /// 半径（中心からの距離で r を変える）。
    Radius,
    /// 円弧の角度（start / end）。
    ArcAngle { key: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    pub entity: usize,
    pub name: String,
    pub pos: P,
    pub kind: HandleKind,
    /// 書き換える項目。
    pub keys: Vec<String>,
    /// そのうち式で決まっていて動かせない項目。
    pub locked: Vec<String>,
}

impl Handle {
    pub fn fully_locked(&self) -> bool {
        !self.keys.is_empty() && self.locked.len() == self.keys.len()
    }
}

fn mk(recipe: &Recipe, entity: usize, name: &str, pos: P, kind: HandleKind, keys: &[&str]) -> Handle {
    let e = &recipe.entities[entity];
    let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    let locked = keys
        .iter()
        .filter(|k| e.field(k).is_none_or(Num::is_expr))
        .cloned()
        .collect();
    Handle {
        entity,
        name: name.to_string(),
        pos,
        kind,
        keys,
        locked,
    }
}

/// 図形の代表点（ドラッグできる点）。
pub fn handles(recipe: &Recipe, ev: &Evaluation, entity: usize) -> Vec<Handle> {
    let Some(Ok(ee)) = ev.entities.get(entity) else {
        return Vec::new();
    };
    let pt = |x: &str, y: &str| HandleKind::Point {
        x: x.into(),
        y: y.into(),
    };
    match &ee.geom {
        Geom::Line { a, b } => vec![
            mk(recipe, entity, "p1", *a, pt("x1", "y1"), &["x1", "y1"]),
            mk(recipe, entity, "p2", *b, pt("x2", "y2"), &["x2", "y2"]),
        ],
        Geom::Polyline { pts, .. } => pts
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let (kx, ky) = (format!("points.{i}.x"), format!("points.{i}.y"));
                mk(recipe, entity, &format!("p{i}"), *q, pt(&kx, &ky), &[&kx, &ky])
            })
            .collect(),
        Geom::Rect { x, y, w, h, .. } => vec![
            mk(recipe, entity, "tl", p(*x, *y), pt("x", "y"), &["x", "y"]),
            mk(recipe, entity, "br", p(x + w, y + h), HandleKind::RectSize, &["w", "h"]),
        ],
        Geom::Circle { c, r } => vec![
            mk(recipe, entity, "center", *c, pt("cx", "cy"), &["cx", "cy"]),
            mk(recipe, entity, "radius", p(c.x + r, c.y), HandleKind::Radius, &["r"]),
        ],
        Geom::Arc { c, r, start, end } => {
            let polar = |deg: f64| {
                let (s, co) = deg.to_radians().sin_cos();
                p(c.x + r * co, c.y + r * s)
            };
            vec![
                mk(recipe, entity, "center", *c, pt("cx", "cy"), &["cx", "cy"]),
                mk(
                    recipe,
                    entity,
                    "start",
                    polar(*start),
                    HandleKind::ArcAngle { key: "start".into() },
                    &["start"],
                ),
                mk(
                    recipe,
                    entity,
                    "end",
                    polar(*end),
                    HandleKind::ArcAngle { key: "end".into() },
                    &["end"],
                ),
                mk(
                    recipe,
                    entity,
                    "radius",
                    polar((start + end) / 2.0),
                    HandleKind::Radius,
                    &["r"],
                ),
            ]
        }
    }
}

pub fn snap(v: f64, step: Option<f64>) -> f64 {
    match step {
        Some(s) if s > 0.0 => (v / s).round() * s,
        _ => v,
    }
}

/// ドラッグの結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DragResult {
    /// 書き換えた項目。
    pub changed: Vec<String>,
    /// 式で決まっているため書き換えなかった項目。
    pub blocked: Vec<String>,
}

fn write(recipe: &mut Recipe, entity: usize, key: &str, v: f64, res: &mut DragResult) {
    let e = &mut recipe.entities[entity];
    match e.field(key) {
        Some(Num::Expr(_)) => res.blocked.push(key.to_string()),
        Some(Num::Lit(_)) | None => {
            e.set_field(key, Num::lit(v));
            res.changed.push(key.to_string());
        }
    }
}

/// 代表点をワールド座標 `to` へ動かす。`start_eval` はドラッグ開始時の評価結果。
pub fn drag_handle(
    recipe: &mut Recipe,
    start_eval: &Evaluation,
    h: &Handle,
    to: P,
    step: Option<f64>,
) -> DragResult {
    let mut res = DragResult::default();
    let Some(Ok(ee)) = start_eval.entities.get(h.entity) else {
        return res;
    };
    match &h.kind {
        HandleKind::Point { x, y } => {
            write(recipe, h.entity, x, snap(to.x, step), &mut res);
            write(recipe, h.entity, y, snap(to.y, step), &mut res);
        }
        HandleKind::RectSize => {
            let x0 = ee.value("x").unwrap_or(0.0);
            let y0 = ee.value("y").unwrap_or(0.0);
            write(recipe, h.entity, "w", snap(to.x, step) - x0, &mut res);
            write(recipe, h.entity, "h", snap(to.y, step) - y0, &mut res);
        }
        HandleKind::Radius => {
            if let Some((c, _)) = ee.geom.as_circle() {
                write(recipe, h.entity, "r", snap(to.dist(c), step).max(0.0), &mut res);
            }
        }
        HandleKind::ArcAngle { key } => {
            if let Some((c, _)) = ee.geom.as_circle() {
                let mut a = (to.y - c.y).atan2(to.x - c.x).to_degrees();
                let old = ee.value(key).unwrap_or(0.0);
                // 元の値に近い表現（±360）を選ぶ
                while a - old > 180.0 {
                    a -= 360.0;
                }
                while a - old < -180.0 {
                    a += 360.0;
                }
                let angle_step = step.map(|_| 15.0);
                write(recipe, h.entity, key, snap(a, angle_step), &mut res);
            }
        }
    }
    res
}

/// 図形の位置を決める項目（x 方向・y 方向）。
pub fn position_keys(recipe: &Recipe, entity: usize) -> Vec<(String, bool)> {
    let e = &recipe.entities[entity];
    match e.kind.as_str() {
        "line" => vec![
            ("x1".into(), true),
            ("y1".into(), false),
            ("x2".into(), true),
            ("y2".into(), false),
        ],
        "rect" => vec![("x".into(), true), ("y".into(), false)],
        "circle" | "arc" => vec![("cx".into(), true), ("cy".into(), false)],
        "polyline" => {
            let n = e.points.as_ref().map_or(0, Vec::len);
            (0..n)
                .flat_map(|i| [(format!("points.{i}.x"), true), (format!("points.{i}.y"), false)])
                .collect()
        }
        _ => Vec::new(),
    }
}

/// 図形全体を `delta` だけ動かす。基準点（最初の点）がスナップ位置に乗るように動かす。
pub fn move_entity(
    recipe: &mut Recipe,
    start_eval: &Evaluation,
    entity: usize,
    delta: P,
    step: Option<f64>,
) -> DragResult {
    let mut res = DragResult::default();
    let Some(Ok(ee)) = start_eval.entities.get(entity) else {
        return res;
    };
    let keys = position_keys(recipe, entity);
    let ref_x = keys.iter().find(|(_, is_x)| *is_x).and_then(|(k, _)| ee.value(k));
    let ref_y = keys.iter().find(|(_, is_x)| !*is_x).and_then(|(k, _)| ee.value(k));
    let dx = ref_x.map_or(delta.x, |r| snap(r + delta.x, step) - r);
    let dy = ref_y.map_or(delta.y, |r| snap(r + delta.y, step) - r);
    for (k, is_x) in keys {
        if let Some(v) = ee.value(&k) {
            write(recipe, entity, &k, v + if is_x { dx } else { dy }, &mut res);
        }
    }
    res
}

/// 式を、今の評価値の数値に置き換える（明示操作）。置き換えたら true。
pub fn freeze_field(recipe: &mut Recipe, ev: &Evaluation, entity: usize, key: &str) -> bool {
    let Some(Ok(ee)) = ev.entities.get(entity) else {
        return false;
    };
    let Some(v) = ee.value(key) else {
        return false;
    };
    if !matches!(recipe.entities[entity].field(key), Some(Num::Expr(_))) {
        return false;
    }
    recipe.entities[entity].set_field(key, Num::lit(v))
}

/// キャンバス上の点に最も近い図形（複製に当たったら元の図形）を返す。`tol` はワールド単位。
pub fn hit_test(ev: &Evaluation, q: P, tol: f64, include_construction: bool) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for item in ev.scene.iter().rev() {
        if item.construction && !include_construction {
            continue;
        }
        let Some(inv) = item.transform.inverse() else {
            continue;
        };
        let local = inv.apply(q);
        let half = item.style.width / 2.0;
        let filled = !matches!(item.style.fill, crate::eval::Paint::None);
        let d = if filled && item.geom.contains(local) {
            0.0
        } else {
            (item.geom.outline_distance(local) - half).max(0.0)
        };
        if d <= tol && best.is_none_or(|(_, bd)| d < bd - 1e-9) {
            best = Some((item.entity, d));
        }
    }
    best.map(|(i, _)| i)
}
