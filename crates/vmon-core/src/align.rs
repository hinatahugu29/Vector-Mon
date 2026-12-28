//! 複数の図形を揃える・等間隔に並べる。
//!
//! 数値で動かすだけで終わらせず、揃えた関係を `equal` の拘束（`a.left` と `b.left` など）か式としてレシピに残す。
//! 端の値は `@id.left` と同じもの（線の太さは含まない。円弧は円全体の端）。

use crate::constraints::TOLERANCE;
use crate::edit::{position_keys, suggest_param_range};
use crate::eval::{Ctx, Evaluation, evaluate};
use crate::recipe::{Constraint, Num, Param, Recipe, fmt_num, round4};

/// 揃える位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

impl Edge {
    pub const ALL: [Edge; 6] = [Edge::Left, Edge::CenterX, Edge::Right, Edge::Top, Edge::CenterY, Edge::Bottom];

    /// 参照に使う属性の名前（`@id.left` など）。
    pub fn prop(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::CenterX => "cx",
            Edge::Right => "right",
            Edge::Top => "top",
            Edge::CenterY => "cy",
            Edge::Bottom => "bottom",
        }
    }

    pub fn from_prop(s: &str) -> Option<Edge> {
        Self::ALL.into_iter().find(|e| e.prop() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Edge::Left => "左端",
            Edge::CenterX => "左右の中央",
            Edge::Right => "右端",
            Edge::Top => "上端",
            Edge::CenterY => "上下の中央",
            Edge::Bottom => "下端",
        }
    }

    pub fn is_x(self) -> bool {
        matches!(self, Edge::Left | Edge::CenterX | Edge::Right)
    }
}

/// 揃えた結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlignReport {
    /// 揃えた（もともと揃っていたものを含む）図形の id。
    pub aligned: Vec<String>,
    /// 揃えられなかった図形の id と理由。
    pub skipped: Vec<(String, String)>,
}

fn scalar(recipe: &Recipe, entity: usize, edge: Edge) -> Result<f64, String> {
    Ctx::new(recipe).entity_scalar(&recipe.entities[entity].id, edge.prop())
}

/// 図形の片方の軸の位置の項目。式か lock の項目があれば、その理由を返す。
fn free_keys(recipe: &Recipe, entity: usize, is_x: bool) -> Result<Vec<String>, String> {
    let e = &recipe.entities[entity];
    let keys: Vec<String> = position_keys(recipe, entity).into_iter().filter(|(_, x)| *x == is_x).map(|(k, _)| k).collect();
    if keys.is_empty() {
        return Err("位置の項目がありません".into());
    }
    for k in &keys {
        if e.lock.iter().any(|l| l == k) || matches!(e.field(k), Some(Num::Expr(_))) {
            return Err(format!("「{}.{k}」は式か lock のため書き換えられません", e.id));
        }
    }
    Ok(keys)
}

/// 図形の `edge` が `anchor`（式の文字列）に来るように、位置の項目を式にする計画（項目, 式）。
///
/// 矩形・円・楕円は大きさも式に入れるので、大きさを変えても揃ったまま。
/// 直線・折れ線・多角形・パスは、今の形のまま（端からの距離を数で書いて）動かす。
pub(crate) fn place_exprs(recipe: &Recipe, ev: &Evaluation, entity: usize, edge: Edge, anchor: &str) -> Result<Vec<(String, String)>, String> {
    let keys = free_keys(recipe, entity, edge.is_x())?;
    let e = &recipe.entities[entity];
    let size = |k: &str| {
        e.field(k).map(|n| match n {
            Num::Lit(v) => fmt_num(*v),
            Num::Expr(s) => format!("({s})"),
        })
    };
    let x = edge.is_x();
    let exact = match e.kind.as_str() {
        "rect" => match edge {
            Edge::Left | Edge::Top => Some(anchor.to_string()),
            Edge::CenterX | Edge::CenterY => size(if x { "w" } else { "h" }).map(|s| format!("{anchor} - {s} / 2")),
            Edge::Right | Edge::Bottom => size(if x { "w" } else { "h" }).map(|s| format!("{anchor} - {s}")),
        },
        "circle" | "arc" | "ellipse" => {
            let r = size(match (e.kind.as_str(), x) {
                ("ellipse", true) => "rx",
                ("ellipse", false) => "ry",
                _ => "r",
            });
            match edge {
                Edge::CenterX | Edge::CenterY => Some(anchor.to_string()),
                Edge::Left | Edge::Top => r.map(|r| format!("{anchor} + {r}")),
                Edge::Right | Edge::Bottom => r.map(|r| format!("{anchor} - {r}")),
            }
        }
        _ => None,
    };
    if let (Some(text), [key]) = (exact, keys.as_slice()) {
        return Ok(vec![(key.clone(), text)]);
    }
    let at = scalar(recipe, entity, edge)?;
    let ee = ev.entities.get(entity).and_then(|r| r.as_ref().ok()).ok_or("図形を評価できません")?;
    keys.into_iter()
        .map(|k| {
            let off = round4(ee.value(&k).ok_or_else(|| format!("{k} を評価できません"))? - at);
            let text = if off == 0.0 {
                anchor.to_string()
            } else if off > 0.0 {
                format!("{anchor} + {}", fmt_num(off))
            } else {
                format!("{anchor} - {}", fmt_num(-off))
            };
            Ok((k, text))
        })
        .collect()
}

