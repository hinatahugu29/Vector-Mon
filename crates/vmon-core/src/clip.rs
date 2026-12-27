//! 図形のコピー・貼り付け（クリップボードの JSON）。
//!
//! コピーは `{"format": "vector-mon/clip", "version": 1, "parameters": {...}, "entities": [...]}` の形で、
//! 図形と、その式が使うパラメータ（パラメータの式が使うものも）を入れる。ほかのアイコンに貼っても計算できるように。
//! 貼り付けは、この形のほか、図形 1 つの JSON（`{"id": ..., "type": ...}`）や図形の配列も読む。

use serde::{Deserialize, Serialize};

use crate::edit::position_keys;
use crate::recipe::{ENTITY_KINDS, Entity, Num, Params, Recipe, replace_param_ref};

pub const CLIP_FORMAT: &str = "vector-mon/clip";

#[derive(Serialize, Deserialize)]
struct Clip {
    format: String,
    version: u32,
    #[serde(default)]
    parameters: Params,
    entities: Vec<Entity>,
}

/// 選んだ図形をクリップボード用の JSON にする。
pub fn copy_entities(recipe: &Recipe, entities: &[usize]) -> String {
    let ents: Vec<Entity> = entities.iter().filter_map(|&i| recipe.entities.get(i).cloned()).collect();
    // 図形の式が使うパラメータと、そのパラメータの式が使うパラメータ（増えなくなるまで）
    let mut text = serde_json::to_string(&ents).unwrap_or_default();
    let mut used: Vec<usize> = Vec::new();
    loop {
        let before = used.len();
        for (k, p) in recipe.parameters.0.iter().enumerate() {
            if !used.contains(&k) && replace_param_ref(&text, &p.name, "_").1 > 0 {
                used.push(k);
                if let Num::Expr(s) = &p.value {
                    text.push(' ');
                    text.push_str(s);
                }
            }
        }
        if used.len() == before {
            break;
        }
    }
    used.sort_unstable();
    let parameters = Params(used.into_iter().map(|k| recipe.parameters.0[k].clone()).collect());
    let clip = Clip { format: CLIP_FORMAT.into(), version: 1, parameters, entities: ents };
    serde_json::to_string_pretty(&clip).unwrap_or_default()
}

/// 貼り付けの結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pasted {
    /// 足した図形の番号。
    pub added: Vec<usize>,
    /// 足したパラメータ。
    pub new_params: Vec<String>,
    /// 同じ名前がすでにあったので、レシピ側の値をそのまま使うパラメータ。
    pub kept_params: Vec<String>,
    /// id が重なったので付け直した図形の数（そのときは位置も `offset` ずらす）。
    pub renamed: usize,
}

/// クリップボードの JSON から図形を貼り付ける（末尾に足す）。
pub fn paste_entities(recipe: &mut Recipe, text: &str, offset: f64) -> Result<Pasted, String> {
    let text = text.trim().trim_start_matches('\u{feff}');
    let (params, ents) = parse(text)?;
    if ents.is_empty() {
        return Err("貼り付ける図形がありません".into());
    }
    if let Some(e) = ents.iter().find(|e| !ENTITY_KINDS.contains(&e.kind.as_str())) {
        return Err(format!("図形の種類「{}」は読めません", e.kind));
    }
    // 貼る図形だけのレシピで id を付け直す（貼る図形どうしの `@id.` の参照も一緒に書き換わる）
    let mut tmp = Recipe { entities: ents, constraints: Vec::new(), modifiers: Vec::new(), ..recipe.clone() };
    let mut res = Pasted::default();
    for k in 0..tmp.entities.len() {
        let old = tmp.entities[k].id.clone();
        let taken = |id: &str, tmp: &Recipe| {
            recipe.entity_index(id).is_some() || tmp.entities.iter().enumerate().any(|(j, e)| j != k && e.id == id)
        };
        if old.is_empty() || taken(&old, &tmp) {
            let base = format!("{}_", old.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_'));
            let base = if base == "_" { format!("{}_", tmp.entities[k].kind) } else { base };
            let new = (1..).map(|i| format!("{base}{i}")).find(|id| !taken(id, &tmp)).unwrap_or_default();
            if old.is_empty() || tmp.rename_entity(&old, &new).is_none() {
                tmp.entities[k].id = new;
            }
            res.renamed += 1;
        }
    }
    if res.renamed > 0 && offset != 0.0 {
        for k in 0..tmp.entities.len() {
            for (key, _) in position_keys(&tmp, k) {
                if let Some(Num::Lit(v)) = tmp.entities[k].field(&key).cloned() {
                    tmp.entities[k].set_field(&key, Num::lit(v + offset));
                }
            }
        }
    }
    for p in params.0 {
        if recipe.parameters.get(&p.name).is_some() {
            res.kept_params.push(p.name);
        } else {
            res.new_params.push(p.name.clone());
            recipe.parameters.0.push(p);
        }
    }
    for e in tmp.entities {
        recipe.entities.push(e);
        res.added.push(recipe.entities.len() - 1);
    }
    Ok(res)
}

fn parse(text: &str) -> Result<(Params, Vec<Entity>), String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| "クリップボードの中身は図形の JSON ではありません".to_string())?;
    if v.get("format").and_then(|f| f.as_str()) == Some(CLIP_FORMAT) {
        let c: Clip = serde_json::from_value(v).map_err(|e| format!("コピーした図形を読めません: {e}"))?;
        if c.version > 1 {
            return Err(format!("コピーした図形の版 {} はこのアプリより新しいため読めません", c.version));
        }
        return Ok((c.parameters, c.entities));
    }
    if v.is_array() {
        let ents: Vec<Entity> = serde_json::from_value(v).map_err(|e| format!("図形の配列を読めません: {e}"))?;
        return Ok((Params::default(), ents));
    }
    if v.get("type").is_some() && v.get("entities").is_none() {
        let e: Entity = serde_json::from_value(v).map_err(|e| format!("図形を読めません: {e}"))?;
        return Ok((Params::default(), vec![e]));
    }
    Err("クリップボードの中身は図形の JSON ではありません（レシピ全体は「JSON」の画面から読み込みます）".into())
}
