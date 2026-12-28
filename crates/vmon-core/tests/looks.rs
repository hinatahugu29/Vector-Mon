//! 見た目の点検（線幅込みで崩れて見える形）。
use vmon_core::eval::evaluate;
use vmon_core::looks::{LookKind, check_looks};
use vmon_core::recipe::Recipe;

fn recipe(entities: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2, "cap": "round" }},
             "entities": [{entities}] }}"#
    ))
    .unwrap()
}

fn kinds(entities: &str) -> Vec<(LookKind, String)> {
    let r = recipe(entities);
    check_looks(&r, &evaluate(&r)).issues.into_iter().map(|i| (i.kind, i.message)).collect()
}

fn has(entities: &str, k: LookKind) -> bool {
    let v = kinds(entities);
    v.iter().any(|(x, _)| *x == k)
}

#[test]
fn a_tiny_stroked_circle_is_a_blob() {
    assert!(has(r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 0.8 }"#, LookKind::Blob));
    // 塗りだけの小さい丸は意図どおり
    assert!(kinds(r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 1.5, "style": { "stroke": "none", "fill": "currentColor" } }"#).is_empty());
    assert!(kinds(r#"{ "id": "ring", "type": "circle", "cx": 12, "cy": 12, "r": 6 }"#).is_empty());
}

#[test]
fn round_caps_past_the_edge_overflow() {
    // 端点は内側でも、丸い線端が 1 はみ出す
    assert!(has(r#"{ "id": "h", "type": "line", "x1": 0, "y1": 12, "x2": 12, "y2": 12 }"#, LookKind::Overflow));
    assert!(has(r#"{ "id": "box", "type": "rect", "x": 0.5, "y": 2, "w": 20, "h": 20 }"#, LookKind::Overflow));
    assert!(kinds(r#"{ "id": "h", "type": "line", "x1": 1, "y1": 12, "x2": 12, "y2": 12 }"#).is_empty());
}

#[test]
fn parallel_lines_too_close_stick_together() {
    // 中心線の間 2.5、線幅 2 → すき間 0.5
    assert!(has(
        r#"{ "id": "a", "type": "line", "x1": 4, "y1": 10, "x2": 20, "y2": 10 },
           { "id": "b", "type": "line", "x1": 4, "y1": 12.5, "x2": 20, "y2": 12.5 }"#,
        LookKind::TooClose
    ));
    // 中心線の間 3 なら 1 px あく
    assert!(kinds(
        r#"{ "id": "a", "type": "line", "x1": 4, "y1": 10, "x2": 20, "y2": 10 },
           { "id": "b", "type": "line", "x1": 4, "y1": 13, "x2": 20, "y2": 13 }"#
    )
    .is_empty());
}

#[test]
fn an_end_just_short_of_a_line_floats() {
    // 縦線の端が横線の中心線から 2.4（線の外側どうしで 0.4）手前で止まる
    assert!(has(
        r#"{ "id": "top", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 },
           { "id": "post", "type": "line", "x1": 12, "y1": 8.4, "x2": 12, "y2": 20 }"#,
        LookKind::Floating
    ));
    // 中心線で止めればつながる
    assert!(kinds(
        r#"{ "id": "top", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 },
           { "id": "post", "type": "line", "x1": 12, "y1": 6, "x2": 12, "y2": 20 }"#
    )
    .is_empty());
}

#[test]
fn an_end_just_past_a_line_overshoots() {
    // 中心線を 0.6 越える → 丸い端が 1.6 はみ出す
    assert!(has(
        r#"{ "id": "top", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 },
           { "id": "post", "type": "line", "x1": 12, "y1": 5.4, "x2": 12, "y2": 20 }"#,
        LookKind::Overshoot
    ));
    // 大きく突き抜けるのは意図（十字など）
    assert!(kinds(
        r#"{ "id": "top", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 },
           { "id": "post", "type": "line", "x1": 12, "y1": 4, "x2": 12, "y2": 20 }"#
    )
    .is_empty());
}

#[test]
fn a_mark_on_a_filled_badge_is_meant_to_overlap() {
    assert!(kinds(
        r##"{ "id": "badge", "type": "circle", "cx": 12, "cy": 12, "r": 6, "style": { "stroke": "none", "fill": "currentColor" } },
           { "id": "mark", "type": "line", "x1": 10, "y1": 12, "x2": 14, "y2": 12, "style": { "stroke": "#fff" } }"##
    )
    .is_empty());
}

#[test]
fn bundled_samples_pass_except_known_ones() {
    for (name, json) in vmon_core::samples::SAMPLES {
        let r = Recipe::from_json_str(json).unwrap();
        let rep = check_looks(&r, &evaluate(&r));
        assert!(rep.issues.is_empty(), "{name}: {:?}", rep.issues.iter().map(|i| &i.message).collect::<Vec<_>>());
    }
}

#[test]
fn example_files_pass() {
    for d in ["../../examples/recipes", "../../examples/sets/essentials"] {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let r = Recipe::from_json_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            let rep = check_looks(&r, &evaluate(&r));
            assert!(rep.issues.is_empty(), "{}: {:?}", p.display(), rep.issues.iter().map(|i| &i.message).collect::<Vec<_>>());
            // 24 px で、にじむ辺も曲線の端のずれもない
            let px = vmon_core::pixel::check_pixels(&r, &evaluate(&r), 24);
            let all: Vec<&String> = px.issues.iter().chain(&px.curve_issues).map(|i| &i.message).collect();
            assert!(all.is_empty() && px.notes.is_empty(), "{}: {all:?} {:?}", p.display(), px.notes);
        }
    }
}

#[test]
fn a_gap_hidden_under_another_line_does_not_count() {
    // 2 本の縦線の間 0.5 は狭いが、上に太い横線が重なっていて見えない
    let near = r#"{ "id": "a", "type": "line", "x1": 10, "y1": 4, "x2": 10, "y2": 12 },
                  { "id": "b", "type": "line", "x1": 12.5, "y1": 12, "x2": 12.5, "y2": 20 }"#;
    assert!(has(near, LookKind::TooClose));
    assert!(kinds(&format!(r#"{near}, {{ "id": "cover", "type": "line", "x1": 6, "y1": 12, "x2": 18, "y2": 12, "style": {{ "stroke_width": 3 }} }}"#))
        .iter()
        .all(|(k, _)| *k != LookKind::TooClose));
}

#[test]
fn too_many_items_skip_pairs_and_finish_quickly() {
    let mut r = recipe(r#"{ "id": "a", "type": "circle", "cx": 2, "cy": 2, "r": 1.5 }"#);
    let array = |n: usize| -> vmon_core::recipe::Modifier {
        serde_json::from_str(&format!(r#"{{ "type": "linear_array", "entities": ["a"], "count": {n}, "dx": 0.1, "dy": 0.1 }}"#)).unwrap()
    };
    r.modifiers = vec![array(40), array(40)];
    let t = std::time::Instant::now();
    let ev = evaluate(&r);
    assert_eq!(ev.scene.len(), 1600);
    assert!(check_looks(&r, &ev).pairs_skipped);
    assert!(t.elapsed().as_secs() < 20, "固まらない");
    // さらに重ねると、複製そのものを断る
    r.modifiers.push(array(40));
    let ev = evaluate(&r);
    assert_eq!((ev.scene.len(), ev.error_count()), (1600, 1));
    assert!(ev.diagnostics.iter().any(|d| d.message.contains("複製が多すぎる")));
}

#[test]
fn a_gap_cut_around_a_badge_is_not_too_close() {
    let line = r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#;
    let badge = |cy: f64| format!(r#"{line}, {{ "id": "b", "type": "circle", "cx": 12, "cy": {cy}, "r": 3, "style": {{ "fill": "currentColor", "stroke": "none" }} }}"#);
    let with_gap = |cy: f64, gap: f64| {
        let mut r = recipe(&badge(cy));
        r.modifiers = serde_json::from_str(&format!(r#"[{{ "type": "subtract", "entities": ["l"], "cutters": ["b"], "gap": {gap}, "keep": true }}]"#)).unwrap();
        check_looks(&r, &evaluate(&r)).issues.into_iter().map(|i| (i.kind, i.message)).collect::<Vec<_>>()
    };
    assert!(has(&badge(15.3), LookKind::TooClose), "切り抜きがなければ、くっつく");
    assert!(with_gap(15.3, 1.5).is_empty(), "{:?}", with_gap(15.3, 1.5));
    assert!(with_gap(14.0, 1.5).is_empty());
    // すき間が細すぎるときは、見えているすき間の幅で知らせる
    let v = with_gap(15.3, 0.5);
    assert!(v.len() == 1 && v[0].0 == LookKind::TooClose && v[0].1.contains("すき間が 0.5 "), "{v:?}");
}
