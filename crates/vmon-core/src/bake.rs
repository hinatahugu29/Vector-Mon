//! 拘束を式に変える（焼き込み）。
//!
//! 「確かめる宣言」としての拘束を、片方の図形の数値の項目を式（`@id.点.x` など）に書き換えることで、
//! 構造として必ず満たされる関係にする。ソルバーを使わずに関係を保てるようになる。
//! 書き換えるのは数値（リテラル）の項目だけで、式の項目と `lock` の項目には触れない。
//! 拘束そのものは確認用に残す。

use crate::align::{Edge, place_exprs};
use crate::eval::{Evaluation, evaluate};
use crate::edit::{HandleKind, handles};
use crate::recipe::{Num, Param, Recipe};

/// 焼き込みに対応する拘束の種類。
pub const BAKEABLE: &[&str] = &["coincident", "horizontal", "vertical", "concentric", "equal", "point_on", "symmetric"];

struct Ref<'a> {
    id: &'a str,
    point: Option<&'a str>,
    index: usize,
}

fn parse_ref<'a>(recipe: &Recipe, s: &'a str) -> Result<Ref<'a>, String> {
    let (id, point) = match s.split_once('.') {
        Some((i, p)) => (i, Some(p)),
        None => (s, None),
    };
    let index = recipe.entity_index(id).ok_or_else(|| format!("図形「{id}」がありません"))?;
    Ok(Ref { id, point, index })
}

/// 点の位置を直接持つ項目（x, y のキー）。矩形の右下などは直接の項目がないので None。
fn point_keys(recipe: &Recipe, ev: &Evaluation, entity: usize, name: &str) -> Option<(String, String)> {
    handles(recipe, ev, entity).into_iter().find(|h| h.name == name).and_then(|h| match h.kind {
        HandleKind::Point { x, y } => Some((x, y)),
        HandleKind::Node { s, n } => Some((format!("paths.{s}.{n}.x"), format!("paths.{s}.{n}.y"))),
        _ => None,
    })
}

fn writable(recipe: &Recipe, entity: usize, key: &str) -> bool {
    let e = &recipe.entities[entity];
    !e.lock.iter().any(|k| k == key) && matches!(e.field(key), Some(Num::Lit(_)) | None)
}

/// 書き換える項目（図形, キー, 式）と、新しく作るパラメータ。
#[derive(Default)]
struct Writes {
    fields: Vec<(usize, String, String)>,
    params: Vec<Param>,
}

fn fields(v: Vec<(usize, String, String)>) -> Writes {
    Writes { fields: v, params: Vec::new() }
}

/// 使われていないパラメータ名（`base`, `base_2`, ...）。
fn fresh_param(recipe: &Recipe, base: &str) -> String {
    let base: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if recipe.parameters.get(&base).is_none() {
        return base;
    }
    (2..).map(|i| format!("{base}_{i}")).find(|n| recipe.parameters.get(n).is_none()).unwrap()
}

