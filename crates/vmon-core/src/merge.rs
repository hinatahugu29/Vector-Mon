//! 2 つのレシピの違い（AI の返答を取り込むとき用）と、選んだ違いだけを取り込む。
//!
//! 図形は id、パラメータと色は名前で対応させる。拘束とモディファイアは id がないので、それぞれ一覧ごと 1 つの変更として扱う。

use serde_json::Value;

use crate::recipe::{Entity, Param, Recipe};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Name,
    Canvas,
    Style,
    Parameter,
    Color,
    Entity,
    Constraints,
    Modifiers,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Section::Name => "名前",
            Section::Canvas => "キャンバス",
            Section::Style => "既定のスタイル",
            Section::Parameter => "パラメータ",
            Section::Color => "色",
            Section::Entity => "図形",
            Section::Constraints => "拘束",
            Section::Modifiers => "モディファイア",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

impl ChangeKind {
    pub fn label(self) -> &'static str {
        match self {
            ChangeKind::Added => "追加",
            ChangeKind::Removed => "削除",
            ChangeKind::Changed => "変更",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub section: Section,
    /// 図形 id・パラメータ名・色の名前（ほかは空）。
    pub key: String,
    pub kind: ChangeKind,
    /// 何が変わるか（例: `r: 6 → 8、style`）。
    pub summary: String,
}

fn short(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Null => "なし".into(),
        other => other.to_string(),
    };
    if s.chars().count() > 40 { format!("{}…", s.chars().take(40).collect::<String>()) } else { s }
}

