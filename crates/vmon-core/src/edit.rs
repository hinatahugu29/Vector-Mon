//! キャンバス上の編集（代表点・図形のドラッグ、式を数値に固定）。
//!
//! 方針（docs/design.md「ドラッグとパラメータ式の競合」）:
//! 式で決まっている項目はドラッグで書き換えない（その軸だけ動かない）。数値の項目だけ動かす。
//! 式を数値へ置き換えるのは [`freeze_field`] による明示操作だけ。

use crate::eval::Evaluation;
use crate::geom::{Geom, P, nearest_fraction, p, point_at_fraction};
use crate::recipe::{Num, Param, Recipe};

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
    /// 楕円の右下（rx, ry を変える）。
    EllipseSize,
    /// トリムの端（trim_start / trim_end）。線に沿って動かす。
    Trim { key: String },
    /// 星の内側の半径（中心からの距離で inner を変える）。
    Inner,
    /// 正多角形・星の最初の頂点（中心からの距離で r、向きで rotation を変える。スナップ中の向きは 15° 刻み）。
    Vertex,
    /// 角丸の半径（`corner` 番目の頂点から辺に沿った距離で round を変える）。
    Round { corner: usize },
    /// パスの節点（`s` 番目の部分パスの `n` 番目）。取っ手（制御点）も一緒に動かす。
    Node { s: usize, n: usize },
    /// パスの取っ手（`out` なら出ていく側）。`mirror` なら、反対側の取っ手を一直線のまま（長さは保って）一緒に回す。
    Ctrl { s: usize, n: usize, out: bool, mirror: bool },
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
    let mut v = base_handles(recipe, ee, entity);
    v.extend(extra_handles(recipe, ee, entity));
    v
}

fn base_handles(recipe: &Recipe, ee: &crate::eval::EntityEval, entity: usize) -> Vec<Handle> {
    if let Some(e) = recipe.entities.get(entity).filter(|e| e.kind == "path") {
        // パス: 節点（p0, p1, …、部分パスをまたいで通し番号）と、その取っ手（in0, out0, …）
        let mut v = Vec::new();
        let mut k = 0;
        for (s, sp) in e.paths.iter().flatten().enumerate() {
            for (n, node) in sp.nodes.iter().enumerate() {
                let key = |f: &str| format!("paths.{s}.{n}.{f}");
                let at = |fx: &str, fy: &str| Some(p(ee.value(&key(fx))?, ee.value(&key(fy))?));
                let keys: Vec<String> = ["x", "y", "ix", "iy", "ox", "oy"].iter().filter(|f| node.get(f).is_some()).map(|f| key(f)).collect();
                let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
                v.push(mk(recipe, entity, &format!("p{k}"), at("x", "y").unwrap_or_default(), HandleKind::Node { s, n }, &refs));
                // 両側に取っ手があって一直線（なめらかな節点）なら、片方を動かすともう片方も回す
                let pos = at("x", "y").unwrap_or_default();
                let mirror = match (at("ix", "iy"), at("ox", "oy")) {
                    (Some(i), Some(o)) => {
                        let (a, b) = (pos.sub(i), o.sub(pos));
                        let (la, lb) = (a.dist(p(0.0, 0.0)), b.dist(p(0.0, 0.0)));
                        la > 1e-9 && lb > 1e-9 && a.dot(b) / (la * lb) > 0.999
                    }
                    _ => false,
                };
                for (name, fx, fy, out) in [("in", "ix", "iy", false), ("out", "ox", "oy", true)] {
                    if let Some(q) = at(fx, fy) {
                        let (kx, ky) = (key(fx), key(fy));
                        v.push(mk(recipe, entity, &format!("{name}{k}"), q, HandleKind::Ctrl { s, n, out, mirror }, &[&kx, &ky]));
                    }
                }
                k += 1;
            }
        }
        return v;
    }
    if recipe.entities.get(entity).is_some_and(|e| e.kind == "polygon") {
        // 正多角形・星は中心と外側の半径（最初の頂点）で動かす
        let c = p(ee.value("cx").unwrap_or(0.0), ee.value("cy").unwrap_or(0.0));
        let r = ee.value("r").unwrap_or(0.0);
        let a = ee.value("rotation").unwrap_or(-90.0).to_radians();
        let pt = HandleKind::Point { x: "cx".into(), y: "cy".into() };
        return vec![
            mk(recipe, entity, "center", c, pt, &["cx", "cy"]),
            mk(recipe, entity, "radius", p(c.x + r * a.cos(), c.y + r * a.sin()), HandleKind::Vertex, &["r", "rotation"]),
        ];
    }
    geom_handles(recipe, entity, &ee.geom)
}

/// 角丸をつける頂点（折れ線は 2 番目、多角形は最初の頂点）と、その前後の頂点。
fn round_corner(g: &Geom, closed_shape: bool) -> Option<(usize, P, P, P)> {
    let Geom::Polyline { pts, closed } = g else { return None };
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let k = if closed_shape || *closed { 0 } else { 1 };
    Some((k, pts[(k + n - 1) % n], pts[k], pts[(k + 1) % n]))
}

/// 折れ線の k 番目の角（前の点, 角, 次の点）。開いた折れ線の両端は角ではない。
fn corner_at(g: &Geom, k: usize) -> Option<(P, P, P)> {
    let Geom::Polyline { pts, closed } = g else { return None };
    let n = pts.len();
    if n < 3 || k >= n || (!*closed && (k == 0 || k == n - 1)) {
        return None;
    }
    Some((pts[(k + n - 1) % n], pts[k], pts[(k + 1) % n]))
}

/// トリムの点がたどる線の元の図形: 直線・円弧・開いた折れ線は元の図形、閉じた形・パスはトリムする前に描く形。
fn trim_source<'a>(e: &crate::recipe::Entity, ee: &'a crate::eval::EntityEval) -> &'a Geom {
    if matches!(e.kind.as_str(), "line" | "arc") || (e.kind == "polyline" && !e.closed) {
        return ee.geom.base();
    }
    let trimmed = ee.value("trim_start").unwrap_or(0.0) > 0.0 || ee.value("trim_end").unwrap_or(1.0) < 1.0;
    match &ee.geom {
        Geom::Path { base, .. } if trimmed => base,
        g => g,
    }
}