/// `entities` の先頭を基準に、残りの図形の `edge` を揃え、`equal` の拘束を付ける。
///
/// 大きさは変えず、位置だけを動かす。`as_expr` なら位置を式にして、基準を動かしてもついてくるようにする
/// （拘束は確認用に残る）。揃えられない図形は元のまま残し、理由を返す。
pub fn align(recipe: &mut Recipe, entities: &[usize], edge: Edge, as_expr: bool) -> AlignReport {
    let mut rep = AlignReport::default();
    let Some((&base, rest)) = entities.split_first() else { return rep };
    for &i in rest {
        let id = recipe.entities[i].id.clone();
        let backup = recipe.clone();
        match align_one(recipe, base, i, edge, as_expr) {
            Ok(()) => rep.aligned.push(id),
            Err(m) => {
                *recipe = backup;
                rep.skipped.push((id, m));
            }
        }
    }
    rep
}

fn align_one(recipe: &mut Recipe, base: usize, i: usize, edge: Edge, as_expr: bool) -> Result<(), String> {
    let ev = evaluate(recipe);
    let d = scalar(recipe, base, edge)? - scalar(recipe, i, edge)?;
    let base_id = recipe.entities[base].id.clone();
    let id = recipe.entities[i].id.clone();
    if as_expr {
        for (k, t) in place_exprs(recipe, &ev, i, edge, &format!("@{base_id}.{}", edge.prop()))? {
            recipe.entities[i].set_field(&k, Num::Expr(t));
        }
    } else if d.abs() > TOLERANCE {
        let ee = ev.entities[i].as_ref().map_err(Clone::clone)?;
        for k in free_keys(recipe, i, edge.is_x())? {
            let v = ee.value(&k).ok_or_else(|| format!("{k} を評価できません"))?;
            recipe.entities[i].set_field(&k, Num::lit(v + d));
        }
    }
    let after = evaluate(recipe);
    if after.error_count() > ev.error_count() {
        return Err("基準の図形がこの図形を参照しているため、式にすると循環します".into());
    }
    if (scalar(recipe, base, edge)? - scalar(recipe, i, edge)?).abs() > TOLERANCE {
        return Err("基準の図形がこの図形の式で動くため、揃えられません".into());
    }
    let (a, b) = (format!("{base_id}.{}", edge.prop()), format!("{id}.{}", edge.prop()));
    let same = |c: &Constraint| {
        let (x, y) = (c.a.as_deref(), c.b.as_deref());
        c.kind == "equal" && ((x == Some(&a) && y == Some(&b)) || (x == Some(&b) && y == Some(&a)))
    };
    if !recipe.constraints.iter().any(same) {
        recipe.constraints.push(Constraint {
            kind: "equal".into(),
            a: Some(a),
            b: Some(b),
            enabled: true,
            note: Some(format!("{}を揃える", edge.label())),
            ..Constraint::default()
        });
    }
    Ok(())
}