/// 拘束 `ci` を式に変える。成功したら書き換えた項目の説明を返す。失敗したらレシピは変えない。
pub fn bake_constraint(recipe: &mut Recipe, ci: usize) -> Result<String, String> {
    let c = recipe.constraints.get(ci).ok_or("拘束がありません")?.clone();
    if !BAKEABLE.contains(&c.kind.as_str()) {
        return Err(format!(
            "「{}」は式にできません（できる種類: {}）",
            c.kind,
            BAKEABLE.join(", ")
        ));
    }
    let ev = evaluate(recipe);
    let a = parse_ref(recipe, c.a.as_deref().ok_or("a がありません")?)?;
    let b = match c.b.as_deref() {
        Some(s) => Some(parse_ref(recipe, s)?),
        None => None,
    };
    let Some(b) = b else {
        return Err("同じ図形の中の関係（b のない拘束）は式にできません。数値をそろえるか、パラメータを使ってください".into());
    };
    if a.index == b.index {
        return Err("同じ図形どうしの関係は式にできません（自分自身は参照できません）".into());
    }

    // 試す向き: a を b に従わせる、だめなら逆（対称な関係のみ）
    let symmetric = c.kind != "point_on";
    let mut tries = vec![(&a, &b)];
    if symmetric {
        tries.push((&b, &a));
    }
    let mut last_err = String::new();
    for (dst, src) in tries {
        match plan(recipe, &ev, &c, dst, src) {
            Ok(writes) => {
                let before = recipe.clone();
                let errs_before = ev.error_count();
                for p in &writes.params {
                    recipe.parameters.0.push(p.clone());
                }
                for (ent, key, text) in &writes.fields {
                    recipe.entities[*ent].set_field(key, Num::Expr(text.clone()));
                }
                let after = evaluate(recipe);
                if after.error_count() > errs_before {
                    let msg = after.diagnostics.iter().find(|d| d.level == crate::eval::Level::Error).map(|d| d.message.clone()).unwrap_or_default();
                    *recipe = before;
                    last_err = format!("式にするとエラーになるため戻しました（{msg}）");
                    continue;
                }
                let mut list: Vec<String> = writes
                    .params
                    .iter()
                    .map(|p| format!("新しいパラメータ ${} = {}", p.name, p.value.to_text()))
                    .collect();
                list.extend(writes
                    .fields
                    .iter()
                    .map(|(e, k, t)| format!("{}.{} = {}", recipe.entities[*e].id, k, t)));
                return Ok(format!("拘束を式にしました: {}（拘束は確認用に残しています）", list.join("、")));
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// `dst` 側の項目を、`src` を参照する式にする計画を立てる。
fn plan(recipe: &Recipe, ev: &Evaluation, c: &crate::recipe::Constraint, dst: &Ref, src: &Ref) -> Result<Writes, String> {
    let dst_id = &recipe.entities[dst.index].id;
    let need = |keys: &[&String]| -> Result<(), String> {
        for k in keys {
            if !writable(recipe, dst.index, k) {
                return Err(format!("「{dst_id}.{k}」は式か lock のため書き換えられません"));
            }
        }
        Ok(())
    };
    let pkeys = |r: &Ref| -> Result<(String, String), String> {
        let name = r.point.ok_or_else(|| format!("「{}」には点の名前が要ります（例: {}.p1）", r.id, r.id))?;
        point_keys(recipe, ev, r.index, name)
            .ok_or_else(|| format!("「{}.{name}」は位置を直接持たない点なので式にできません", r.id))
    };
    let geom_of = |r: &Ref| ev.entities.get(r.index).and_then(|e| e.as_ref().ok()).map(|e| e.geom.clone());
    let s = src.id;
    match c.kind.as_str() {
        "coincident" => {
            let (kx, ky) = pkeys(dst)?;
            let sp = src.point.ok_or("b には点の名前が要ります")?;
            need(&[&kx, &ky])?;
            Ok(fields(vec![
                (dst.index, kx, format!("@{s}.{sp}.x")),
                (dst.index, ky, format!("@{s}.{sp}.y")),
            ]))
        }
        "horizontal" | "vertical" => {
            let (kx, ky) = pkeys(dst)?;
            let sp = src.point.ok_or("b には点の名前が要ります")?;
            if c.kind == "horizontal" {
                need(&[&ky])?;
                Ok(fields(vec![(dst.index, ky, format!("@{s}.{sp}.y"))]))
            } else {
                need(&[&kx])?;
                Ok(fields(vec![(dst.index, kx, format!("@{s}.{sp}.x"))]))
            }
        }
        "concentric" => {
            let (kx, ky) = ("cx".to_string(), "cy".to_string());
            if geom_of(dst).and_then(|g| g.as_circle()).is_none() || geom_of(src).and_then(|g| g.as_circle()).is_none() {
                return Err("同心は円・円弧どうしのときだけ式にできます".into());
            }
            need(&[&kx, &ky])?;
            Ok(fields(vec![(dst.index, kx, format!("@{s}.cx")), (dst.index, ky, format!("@{s}.cy"))]))
        }
        "equal" => {
            // 項目を書いていない参照は、円・円弧なら半径（線分の長さは、直接の項目がないので式にできない）
            let prop = |r: &Ref| -> Result<String, String> {
                match r.point {
                    Some(p) => Ok(p.to_string()),
                    None if geom_of(r).and_then(|g| g.as_circle()).is_some() => Ok("r".into()),
                    None => Err(format!("「{}」の長さは直接の項目ではないので式にできません", r.id)),
                }
            };
            let (key, target) = (prop(dst)?, format!("@{s}.{}", prop(src)?));
            if let Some(edge) = Edge::from_prop(&key) {
                // 端・中央を揃える: 大きさはそのままで、位置を式にする
                let w = place_exprs(recipe, ev, dst.index, edge, &target)?;
                return Ok(fields(w.into_iter().map(|(k, t)| (dst.index, k, t)).collect()));
            }
            if recipe.entities[dst.index].field(&key).is_none() {
                return Err(format!("「{dst_id}.{key}」は直接の項目ではないので式にできません"));
            }
            need(&[&key])?;
            Ok(fields(vec![(dst.index, key, target)]))
        }
        "point_on" => {
            let (kx, ky) = pkeys(dst)?;
            if src.point.is_some() {
                return Err("point_on の b は図形（線・円）にしてください".into());
            }
            let g = geom_of(src).ok_or("b の図形を評価できません")?;
            let dg = geom_of(dst).ok_or("a の図形を評価できません")?;
            let q = dg.point(dst.point.unwrap_or("")).ok_or("a の点を評価できません")?;
            // 線・円の上での位置は新しいパラメータにする（スライダーや Shift+ドラッグで沿わせて動かせる）
            let pname = dst.point.unwrap_or("p");
            need(&[&kx, &ky])?;
            if let Some((p1, p2)) = g.as_line() {
                let len2 = (p2.x - p1.x).powi(2) + (p2.y - p1.y).powi(2);
                if len2 < 1e-12 {
                    return Err("長さ 0 の線には沿わせられません".into());
                }
                let t = (((q.x - p1.x) * (p2.x - p1.x) + (q.y - p1.y) * (p2.y - p1.y)) / len2 * 1000.0).round() / 1000.0;
                let name = fresh_param(recipe, &format!("{dst_id}_{pname}_t"));
                Ok(Writes {
                    fields: vec![
                        (dst.index, kx, format!("@{s}.p1.x + ${name} * (@{s}.p2.x - @{s}.p1.x)")),
                        (dst.index, ky, format!("@{s}.p1.y + ${name} * (@{s}.p2.y - @{s}.p1.y)")),
                    ],
                    params: vec![Param { name, value: Num::Lit(t), min: Some(0.0), max: Some(1.0), step: Some(0.01), group: None }],
                })
            } else if let Some((cc, _)) = g.as_circle() {
                let deg = ((q.y - cc.y).atan2(q.x - cc.x).to_degrees() * 100.0).round() / 100.0;
                let name = fresh_param(recipe, &format!("{dst_id}_{pname}_deg"));
                Ok(Writes {
                    fields: vec![
                        (dst.index, kx, format!("@{s}.cx + @{s}.r * cos(${name})")),
                        (dst.index, ky, format!("@{s}.cy + @{s}.r * sin(${name})")),
                    ],
                    params: vec![Param { name, value: Num::Lit(deg), min: Some(-180.0), max: Some(180.0), step: Some(1.0), group: None }],
                })
            } else {
                Err("point_on は b が線か円・円弧のときだけ式にできます".into())
            }
        }
        "symmetric" => {
            let (kx, ky) = pkeys(dst)?;
            let sp = src.point.ok_or("b には点の名前が要ります")?;
            let vertical = !matches!(c.axis.as_deref(), Some("horizontal") | Some("y"));
            let center = match &c.at {
                Some(n) => format!("({})", n.to_text()),
                None => if vertical { "$cx".into() } else { "$cy".into() },
            };
            need(&[&kx, &ky])?;
            if vertical {
                Ok(fields(vec![
                    (dst.index, kx, format!("2 * {center} - @{s}.{sp}.x")),
                    (dst.index, ky, format!("@{s}.{sp}.y")),
                ]))
            } else {
                Ok(fields(vec![
                    (dst.index, kx, format!("@{s}.{sp}.x")),
                    (dst.index, ky, format!("2 * {center} - @{s}.{sp}.y")),
                ]))
            }
        }
        _ => Err("未対応".into()),
    }
}