/// JSON オブジェクトどうしの、変わった項目の説明。
fn field_summary(a: &Value, b: &Value) -> String {
    let (Some(ma), Some(mb)) = (a.as_object(), b.as_object()) else {
        return format!("{} → {}", short(a), short(b));
    };
    let mut keys: Vec<&String> = ma.keys().chain(mb.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut parts = Vec::new();
    for k in keys {
        let (va, vb) = (ma.get(k).unwrap_or(&Value::Null), mb.get(k).unwrap_or(&Value::Null));
        if va == vb {
            continue;
        }
        // 値が短いものは前後を、入れ子（style・points など）は名前だけ
        if va.is_object() || vb.is_object() || va.is_array() || vb.is_array() {
            parts.push(k.clone());
        } else {
            parts.push(format!("{k}: {} → {}", short(va), short(vb)));
        }
    }
    parts.join("、")
}

fn json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn param_json(p: &Param) -> Value {
    serde_json::json!({ "value": json(&p.value), "min": p.min, "max": p.max, "step": p.step, "group": p.group })
}

fn entity_text(e: &Entity) -> String {
    format!("{}（{}）", e.id, e.kind)
}

/// `old` から `new` への違い。
pub fn diff(old: &Recipe, new: &Recipe) -> Vec<Change> {
    let mut v = Vec::new();
    let mut push = |section, key: &str, kind, summary: String| v.push(Change { section, key: key.into(), kind, summary });
    if old.name != new.name {
        push(Section::Name, "", ChangeKind::Changed, format!("{} → {}", old.name, new.name));
    }
    if old.canvas != new.canvas {
        push(Section::Canvas, "", ChangeKind::Changed, field_summary(&json(&old.canvas), &json(&new.canvas)));
    }
    if old.style != new.style {
        push(Section::Style, "", ChangeKind::Changed, field_summary(&json(&old.style), &json(&new.style)));
    }
    for p in &new.parameters.0 {
        match old.parameters.get(&p.name) {
            None => push(Section::Parameter, &p.name, ChangeKind::Added, format!("${} = {}", p.name, p.value.to_text())),
            Some(o) if o != p => push(Section::Parameter, &p.name, ChangeKind::Changed, field_summary(&param_json(o), &param_json(p))),
            _ => {}
        }
    }
    for p in &old.parameters.0 {
        if new.parameters.get(&p.name).is_none() {
            push(Section::Parameter, &p.name, ChangeKind::Removed, format!("${}", p.name));
        }
    }
    for (k, c) in &new.colors {
        match old.colors.get(k) {
            None => push(Section::Color, k, ChangeKind::Added, format!("${k} = {c}")),
            Some(o) if o != c => push(Section::Color, k, ChangeKind::Changed, format!("{o} → {c}")),
            _ => {}
        }
    }
    for k in old.colors.keys() {
        if !new.colors.contains_key(k) {
            push(Section::Color, k, ChangeKind::Removed, format!("${k}"));
        }
    }
    for e in &new.entities {
        match old.entity_index(&e.id).map(|i| &old.entities[i]) {
            None => push(Section::Entity, &e.id, ChangeKind::Added, entity_text(e)),
            Some(o) if o != e => push(Section::Entity, &e.id, ChangeKind::Changed, field_summary(&json(o), &json(e))),
            _ => {}
        }
    }
    for e in &old.entities {
        if new.entity_index(&e.id).is_none() {
            push(Section::Entity, &e.id, ChangeKind::Removed, entity_text(e));
        }
    }
    if old.constraints != new.constraints {
        push(
            Section::Constraints,
            "",
            ChangeKind::Changed,
            format!("{} 件 → {} 件（一覧ごと置き換え）", old.constraints.len(), new.constraints.len()),
        );
    }
    if old.modifiers != new.modifiers {
        push(
            Section::Modifiers,
            "",
            ChangeKind::Changed,
            format!("{} 件 → {} 件（一覧ごと置き換え）", old.modifiers.len(), new.modifiers.len()),
        );
    }
    v
}

/// `old` に、`changes` のうち `accept` が true のものだけを `new` から取り込む。
/// 追加した図形・パラメータは `new` での並びに近い位置に入れる。
pub fn merge(old: &Recipe, new: &Recipe, changes: &[Change], accept: &[bool]) -> Recipe {
    let mut r = old.clone();
    for (c, _) in changes.iter().zip(accept).filter(|(_, a)| **a) {
        match (c.section, c.kind) {
            (Section::Name, _) => r.name = new.name.clone(),
            (Section::Canvas, _) => r.canvas = new.canvas.clone(),
            (Section::Style, _) => r.style = new.style.clone(),
            (Section::Constraints, _) => r.constraints = new.constraints.clone(),
            (Section::Modifiers, _) => r.modifiers = new.modifiers.clone(),
            (Section::Parameter, ChangeKind::Removed) => r.parameters.0.retain(|p| p.name != c.key),
            (Section::Parameter, _) => {
                if let Some(p) = new.parameters.get(&c.key).cloned() {
                    match r.parameters.get_mut(&c.key) {
                        Some(slot) => *slot = p,
                        None => {
                            let at = new.parameters.0.iter().position(|q| q.name == c.key).unwrap_or(usize::MAX);
                            let at = at.min(r.parameters.0.len());
                            r.parameters.0.insert(at, p);
                        }
                    }
                }
            }
            (Section::Color, ChangeKind::Removed) => {
                r.colors.remove(&c.key);
            }
            (Section::Color, _) => {
                if let Some(v) = new.colors.get(&c.key) {
                    r.colors.insert(c.key.clone(), v.clone());
                }
            }
            (Section::Entity, ChangeKind::Removed) => r.entities.retain(|e| e.id != c.key),
            (Section::Entity, _) => {
                if let Some(e) = new.entity_index(&c.key).map(|i| new.entities[i].clone()) {
                    match r.entity_index(&c.key) {
                        Some(i) => r.entities[i] = e,
                        None => {
                            // new で直前にある図形の後ろへ（なければ先頭）
                            let ni = new.entity_index(&c.key).unwrap_or(0);
                            let at = new.entities[..ni]
                                .iter()
                                .rev()
                                .find_map(|prev| r.entity_index(&prev.id).map(|j| j + 1))
                                .unwrap_or(0);
                            r.entities.insert(at, e);
                        }
                    }
                }
            }
        }
    }
    r
}