/// 選んだ図形を、並びを崩さずひとかたまりのまま、キャンバスの左右（`horizontal`）か上下の中央へ動かす。
///
/// 線形配列で増えた分も含めた全体で測る。`as_expr` で図形が 1 つだけなら、位置を `$cx` / `$cy` の式にする
/// （キャンバスの大きさを変えても中央に残る）。1 つでも動かせない図形があれば、何も変えずに理由を返す。
/// 動かしたら `Ok(true)`、もともと中央なら `Ok(false)`。
pub fn center_on_canvas(recipe: &mut Recipe, entities: &[usize], horizontal: bool, as_expr: bool) -> Result<bool, String> {
    let (lo_edge, mid, hi_edge) = if horizontal { (Edge::Left, Edge::CenterX, Edge::Right) } else { (Edge::Top, Edge::CenterY, Edge::Bottom) };
    let ends = |r: &Recipe| entities.iter().map(|&i| Ok((scalar(r, i, lo_edge)?, scalar(r, i, hi_edge)?))).collect::<Result<Vec<(f64, f64)>, String>>();
    let ev = evaluate(recipe);
    let old = ends(recipe)?;
    let (mut lo, mut hi) = old.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), e| (a.min(e.0), b.max(e.1)));
    if lo > hi {
        return Err("図形を選んでください".into());
    }
    for it in ev.scene.iter().filter(|it| it.copy) {
        let Some(k) = entities.iter().position(|&i| i == it.entity) else { continue };
        let [a, b, c, d, e, f] = it.transform.0;
        let (scale, skew, shift) = if horizontal { (a, c, e) } else { (d, b, f) };
        if (scale - 1.0).abs() > 1e-9 || skew.abs() > 1e-9 {
            let id = &recipe.entities[it.entity].id;
            return Err(format!("「{id}」はミラーか回転配列で増えています。図形でなく、モディファイアの軸か中心をキャンバスの中央にしてください"));
        }
        lo = lo.min(old[k].0 + shift);
        hi = hi.max(old[k].1 + shift);
    }
    let center = (lo + hi) / 2.0;
    let delta = (if horizontal { ev.width } else { ev.height }) / 2.0 - center;
    let still = delta.abs() <= TOLERANCE;
    let mut next = recipe.clone();
    let mut blocked: Vec<(usize, String)> = Vec::new();
    if let ([i], true) = (entities, as_expr) {
        // 三角形や星は、図形の中心と、見た目の端の真ん中が違う
        let off = round4(scalar(recipe, *i, mid)? - center);
        let canvas = if horizontal { "$cx" } else { "$cy" };
        let anchor = match off {
            o if o.abs() <= TOLERANCE => canvas.to_string(),
            o if o > 0.0 => format!("{canvas} + {}", fmt_num(o)),
            o => format!("{canvas} - {}", fmt_num(-o)),
        };
        match place_exprs(recipe, &ev, *i, mid, &anchor) {
            Ok(v) => {
                for (k, t) in v {
                    next.entities[*i].set_field(&k, Num::Expr(t));
                }
            }
            Err(_) if still => return Ok(false),
            Err(m) => return Err(m),
        }
    } else {
        if still {
            return Ok(false);
        }
        for &i in entities {
            match free_keys(recipe, i, horizontal) {
                Ok(keys) => {
                    let ee = ev.entities[i].as_ref().map_err(Clone::clone)?;
                    for k in keys {
                        let v = ee.value(&k).ok_or_else(|| format!("{k} を評価できません"))?;
                        next.entities[i].set_field(&k, Num::lit(v + delta));
                    }
                }
                // ほかの選んだ図形の式で決まっているなら、一緒に動くので、あとで確かめる
                Err(m) => blocked.push((i, m)),
            }
        }
    }
    if evaluate(&next).error_count() > ev.error_count() {
        return Err("動かすと式が計算できなくなります".into());
    }
    for (&i, (was, now)) in entities.iter().zip(old.iter().zip(ends(&next)?)) {
        if (now.0 - was.0 - delta).abs() > 1e-3 || (now.1 - was.1 - delta).abs() > 1e-3 {
            let why = blocked.iter().find(|b| b.0 == i).or(blocked.first()).map(|b| b.1.clone());
            return Err(why.unwrap_or_else(|| format!("「{}」がほかの図形の式で動くため、形を保てません", recipe.entities[i].id)));
        }
    }
    *recipe = next;
    Ok(true)
}

/// 拘束が「端どうしが同じ」（`a.left` と `b.left` など、どちらも端か中央）なら、(a の図形, 端, b の図形, 端)。
fn edge_pair(recipe: &Recipe, c: &Constraint) -> Option<[(usize, Edge); 2]> {
    if c.kind != "equal" || !c.enabled {
        return None;
    }
    let side = |r: Option<&str>| {
        let (id, prop) = r?.split_once('.')?;
        Some((recipe.entity_index(id)?, Edge::from_prop(prop)?))
    };
    let (a, b) = (side(c.a.as_deref())?, side(c.b.as_deref())?);
    (a.0 != b.0 && a.1.is_x() == b.1.is_x()).then_some([a, b])
}