/// 追加の寸法（トリム・星の内側・角丸）を動かす点。書かれている項目だけ。
fn extra_handles(recipe: &Recipe, ee: &crate::eval::EntityEval, entity: usize) -> Vec<Handle> {
    let e = &recipe.entities[entity];
    let base = ee.geom.base();
    let mut v = Vec::new();
    // 楕円の円弧: 開始角・終了角の点（角度は中心からの向きなので、その向きの線と楕円の交点）
    if e.kind == "ellipse"
        && let Geom::Ellipse { c, rx, ry } = base
    {
        for key in ["start", "end"] {
            if e.field(key).is_some()
                && let Some(deg) = ee.value(key)
            {
                let (s, co) = deg.to_radians().sin_cos();
                let k = 1.0 / ((co / rx).powi(2) + (s / ry).powi(2)).sqrt().max(1e-12);
                v.push(mk(recipe, entity, key, p(c.x + co * k, c.y + s * k), HandleKind::ArcAngle { key: key.into() }, &[key]));
            }
        }
    }
    let track = trim_source(e, ee);
    for key in ["trim_start", "trim_end"] {
        if e.field(key).is_some()
            && let Some(t) = ee.value(key)
            && let Some(q) = point_at_fraction(track, t)
        {
            v.push(mk(recipe, entity, key, q, HandleKind::Trim { key: key.into() }, &[key]));
        }
    }
    if e.kind == "polygon"
        && e.inner.is_some()
        && let Geom::Polyline { pts, .. } = base
        && pts.len() > 1
    {
        v.push(mk(recipe, entity, "inner", pts[1], HandleKind::Inner, &["inner"]));
    }
    // 角ごとの角丸: 書いてある角それぞれに点を出す
    if let Some(rs) = &e.rounds {
        for k in 0..rs.len() {
            let key = format!("rounds.{k}");
            if let (Some(r), Some((a, b, c))) = (ee.value(&key), corner_at(base, k)) {
                let u = a.sub(b);
                let l = u.len();
                let half = corner_half_angle(a, b, c);
                if l > 1e-9 {
                    let t = if half > 1e-6 { (r / half.tan()).min(l / 2.0).min(c.dist(b) / 2.0) } else { 0.0 };
                    v.push(mk(recipe, entity, &key, b.add(u.scale(t / l)), HandleKind::Round { corner: k }, &[key.as_str()]));
                }
            }
        }
        return v;
    }
    if e.round.is_some()
        && let Some(r) = ee.value("round")
        && let Some((k, a, b, _)) = round_corner(base, e.kind == "polygon")
    {
        let u = a.sub(b);
        let l = u.len();
        if l > 1e-9 {
            // 接点までの距離 t = r / tan(半角)。表示は辺の半分まで
            let c = round_corner(base, e.kind == "polygon").unwrap().3;
            let half = corner_half_angle(a, b, c);
            let t = if half > 1e-6 { (r / half.tan()).min(l / 2.0) } else { 0.0 };
            v.push(mk(recipe, entity, "round", b.add(u.scale(t / l)), HandleKind::Round { corner: k }, &["round"]));
        }
    }
    v
}

fn corner_half_angle(a: P, b: P, c: P) -> f64 {
    let (u, w) = (a.sub(b), c.sub(b));
    let (lu, lw) = (u.len(), w.len());
    if lu < 1e-9 || lw < 1e-9 {
        return 0.0;
    }
    (u.dot(w) / (lu * lw)).clamp(-1.0, 1.0).acos() / 2.0
}

