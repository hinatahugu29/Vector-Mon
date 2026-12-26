//! AI の返答の取り込み: 違いの一覧と、選んだ違いだけの取り込み。
use vmon_core::merge::{ChangeKind, Section, diff, merge};
use vmon_core::recipe::{Num, Recipe};

fn recipe(params: &str, entities: &str, constraints: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "name": "x", "canvas": {{ "width": 24, "height": 24 }},
             "parameters": {{ {params} }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2 }},
             "entities": [{entities}], "constraints": [{constraints}] }}"#
    ))
    .unwrap()
}

fn old() -> Recipe {
    recipe(
        r#""pad": 2, "gone": 1"#,
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 6 },
           { "id": "b", "type": "line", "x1": 2, "y1": 2, "x2": 22, "y2": 22 },
           { "id": "old", "type": "rect", "x": 2, "y": 2, "w": 4, "h": 4 }"#,
        "",
    )
}

fn new() -> Recipe {
    recipe(
        r#""pad": 3, "gap": 1.5"#,
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 8 },
           { "id": "mid", "type": "circle", "cx": 12, "cy": 12, "r": 2 },
           { "id": "b", "type": "line", "x1": 2, "y1": 2, "x2": 22, "y2": 22 }"#,
        r#"{ "type": "horizontal", "a": "b" }"#,
    )
}

#[test]
fn diff_lists_changes_by_id_and_name() {
    let d = diff(&old(), &new());
    let find = |s: Section, k: &str| d.iter().find(|c| c.section == s && c.key == k).cloned();
    let a = find(Section::Entity, "a").unwrap();
    assert_eq!(a.kind, ChangeKind::Changed);
    assert_eq!(a.summary, "r: 6 → 8");
    assert_eq!(find(Section::Entity, "mid").unwrap().kind, ChangeKind::Added);
    assert_eq!(find(Section::Entity, "old").unwrap().kind, ChangeKind::Removed);
    assert!(find(Section::Entity, "b").is_none(), "変わっていない図形は出さない");
    assert_eq!(find(Section::Parameter, "pad").unwrap().kind, ChangeKind::Changed);
    assert_eq!(find(Section::Parameter, "gap").unwrap().kind, ChangeKind::Added);
    assert_eq!(find(Section::Parameter, "gone").unwrap().kind, ChangeKind::Removed);
    assert!(find(Section::Constraints, "").unwrap().summary.contains("0 件 → 1 件"));
    assert!(diff(&old(), &old()).is_empty());
}

#[test]
fn merge_all_equals_new_and_none_equals_old() {
    let (o, n) = (old(), new());
    let d = diff(&o, &n);
    assert_eq!(merge(&o, &n, &d, &vec![false; d.len()]), o);
    let all = merge(&o, &n, &d, &vec![true; d.len()]);
    // 並びも含めて new と同じ
    assert_eq!(all.entities, n.entities);
    assert_eq!(all.parameters, n.parameters);
    assert_eq!(all.constraints, n.constraints);
}

#[test]
fn merge_selected_only() {
    let (o, n) = (old(), new());
    let d = diff(&o, &n);
    // 図形 mid の追加と a の変更だけ取り込む（old の削除・パラメータは取り込まない）
    let accept: Vec<bool> = d.iter().map(|c| c.section == Section::Entity && (c.key == "mid" || c.key == "a")).collect();
    let r = merge(&o, &n, &d, &accept);
    let ids: Vec<&str> = r.entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["a", "mid", "b", "old"]);
    assert_eq!(r.entities[0].r, Some(Num::lit(8.0)));
    assert_eq!(r.parameters, o.parameters);
    assert!(r.constraints.is_empty());
}

#[test]
fn param_group_round_trip_and_diff() {
    let r = recipe(r#""pad": 2, "tab_w": { "value": 7, "group": "タブ" }, "tab_h": { "value": 3, "min": 1, "group": "タブ" }"#, "", "");
    assert_eq!(r.parameters.get("pad").unwrap().group, None);
    assert_eq!(r.parameters.get("tab_w").unwrap().group.as_deref(), Some("タブ"));
    let json = r.to_json_pretty();
    assert!(json.contains(r#""pad": 2"#), "見出しのないものは今までどおり数だけ: {json}");
    assert!(json.contains(r#""group": "タブ""#));
    assert_eq!(Recipe::from_json_str(&json).unwrap().parameters, r.parameters);
    // 見出しだけの変更も違いとして出る
    let mut n = r.clone();
    n.parameters.get_mut("pad").unwrap().group = Some("余白".into());
    let d = diff(&r, &n);
    assert_eq!(d.len(), 1);
    assert!(d[0].summary.contains("group"), "{}", d[0].summary);
}