/// 崩れた「端どうしが同じ」の拘束を、図形の平行移動だけで直す（ソルバーの前に使う）。動かしたら true。
///
/// ソルバーは `right = x + w` のような値を、位置と大きさの両方を動かして合わせてしまうため。
/// `fixed` の図形は動かさず、そこから拘束をたどって順に合わせる。どちらでもよければ a を基準に b を動かす。
pub(crate) fn restore_edges(recipe: &mut Recipe, fixed: &[usize]) -> bool {
    let mut settled: std::collections::HashSet<(usize, bool)> = fixed.iter().flat_map(|&i| [(i, true), (i, false)]).collect();
    let mut moved = false;
    loop {
        // 崩れている組のうち、片方がもう決まっているものを先に
        let mut next: Option<(usize, usize, bool, f64)> = None;
        for c in &recipe.constraints {
            let Some([a, b]) = edge_pair(recipe, c) else { continue };
            let is_x = a.1.is_x();
            let (Ok(va), Ok(vb)) = (scalar(recipe, a.0, a.1), scalar(recipe, b.0, b.1)) else { continue };
            if (va - vb).abs() <= TOLERANCE {
                continue;
            }
            let free = |i: usize| !settled.contains(&(i, is_x)) && free_keys(recipe, i, is_x).is_ok();
            // (動かさない図形, 動かす図形, 動き)
            let (base, target, d) = match (free(a.0), free(b.0)) {
                (_, true) => (a.0, b.0, va - vb),
                (true, _) => (b.0, a.0, vb - va),
                _ => continue,
            };
            let anchored = settled.contains(&(base, is_x));
            if anchored || next.is_none() {
                next = Some((base, target, is_x, d));
            }
            if anchored {
                break;
            }
        }
        let Some((base, target, is_x, d)) = next else { return moved };
        let ev = evaluate(recipe);
        if let (Ok(keys), Some(Ok(ee))) = (free_keys(recipe, target, is_x), ev.entities.get(target)) {
            for k in keys {
                if let Some(v) = ee.value(&k) {
                    recipe.entities[target].set_field(&k, Num::lit(v + d));
                    moved = true;
                }
            }
        }
        // 1 回ごとに必ず 1 つ以上が決まるので、終わる
        settled.insert((base, is_x));
        settled.insert((target, is_x));
    }
}

/// 3 つ以上の図形を、横（`horizontal`）か縦に等間隔に並べる。
///
/// いちばん手前の図形はそのまま、間隔を新しいパラメータにして、残りを「前の図形の端 + 間隔」の式にする。
/// 間隔は今の両端の図形の位置が変わらない値から始める。できなければレシピは変えない。作ったパラメータの名前を返す。
pub fn distribute(recipe: &mut Recipe, entities: &[usize], horizontal: bool) -> Result<String, String> {
    let mut order = entities.to_vec();
    order.sort_unstable();
    order.dedup();
    if order.len() < 3 {
        return Err("図形を 3 つ以上選んでください".into());
    }
    let (near, far) = if horizontal { (Edge::Left, Edge::Right) } else { (Edge::Top, Edge::Bottom) };
    let mut spans = Vec::new();
    for i in order {
        spans.push((i, scalar(recipe, i, near)?, scalar(recipe, i, far)?));
    }
    spans.sort_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)));
    let total: f64 = spans.windows(2).map(|w| w[1].1 - w[0].2).sum();
    let gap = round4(total / (spans.len() - 1) as f64);

    let base = if horizontal { "gap_x" } else { "gap_y" };
    let name = std::iter::once(base.to_string())
        .chain((2..).map(|k| format!("{base}_{k}")))
        .find(|n| recipe.parameters.get(n).is_none())
        .unwrap_or_default();
    let ev = evaluate(recipe);
    let mut writes = Vec::new();
    for w in spans.windows(2) {
        let anchor = format!("@{}.{} + ${name}", recipe.entities[w[0].0].id, far.prop());
        for (k, t) in place_exprs(recipe, &ev, w[1].0, near, &anchor)? {
            writes.push((w[1].0, k, t));
        }
    }
    let backup = recipe.clone();
    let (min, max, step) = suggest_param_range(recipe, gap, 0.5);
    recipe.parameters.0.push(Param { name: name.clone(), value: Num::Lit(gap), min, max, step, group: None });
    for (i, k, t) in writes {
        recipe.entities[i].set_field(&k, Num::Expr(t));
    }
    if evaluate(recipe).error_count() > ev.error_count() {
        *recipe = backup;
        return Err("選んだ図形どうしがすでに式で参照し合っていて、並べると循環します（参照は図形ごとに数えるので、横と縦でも逆向きにはできません）".into());
    }
    Ok(name)
}