fn geom_handles(recipe: &Recipe, entity: usize, g: &Geom) -> Vec<Handle> {
    let pt = |x: &str, y: &str| HandleKind::Point {
        x: x.into(),
        y: y.into(),
    };
    match g {
        // 角丸・閉じた円弧・多角形・トリムは、元の図形の代表点で編集する
        Geom::Path { base, .. } => geom_handles(recipe, entity, base),
        Geom::Ellipse { c, rx, ry } => vec![
            mk(recipe, entity, "center", *c, pt("cx", "cy"), &["cx", "cy"]),
            mk(recipe, entity, "size", p(c.x + rx, c.y + ry), HandleKind::EllipseSize, &["rx", "ry"]),
        ],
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
        HandleKind::Ctrl { s, n, out, mirror } => {
            let key = |f: &str| format!("paths.{s}.{n}.{f}");
            let (mx, my, ox, oy) = if *out { ("ox", "oy", "ix", "iy") } else { ("ix", "iy", "ox", "oy") };
            let to = p(snap(to.x, step), snap(to.y, step));
            write(recipe, h.entity, &key(mx), to.x, &mut res);
            write(recipe, h.entity, &key(my), to.y, &mut res);
            if *mirror
                && let (Some(nx), Some(ny), Some(qx), Some(qy)) = (ee.value(&key("x")), ee.value(&key("y")), ee.value(&key(ox)), ee.value(&key(oy)))
            {
                let node = p(nx, ny);
                let len = p(qx, qy).dist(node);
                let d = to.sub(node);
                let l = d.dist(p(0.0, 0.0));
                if l > 1e-9 {
                    let q = node.sub(d.scale(len / l));
                    write(recipe, h.entity, &key(ox), q.x, &mut res);
                    write(recipe, h.entity, &key(oy), q.y, &mut res);
                }
            }
        }
        HandleKind::Node { s, n } => {
            let key = |f: &str| format!("paths.{s}.{n}.{f}");
            let old = p(ee.value(&key("x")).unwrap_or(0.0), ee.value(&key("y")).unwrap_or(0.0));
            let new = p(snap(to.x, step), snap(to.y, step));
            write(recipe, h.entity, &key("x"), new.x, &mut res);
            write(recipe, h.entity, &key("y"), new.y, &mut res);
            // 取っ手は節点と同じだけ動かす（曲線の形を保つ）
            for (f, d) in [("ix", new.x - old.x), ("iy", new.y - old.y), ("ox", new.x - old.x), ("oy", new.y - old.y)] {
                if let Some(v) = ee.value(&key(f)) {
                    write(recipe, h.entity, &key(f), v + d, &mut res);
                }
            }
        }
        HandleKind::RectSize => {
            let x0 = ee.value("x").unwrap_or(0.0);
            let y0 = ee.value("y").unwrap_or(0.0);
            write(recipe, h.entity, "w", snap(to.x, step) - x0, &mut res);
            write(recipe, h.entity, "h", snap(to.y, step) - y0, &mut res);
        }
        HandleKind::Trim { key } => {
            let e = recipe.entities[h.entity].clone();
            if let Some(t) = nearest_fraction(trim_source(&e, ee), to) {
                let t = snap(t, step.map(|_| 0.05));
                // 始まりと終わりが重ならないように
                let t = if key == "trim_start" {
                    t.min(ee.value("trim_end").unwrap_or(1.0) - 0.05).max(0.0)
                } else {
                    t.max(ee.value("trim_start").unwrap_or(0.0) + 0.05).min(1.0)
                };
                write(recipe, h.entity, key, t, &mut res);
            }
        }
        HandleKind::Vertex => {
            let c = p(ee.value("cx").unwrap_or(0.0), ee.value("cy").unwrap_or(0.0));
            write(recipe, h.entity, "r", snap(to.dist(c), step).max(0.0), &mut res);
            if to.dist(c) > 1e-9 {
                let old = ee.value("rotation").unwrap_or(-90.0);
                let mut a = (to.y - c.y).atan2(to.x - c.x).to_degrees();
                // 元の値に近い表現（±360）を選ぶ
                while a - old > 180.0 {
                    a -= 360.0;
                }
                while a - old < -180.0 {
                    a += 360.0;
                }
                write(recipe, h.entity, "rotation", snap(a, step.map(|_| 15.0)), &mut res);
            }
        }
        HandleKind::Inner => {
            let c = p(ee.value("cx").unwrap_or(0.0), ee.value("cy").unwrap_or(0.0));
            write(recipe, h.entity, "inner", snap(to.dist(c), step).max(0.0), &mut res);
        }
        HandleKind::Round { corner } => {
            if recipe.entities[h.entity].rounds.is_some() {
                if let Some((a, b, c)) = corner_at(ee.geom.base(), *corner) {
                    let u = a.sub(b);
                    let l = u.len();
                    let half = corner_half_angle(a, b, c);
                    if l > 1e-9 && half > 1e-6 {
                        let t = (to.sub(b).dot(u) / l).clamp(0.0, l / 2.0);
                        let r = snap(t * half.tan(), step.map(|s| s / 2.0)).max(0.0);
                        write(recipe, h.entity, &format!("rounds.{corner}"), r, &mut res);
                    }
                }
                return res;
            }
            let is_polygon = recipe.entities[h.entity].kind == "polygon";
            if let Some((k, a, b, c)) = round_corner(ee.geom.base(), is_polygon)
                && k == *corner
            {
                let u = a.sub(b);
                let l = u.len();
                let half = corner_half_angle(a, b, c);
                if l > 1e-9 && half > 1e-6 {
                    let t = (to.sub(b).dot(u) / l).clamp(0.0, l / 2.0);
                    let r = snap(t * half.tan(), step.map(|s| s / 2.0)).max(0.0);
                    write(recipe, h.entity, "round", r, &mut res);
                }
            }
        }
        HandleKind::EllipseSize => {
            let cx = ee.value("cx").unwrap_or(0.0);
            let cy = ee.value("cy").unwrap_or(0.0);
            write(recipe, h.entity, "rx", snap((to.x - cx).abs(), step), &mut res);
            write(recipe, h.entity, "ry", snap((to.y - cy).abs(), step), &mut res);
        }
        HandleKind::Radius => {
            let c = ee.geom.as_circle().map(|(c, _)| c).or_else(|| Some(p(ee.value("cx")?, ee.value("cy")?)));
            if let Some(c) = c {
                write(recipe, h.entity, "r", snap(to.dist(c), step).max(0.0), &mut res);
            }
        }
        HandleKind::ArcAngle { key } => {
            let c = ee.geom.as_circle().map(|(c, _)| c).or_else(|| Some(p(ee.value("cx")?, ee.value("cy")?)));
            if let Some(c) = c {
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
        "circle" | "arc" | "ellipse" | "polygon" => vec![("cx".into(), true), ("cy".into(), false)],
        "polyline" => {
            let n = e.points.as_ref().map_or(0, Vec::len);
            (0..n)
                .flat_map(|i| [(format!("points.{i}.x"), true), (format!("points.{i}.y"), false)])
                .collect()
        }
        // パス: 節点と取っ手のすべて（最初の節点が基準点）
        "path" => e.field_keys().into_iter().filter(|k| k.starts_with("paths.")).map(|k| {
            let is_x = k.ends_with(".x") || k.ends_with(".ix") || k.ends_with(".ox");
            (k, is_x)
        }).collect(),
        _ => Vec::new(),
    }
}

/// 節点（位置・入る側・出る側の取っ手）からパスの節点を作る（値は数値）。
fn lit_node(q: P, hi: Option<P>, ho: Option<P>) -> crate::recipe::Node {
    crate::recipe::Node {
        x: Num::lit(q.x),
        y: Num::lit(q.y),
        ix: hi.map(|h| Num::lit(h.x)),
        iy: hi.map(|h| Num::lit(h.y)),
        ox: ho.map(|h| Num::lit(h.x)),
        oy: ho.map(|h| Num::lit(h.y)),
        extra: Default::default(),
    }
}

/// 節点を並べたパス（ペンツール用）。
pub fn pen_path_entity(id: String, nodes: &[(P, Option<P>, Option<P>)], closed: bool) -> crate::recipe::Entity {
    let mut e = crate::recipe::Entity::new_default("path", id);
    e.paths = Some(vec![crate::recipe::SubPath { closed, nodes: nodes.iter().map(|(q, i, o)| lit_node(*q, *i, *o)).collect(), extra: Default::default() }]);
    e
}

/// 点を順に通るなめらかな曲線のパス（曲線ツール用）。
pub fn smooth_path_entity(id: String, pts: &[P], closed: bool) -> crate::recipe::Entity {
    let nodes: Vec<(P, Option<P>, Option<P>)> = pts.iter().zip(crate::geom::smooth_handles(pts, closed)).map(|(q, (i, o))| (*q, i, o)).collect();
    pen_path_entity(id, &nodes, closed)
}

/// パスの評価済みの節点（位置・入る側・出る側）。部分パス `s` のぶん。
fn path_nodes(ev: &Evaluation, entity: usize, s: usize, count: usize) -> Vec<(P, Option<P>, Option<P>)> {
    let Some(Ok(ee)) = ev.entities.get(entity) else { return Vec::new() };
    let v = |n: usize, f: &str| ee.value(&format!("paths.{s}.{n}.{f}"));
    (0..count)
        .map(|n| {
            let pair = |fx: &str, fy: &str| Some(p(v(n, fx)?, v(n, fy)?));
            (pair("x", "y").unwrap_or_default(), pair("ix", "iy"), pair("ox", "oy"))
        })
        .collect()
}

/// パスの節点を消す（部分パスに 2 つは残す）。
pub fn delete_path_node(recipe: &mut Recipe, entity: usize, s: usize, n: usize) -> Result<(), String> {
    let sp = recipe.entities.get_mut(entity).and_then(|e| e.paths.as_mut()).and_then(|p| p.get_mut(s)).ok_or("その節点はありません")?;
    if n >= sp.nodes.len() {
        return Err("その節点はありません".into());
    }
    if sp.nodes.len() <= 2 {
        return Err("節点は 2 つより少なくできません（図形ごと消すときは、節点を選ばずに Delete）".into());
    }
    sp.nodes.remove(n);
    Ok(())
}

/// 節点を角（取っ手なし）となめらか（前後の節点に合わせた取っ手）で切り替える。なめらかにしたら true。
pub fn toggle_node_smooth(recipe: &mut Recipe, ev: &Evaluation, entity: usize, s: usize, n: usize) -> Option<bool> {
    let sp = recipe.entities.get(entity)?.paths.as_ref()?.get(s)?;
    let (count, closed) = (sp.nodes.len(), sp.closed);
    let node = sp.nodes.get(n)?;
    let has = node.ix.is_some() || node.ox.is_some();
    let nodes = path_nodes(ev, entity, s, count);
    let node = &mut recipe.entities[entity].paths.as_mut()?[s].nodes[n];
    if has {
        // 角にする
        (node.ix, node.iy, node.ox, node.oy) = (None, None, None, None);
        return Some(false);
    }
    let pts: Vec<P> = nodes.iter().map(|q| q.0).collect();
    let (mut hi, mut ho) = crate::geom::smooth_handles(&pts, closed)[n];
    // 開いた線の端は、となりの節点への向きに 1/3 の長さの取っ手を 1 本だけ
    if hi.is_none() && ho.is_none() && count >= 2 {
        let q = pts[n];
        if n == 0 {
            ho = Some(q.add(pts[1].sub(q).scale(1.0 / 3.0)));
        } else {
            hi = Some(q.add(pts[n - 1].sub(q).scale(1.0 / 3.0)));
        }
    }
    // 位置は元の書き方（式なら式）のまま、取っ手だけを書く
    (node.ix, node.iy) = (hi.map(|h| Num::lit(h.x)), hi.map(|h| Num::lit(h.y)));
    (node.ox, node.oy) = (ho.map(|h| Num::lit(h.x)), ho.map(|h| Num::lit(h.y)));
    Some(true)
}

/// 節点 `n` と次の節点の間の真ん中に節点を足す（曲線なら形を変えずに 2 つに分ける）。足した節点の番号。
pub fn insert_path_node(recipe: &mut Recipe, ev: &Evaluation, entity: usize, s: usize, n: usize) -> Option<usize> {
    let sp = recipe.entities.get(entity)?.paths.as_ref()?.get(s)?;
    let (count, closed) = (sp.nodes.len(), sp.closed);
    if n >= count || (!closed && n + 1 >= count) {
        return None;
    }
    let nodes = path_nodes(ev, entity, s, count);
    let m = (n + 1) % count;
    let (a, b) = (nodes[n], nodes[m]);
    let sp = &mut recipe.entities[entity].paths.as_mut()?[s];
    let new = if a.2.is_some() || b.1.is_some() {
        let [c1, c2, mid, d1, d2] = crate::geom::split_cubic(a.0, a.2.unwrap_or(a.0), b.1.unwrap_or(b.0), b.0, 0.5);
        // 前後の節点の取っ手を、分けた曲線のものに書き換える（式の取っ手はそのまま）
        let set = |slot: &mut Option<Num>, v: f64| {
            if !slot.as_ref().is_some_and(Num::is_expr) {
                *slot = Some(Num::lit(v));
            }
        };
        let na = &mut sp.nodes[n];
        set(&mut na.ox, c1.x);
        set(&mut na.oy, c1.y);
        let nb = &mut sp.nodes[m];
        set(&mut nb.ix, d2.x);
        set(&mut nb.iy, d2.y);
        lit_node(mid, Some(c2), Some(d1))
    } else {
        lit_node(a.0.add(b.0).scale(0.5), None, None)
    };
    sp.nodes.insert(n + 1, new);
    Some(n + 1)
}

/// パスの取っ手を、節点を通るなめらかな曲線になるように付け直す（式の取っ手は残す）。直した節点の数を返す。
pub fn smooth_path(recipe: &mut Recipe, ev: &Evaluation, entity: usize) -> usize {
    let Some(Ok(ee)) = ev.entities.get(entity) else { return 0 };
    let Some(sps) = recipe.entities.get_mut(entity).and_then(|e| e.paths.as_mut()) else { return 0 };
    let mut count = 0;
    for (s, sp) in sps.iter_mut().enumerate() {
        let pts: Vec<P> = (0..sp.nodes.len())
            .map(|n| p(ee.value(&format!("paths.{s}.{n}.x")).unwrap_or(0.0), ee.value(&format!("paths.{s}.{n}.y")).unwrap_or(0.0)))
            .collect();
        for (node, (hi, ho)) in sp.nodes.iter_mut().zip(crate::geom::smooth_handles(&pts, sp.closed)) {
            let set = |slot: &mut Option<Num>, v: Option<f64>| {
                if !slot.as_ref().is_some_and(Num::is_expr) {
                    *slot = v.map(Num::lit);
                }
            };
            set(&mut node.ix, hi.map(|h| h.x));
            set(&mut node.iy, hi.map(|h| h.y));
            set(&mut node.ox, ho.map(|h| h.x));
            set(&mut node.oy, ho.map(|h| h.y));
            count += 1;
        }
    }
    count
}

/// パスの取っ手をすべて外し、節点を直線でつなぐ。
pub fn straighten_path(recipe: &mut Recipe, entity: usize) {
    for sp in recipe.entities.get_mut(entity).and_then(|e| e.paths.as_mut()).into_iter().flatten() {
        for node in &mut sp.nodes {
            (node.ix, node.iy, node.ox, node.oy) = (None, None, None, None);
        }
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

/// `move_entity` で図形がどれだけ動くか（位置の基準の点をスナップに乗せた動き）。
/// まとめて動かすときは、先頭の図形のこの動きをほかの図形にもそのまま使う（並びを崩さないため）。
pub fn snapped_delta(recipe: &Recipe, start_eval: &Evaluation, entity: usize, delta: P, step: Option<f64>) -> P {
    let Some(Ok(ee)) = start_eval.entities.get(entity) else {
        return delta;
    };
    let keys = position_keys(recipe, entity);
    let ref_x = keys.iter().find(|(_, is_x)| *is_x).and_then(|(k, _)| ee.value(k));
    let ref_y = keys.iter().find(|(_, is_x)| !*is_x).and_then(|(k, _)| ee.value(k));
    p(
        ref_x.map_or(delta.x, |r| snap(r + delta.x, step) - r),
        ref_y.map_or(delta.y, |r| snap(r + delta.y, step) - r),
    )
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

/// 項目名から、パラメータ名の案を作る（`badge` の `cx` → `badge_cx`、`points.1.x` → `badge_p1x`）。
pub fn suggest_param_name(recipe: &Recipe, entity_id: &str, key: &str) -> String {
    let key = match key.strip_prefix("points.") {
        Some(rest) => format!("p{}", rest.replace('.', "")),
        None => key.to_string(),
    };
    let base: String = format!("{entity_id}_{key}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    unique_param_name(recipe, &base)
}

fn unique_param_name(recipe: &Recipe, base: &str) -> String {
    if recipe.parameters.get(base).is_none() {
        return base.to_string();
    }
    (2..).map(|n| format!("{base}{n}")).find(|n| recipe.parameters.get(n).is_none()).unwrap()
}

/// パラメータの範囲と刻みの案（値の大きさから）。
pub fn suggest_param_range(recipe: &Recipe, value: f64, step: f64) -> (Option<f64>, Option<f64>, Option<f64>) {
    let size = match (&recipe.canvas.width, &recipe.canvas.height) {
        (Num::Lit(w), Num::Lit(h)) => w.max(*h),
        _ => 24.0,
    };
    let min = if value >= 0.0 { 0.0 } else { (value * 2.0).min(-size) };
    let max = (value * 2.0).max(size / 2.0).max(min + step);
    (Some(min), Some(max), Some(step))
}

/// 図形の項目（数値）をパラメータにする: 今の値で `$名前` を作り、項目を `$名前` に置き換える。
/// 作った名前を返す。項目が式なら何もしない。
pub fn promote_to_param(recipe: &mut Recipe, entity: usize, key: &str, step: f64) -> Option<String> {
    let e = recipe.entities.get(entity)?;
    let Some(Num::Lit(v)) = e.field(key).cloned() else {
        return None;
    };
    let name = suggest_param_name(recipe, &e.id, key);
    let (min, max, step) = suggest_param_range(recipe, v, step);
    recipe.parameters.0.push(Param { name: name.clone(), value: Num::lit(v), min, max, step, group: None });
    recipe.entities[entity].set_field(key, Num::Expr(format!("${name}")));
    Some(name)
}

/// 入力が未定義のパラメータ 1 つだけ（`$gap`）なら、そのパラメータを `value` で作る。作ったら名前を返す。
pub fn create_missing_param(recipe: &mut Recipe, n: &Num, value: f64, step: f64) -> Option<String> {
    let Num::Expr(s) = n else { return None };
    let name = s.trim().strip_prefix('$')?;
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || recipe.parameters.get(name).is_some() {
        return None;
    }
    let (min, max, step) = suggest_param_range(recipe, value, step);
    recipe.parameters.0.push(Param { name: name.to_string(), value: Num::lit(value), min, max, step, group: None });
    Some(name.to_string())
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

/// 項目の式が（他の図形・パラメータを通して間接的にも）依存している、数値のパラメータを集める。
pub fn param_dependencies(recipe: &Recipe, entity: usize, keys: &[String]) -> Vec<String> {
    use crate::expr::{collect_refs, parse};
    use std::collections::HashSet;

    fn visit_expr(
        recipe: &Recipe,
        s: &str,
        out: &mut Vec<String>,
        seen_vars: &mut HashSet<String>,
        seen_ids: &mut HashSet<String>,
    ) {
        let Ok(ast) = parse(s) else { return };
        let (mut vars, mut ids) = (Vec::new(), Vec::new());
        collect_refs(&ast, &mut vars, &mut ids);
        for v in vars {
            if !seen_vars.insert(v.clone()) {
                continue;
            }
            let num = match recipe.parameters.get(&v) {
                Some(p) => Some(&p.value),
                None => match v.as_str() {
                    "width" | "cx" => Some(&recipe.canvas.width),
                    "height" | "cy" => Some(&recipe.canvas.height),
                    "pad" => Some(&recipe.canvas.padding),
                    _ => None,
                },
            };
            match num {
                Some(Num::Lit(_)) if recipe.parameters.get(&v).is_some() => out.push(v),
                Some(Num::Expr(e)) => visit_expr(recipe, &e.clone(), out, seen_vars, seen_ids),
                _ => {}
            }
        }
        for id in ids {
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            if let Some(i) = recipe.entity_index(&id) {
                let e = &recipe.entities[i];
                for k in e.field_keys() {
                    if let Some(Num::Expr(s)) = e.field(&k) {
                        visit_expr(recipe, s, out, seen_vars, seen_ids);
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    let (mut sv, mut si) = (HashSet::new(), HashSet::new());
    let e = &recipe.entities[entity];
    for k in keys {
        if let Some(Num::Expr(s)) = e.field(k) {
            visit_expr(recipe, s, &mut out, &mut sv, &mut si);
        }
    }
    out
}

/// パラメータ `name` を少し動かすと描かれ方が変わる図形（番号の昇順）。
/// 式・`style`・モディファイア・式のパラメータを通した間接の影響もまとめて拾う。
/// 今の値の近くで変わるものだけなので、`min(…)` などで今は効いていない図形は入らない。
/// 刻み（`step`）があればその分、なければ値の 1%（最低 0.01）だけ上下に動かして比べる。
pub fn param_affects(recipe: &Recipe, ev: &Evaluation, name: &str) -> Vec<usize> {
    use crate::eval::SceneItem;
    let Some(i) = recipe.parameters.0.iter().position(|p| p.name == name) else { return Vec::new() };
    let Some(v) = ev.param(name) else { return Vec::new() };
    let d = recipe.parameters.0[i].step.filter(|s| *s > 0.0).unwrap_or(0.01 * v.abs().max(1.0));
    let by_entity = |scene: &[SceneItem]| {
        let mut m: std::collections::BTreeMap<usize, Vec<SceneItem>> = Default::default();
        for it in scene {
            let mut it = it.clone();
            // 線のない図形の線幅・線端は見た目に出ない
            if it.style.stroke == crate::eval::Paint::None {
                it.style.width = 0.0;
                it.style.cap = crate::eval::ResolvedStyle::default().cap;
                it.style.join = crate::eval::ResolvedStyle::default().join;
            }
            m.entry(it.entity).or_default().push(it);
        }
        m
    };
    let base = by_entity(&ev.scene);
    let mut out = std::collections::BTreeSet::new();
    for dv in [d, -d] {
        let mut r = recipe.clone();
        r.parameters.0[i].value = Num::Lit(v + dv);
        let moved = by_entity(&crate::evaluate(&r).scene);
        for k in base.keys().chain(moved.keys()) {
            if base.get(k) != moved.get(k) {
                out.insert(*k);
            }
        }
    }
    out.into_iter().filter(|k| *k < recipe.entities.len()).collect()
}

/// パラメータ調整ドラッグ（Shift+ドラッグ）。代表点 `handle_name` が `to` に近づくように、
/// その点の式が依存しているパラメータを動かす。式はそのまま残り、設計意図（関係）は壊れない。
/// 変えたパラメータと値を返す。`start` はドラッグ開始時のレシピ。
pub fn drag_params(
    recipe: &mut Recipe,
    start: &Recipe,
    entity: usize,
    handle_name: &str,
    to: P,
) -> Result<Vec<(String, f64)>, String> {
    let start_ev = crate::evaluate(start);
    let Some(h0) = handles(start, &start_ev, entity)
        .into_iter()
        .find(|h| h.name == handle_name)
    else {
        return Err("代表点が見つかりません".into());
    };
    let names = param_dependencies(start, entity, &h0.keys);
    if names.is_empty() {
        return Err("この点の式は数値のパラメータに依存していません（Shift なしでドラッグしてください）".into());
    }
    let x0: Vec<f64> = names
        .iter()
        .map(|n| match start.parameters.get(n).map(|p| &p.value) {
            Some(Num::Lit(v)) => *v,
            _ => 0.0,
        })
        .collect();
    let bounds: Vec<(f64, f64, Option<f64>)> = names
        .iter()
        .map(|n| {
            let p = start.parameters.get(n).unwrap();
            (p.min.unwrap_or(f64::NEG_INFINITY), p.max.unwrap_or(f64::INFINITY), p.step)
        })
        .collect();
    let pos_of = |x: &[f64]| -> Option<P> {
        let mut r = start.clone();
        for (n, v) in names.iter().zip(x) {
            r.parameters.get_mut(n)?.value = Num::Lit(*v);
        }
        let ev = crate::evaluate(&r);
        handles(&r, &ev, entity)
            .into_iter()
            .find(|h| h.name == handle_name)
            .map(|h| h.pos)
    };
    // 元の値からの変化を小さく保つ重み（自由度が余るとき、なるべく少なく動かす）。
    // 重みはパラメータごとに「1 動かすと点がどれだけ動くか」を掛けて、点の動きの大きさにそろえる
    // （角度（度）のように単位が違うパラメータでも、届かずに止まらないように）。
    let n = names.len();
    let mut x = x0.clone();
    let Some(mut q) = pos_of(&x) else {
        return Err("評価できません".into());
    };
    let scale: Vec<f64> = (0..n)
        .map(|j| {
            let mut xp = x0.clone();
            xp[j] += 1e-4;
            pos_of(&xp).map_or(1.0, |qp| (qp.dist(q) / 1e-4).clamp(1e-3, 1e3))
        })
        .collect();
    // 1 回目は重みを付けて「なるべく少なく動かす」向きを決め、2 回目は重みをごく小さくして点を目標まで届かせる
    for w in [0.05, 1e-4] {
        let residual = |x: &[f64], q: P| -> Vec<f64> {
            let mut r = vec![q.x - to.x, q.y - to.y];
            r.extend(x.iter().zip(&x0).zip(&scale).map(|((a, b), s)| w * s * (a - b)));
            r
        };
        let mut r = residual(&x, q);
        let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
        let mut lambda = 1e-3;
        for _ in 0..30 {
            let h = 1e-5;
            let m = r.len();
            let mut jac = vec![vec![0.0; n]; m];
            for j in 0..n {
                let mut xp = x.clone();
                xp[j] += h;
                let Some(qp) = pos_of(&xp) else { continue };
                let rp = residual(&xp, qp);
                for i in 0..m {
                    jac[i][j] = (rp[i] - r[i]) / h;
                }
            }
            let mut a = vec![vec![0.0; n]; n];
            let mut g = vec![0.0; n];
            for i in 0..m {
                for j in 0..n {
                    g[j] -= jac[i][j] * r[i];
                    for k in 0..n {
                        a[j][k] += jac[i][j] * jac[i][k];
                    }
                }
            }
            let mut improved = false;
            for _ in 0..8 {
                let mut al = a.clone();
                for (j, row) in al.iter_mut().enumerate() {
                    row[j] += lambda;
                }
                let Some(d) = crate::solve::solve_linear(al, g.clone()) else {
                    lambda *= 10.0;
                    continue;
                };
                let xn: Vec<f64> = x
                    .iter()
                    .zip(&d)
                    .zip(&bounds)
                    .map(|((v, dv), (lo, hi, _))| (v + dv).clamp(*lo, *hi))
                    .collect();
                if let Some(qn) = pos_of(&xn) {
                    let rn = residual(&xn, qn);
                    if cost(&rn) < cost(&r) {
                        x = xn;
                        q = qn;
                        r = rn;
                        lambda = (lambda / 3.0).max(1e-9);
                        improved = true;
                        break;
                    }
                }
                lambda *= 4.0;
            }
            if !improved {
                break;
            }
        }
    }
    let _ = q;
    let mut changed = Vec::new();
    for ((name, v), (lo, hi, step)) in names.iter().zip(&x).zip(&bounds) {
        let v = match step {
            Some(s) if *s > 0.0 => (v / s).round() * s,
            _ => *v,
        }
        .clamp(*lo, *hi);
        let v = crate::recipe::round4(v);
        if let Some(p) = recipe.parameters.get_mut(name) {
            if p.value != Num::Lit(v) {
                changed.push((name.clone(), v));
            }
            p.value = Num::Lit(v);
        }
    }
    Ok(changed)
}

/// 星の作図の角の数と、内側の半径の割合。
pub const STAR_SIDES: usize = 5;
pub const STAR_INNER: f64 = 0.45;

/// キャンバス上のドラッグ（a → b）から新しい図形を作る。小さすぎれば None。`star` は角 5 つの polygon を作る。
pub fn entity_from_drag(kind: &str, id: String, a: P, b: P) -> Option<crate::recipe::Entity> {
    use crate::recipe::Entity;
    let mut e = Entity::new_default(kind, id);
    let lit = |v: f64| Some(Num::lit(v));
    match kind {
        "line" => {
            if a.dist(b) < 0.25 {
                return None;
            }
            (e.x1, e.y1, e.x2, e.y2) = (lit(a.x), lit(a.y), lit(b.x), lit(b.y));
        }
        "rect" => {
            let (w, h) = ((b.x - a.x).abs(), (b.y - a.y).abs());
            if w < 0.25 || h < 0.25 {
                return None;
            }
            (e.x, e.y, e.w, e.h) = (lit(a.x.min(b.x)), lit(a.y.min(b.y)), lit(w), lit(h));
            e.r = lit(0.0);
        }
        "circle" => {
            let r = a.dist(b);
            if r < 0.25 {
                return None;
            }
            (e.cx, e.cy, e.r) = (lit(a.x), lit(a.y), lit(r));
        }
        "polygon" => {
            // 中心から最初の頂点へドラッグ（向きが rotation、辺の数は既定のまま）
            let r = a.dist(b);
            if r < 0.25 {
                return None;
            }
            let deg = (b.y - a.y).atan2(b.x - a.x).to_degrees();
            (e.cx, e.cy, e.r) = (lit(a.x), lit(a.y), lit(r));
            e.rotation = lit(deg);
        }
        "star" => {
            // 星: 中心から外側の頂点へ（5 つの角、内側の半径は外側の 0.45 倍）
            let r = a.dist(b);
            if r < 0.25 {
                return None;
            }
            e = Entity::new_default("polygon", e.id);
            let deg = (b.y - a.y).atan2(b.x - a.x).to_degrees();
            (e.cx, e.cy, e.r) = (lit(a.x), lit(a.y), lit(r));
            e.rotation = lit(deg);
            e.sides = lit(STAR_SIDES as f64);
            e.inner = lit(r * STAR_INNER);
        }
        "ellipse" => {
            // 中心から角へドラッグ（rx, ry は縦横のずれ）
            let (rx, ry) = ((b.x - a.x).abs(), (b.y - a.y).abs());
            if rx < 0.25 || ry < 0.25 {
                return None;
            }
            (e.cx, e.cy, e.rx, e.ry) = (lit(a.x), lit(a.y), lit(rx), lit(ry));
        }
        _ => return None,
    }
    Some(e)
}

/// 図形を複製する（新しい id、数値の位置は `offset` だけずらす。式の項目はそのまま）。複製の番号を返す。
pub fn duplicate_entity(recipe: &mut Recipe, entity: usize, offset: f64) -> usize {
    let mut e = recipe.entities[entity].clone();
    let base = format!("{}_", e.id.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_'));
    e.id = recipe.fresh_id(&base);
    let keys = position_keys(recipe, entity);
    for (k, _) in keys {
        if let Some(Num::Lit(v)) = e.field(&k).cloned() {
            e.set_field(&k, Num::lit(v + offset));
        }
    }
    recipe.entities.insert(entity + 1, e);
    entity + 1
}

/// 図形の点（名前付きの点に、正多角形・星の中心、円・楕円の上下左右、矩形の辺の真ん中を足したもの）。吸着に使う。`geom` はその図形の形（複製なら複製前の形）。
pub fn entity_points(recipe: &Recipe, ev: &Evaluation, entity: usize, geom: &Geom) -> Vec<(String, P)> {
    let mut v = geom.named_points();
    // 吸着だけに使う点（拘束の名前付きの点にはない）: 円・楕円の上下左右、矩形の辺の真ん中
    let extra: Vec<(&str, P)> = match geom.base() {
        Geom::Circle { c, r } => vec![("top", p(c.x, c.y - r)), ("right", p(c.x + r, c.y)), ("bottom", p(c.x, c.y + r)), ("left", p(c.x - r, c.y))],
        Geom::Ellipse { c, rx, ry } => vec![("top", p(c.x, c.y - ry)), ("left", p(c.x - rx, c.y))],
        Geom::Rect { x, y, w, h, .. } => vec![
            ("top", p(x + w / 2.0, *y)),
            ("right", p(x + w, y + h / 2.0)),
            ("bottom", p(x + w / 2.0, y + h)),
            ("left", p(*x, y + h / 2.0)),
        ],
        _ => Vec::new(),
    };
    v.extend(extra.into_iter().map(|(n, q)| (n.to_string(), q)));
    if recipe.entities.get(entity).is_some_and(|e| e.kind == "polygon")
        && let Some(Ok(ee)) = ev.entities.get(entity)
        && let (Some(cx), Some(cy)) = (ee.value("cx"), ee.value("cy"))
    {
        v.push(("center".into(), p(cx, cy)));
    }
    v
}

/// 図形をまとめて複製し、末尾に足す（新しい id、数値の位置は `offset` だけずらす）。足した番号を返す。
pub fn duplicate_entities(recipe: &mut Recipe, entities: &[usize], offset: f64) -> Vec<usize> {
    let mut out = Vec::new();
    for &i in entities {
        let Some(mut e) = recipe.entities.get(i).cloned() else { continue };
        let base = format!("{}_", e.id.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_'));
        e.id = recipe.fresh_id(&base);
        for (k, _) in position_keys(recipe, i) {
            if let Some(Num::Lit(v)) = e.field(&k).cloned() {
                e.set_field(&k, Num::lit(v + offset));
            }
        }
        recipe.entities.push(e);
        out.push(recipe.entities.len() - 1);
    }
    out
}

/// 吸着先（ほかの図形の点、交点、線の上）。点の一覧は [`snap_targets`]、交点・線の上も含めた探し方は [`crate::snap`]。
#[derive(Debug, Clone, PartialEq)]
pub struct SnapTarget {
    pub pos: P,
    /// `id.点` （モディファイアの複製なら「（複製）」を付ける）。交点は `a × b`、線の上は `id（線上）`。
    pub label: String,
    pub kind: SnapKind,
}

/// 吸着先の種類（印の形を変える）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapKind {
    /// 図形の点（端・角・中心・頂点など）。
    #[default]
    Point,
    /// 2 つの図形の交点。
    Intersection,
    /// 線の上（いちばん近い位置）。
    OnCurve,
}

/// 吸着先の一覧。`exclude` の図形（動かしている図形）の点は含めない。
/// モディファイアの複製（ミラー・回転配列）の点も、見えている位置で含める。
pub fn snap_targets(recipe: &Recipe, ev: &Evaluation, exclude: Option<usize>, include_construction: bool) -> Vec<SnapTarget> {
    snap_targets_except(recipe, ev, exclude.as_slice(), include_construction)
}

/// [`snap_targets`] の、除く図形を複数にしたもの（まとめて動かしているとき）。
pub fn snap_targets_except(recipe: &Recipe, ev: &Evaluation, exclude: &[usize], include_construction: bool) -> Vec<SnapTarget> {
    let mut v = Vec::new();
    for item in &ev.scene {
        if exclude.contains(&item.entity) || (item.construction && !include_construction) {
            continue;
        }
        let id = recipe.entities.get(item.entity).map(|e| e.id.as_str()).unwrap_or("?");
        for (name, q) in entity_points(recipe, ev, item.entity, &item.geom) {
            let pos = item.transform.apply(q);
            let label = if item.copy { format!("{id}.{name}（複製）") } else { format!("{id}.{name}") };
            // 同じ位置の点は 1 つにする（中心が重なった円など）
            if !v.iter().any(|t: &SnapTarget| t.pos.dist(pos) < 1e-9) {
                v.push(SnapTarget { pos, label, kind: SnapKind::Point });
            }
        }
    }
    v
}

/// `q` から `tol` 以内でいちばん近い吸着先。
pub fn nearest_target(targets: &[SnapTarget], q: P, tol: f64) -> Option<&SnapTarget> {
    targets
        .iter()
        .map(|t| (t, t.pos.dist(q)))
        .filter(|(_, d)| *d <= tol)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

/// 図形を `d` だけ動かすとき、その図形の点のどれかが吸着先に乗るよう `d` を直す。
/// 戻り値は（直した d, 乗った吸着先）。`points` は動かす前の図形の点。
pub fn snap_offset(points: &[P], d: P, targets: &[SnapTarget], tol: f64) -> (P, Option<SnapTarget>) {
    let mut best: Option<(f64, P, &SnapTarget)> = None;
    for q in points {
        let moved = q.add(d);
        if let Some(t) = nearest_target(targets, moved, tol) {
            let dist = t.pos.dist(moved);
            if best.is_none_or(|(bd, _, _)| dist < bd) {
                best = Some((dist, p(t.pos.x - q.x, t.pos.y - q.y), t));
            }
        }
    }
    match best {
        Some((_, nd, t)) => (nd, Some(t.clone())),
        None => (d, None),
    }
}
