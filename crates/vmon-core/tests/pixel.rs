//! 画素の揃い（にじみ）の判定。
use vmon_core::eval::evaluate;
use vmon_core::pixel::check_pixels;
use vmon_core::recipe::Recipe;

fn recipe(entities: &str, width: f64) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": {width} }},
             "entities": [{entities}] }}"#
    ))
    .unwrap()
}

fn report(r: &Recipe, size: u32) -> vmon_core::pixel::PixelReport {
    check_pixels(r, &evaluate(r), size)
}

#[test]
fn even_width_on_integer_and_odd_width_on_half_are_clean() {
    let r = recipe(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#, 2.0);
    assert!(report(&r, 24).issues.is_empty());
    let r = recipe(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 12.5, "x2": 20, "y2": 12.5 }"#, 1.0);
    assert!(report(&r, 24).issues.is_empty());
    // 48 px では 2 倍なので、0.5 の位置の 1 幅の線も揃う
    assert!(report(&r, 48).issues.is_empty());
}

#[test]
fn odd_width_on_integer_is_reported_with_shift_hint() {
    let r = recipe(r#"{ "id": "bar", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#, 1.0);
    let rep = report(&r, 24);
    assert_eq!(rep.issues.len(), 1);
    assert_eq!(rep.issues[0].id, "bar");
    assert!(rep.issues[0].message.contains("y=12"), "{}", rep.issues[0].message);
    assert!(rep.issues[0].message.contains("ずらす"), "{}", rep.issues[0].message);
    assert!(rep.notes.is_empty());
}

#[test]
fn fractional_width_is_a_note() {
    let r = recipe(r#"{ "id": "box", "type": "rect", "x": 4, "y": 4, "w": 16, "h": 16 }"#, 1.5);
    let rep = report(&r, 24);
    assert_eq!(rep.issues.len(), 1);
    assert!(rep.issues[0].message.contains("整数画素でない"), "{}", rep.issues[0].message);
    assert!(rep.notes.iter().any(|n| n.contains("線幅 1.5")));
    // 16 px では 1.5 × 2/3 = 1 px で、辺 4±0.75 → 2.17 px などでずれる
    assert!(!report(&r, 16).issues.is_empty());
}

#[test]
fn diagonal_and_circles_are_ignored_and_samples_at_24_are_clean() {
    let r = recipe(
        r#"{ "id": "d", "type": "line", "x1": 4, "y1": 4, "x2": 20, "y2": 20 },
           { "id": "c", "type": "circle", "cx": 12, "cy": 12, "r": 5 }"#,
        1.0,
    );
    assert!(report(&r, 24).issues.is_empty());
    for (name, json) in vmon_core::samples::SAMPLES {
        let r = Recipe::from_json_str(json).unwrap();
        let rep = report(&r, 24);
        assert!(rep.issues.is_empty(), "{name}: {:?}", rep.issues);
    }
}

#[test]
fn curve_ends_are_checked_apart_from_edges() {
    // 線幅 2 の円: 中心 12・半径 4 なら端の縁は 7, 9, 15, 17 で揃う。半径 4.5 だとずれる
    let r = recipe(r#"{ "id": "o", "type": "circle", "cx": 12, "cy": 12, "r": 4 }"#, 2.0);
    let rep = report(&r, 24);
    assert!(rep.issues.is_empty() && rep.curve_issues.is_empty(), "{:?}", rep.curve_issues);
    let r = recipe(r#"{ "id": "o", "type": "circle", "cx": 12, "cy": 12, "r": 4.5 }"#, 2.0);
    let rep = report(&r, 24);
    assert!(rep.issues.is_empty(), "辺のずれとは分ける");
    assert_eq!(rep.curve_issues.len(), 1);
    let m = &rep.curve_issues[0].message;
    assert!(m.contains("曲線の端 x=16.5") && m.contains("曲線の端 y=7.5"), "{m}");
    // 小さすぎる曲がり（曲率の半径 2 px 未満）は見ない
    let r = recipe(r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 1.5 }"#, 2.0);
    assert!(report(&r, 24).curve_issues.is_empty());
    // 楕円・円弧（掃引の内側の端だけ）
    let r = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": 6, "ry": 4.5 }"#, 2.0);
    let m = report(&r, 24).curve_issues[0].message.clone();
    assert!(m.contains("y=7.5") && !m.contains("x="), "{m}");
    let r = recipe(r#"{ "id": "a", "type": "arc", "cx": 12, "cy": 12, "r": 4.5, "start": 180, "end": 360 }"#, 2.0);
    let m = report(&r, 24).curve_issues[0].message.clone();
    assert!(m.contains("y=7.5") && !m.contains("x="), "上の端だけ（左右の端は円弧の両端）: {m}");
    // 3 次ベジェ曲線の端（パス）
    let r = recipe(
        r#"{ "id": "c", "type": "path", "paths": [ { "nodes": [ { "x": 4, "y": 16, "ox": 4, "oy": 6.5 }, { "x": 20, "y": 16, "ix": 20, "iy": 6.5 } ] } ] }"#,
        2.0,
    );
    let rep = report(&r, 24);
    let m = &rep.curve_issues[0].message;
    // 頂点 y = 16 - 0.75 * 9.5 = 8.875
    assert!(m.contains("曲線の端 y=8.875"), "{m}");
    // 45° 回したものは見ない（回転配列の複製）
    let mut r = recipe(r#"{ "id": "o", "type": "circle", "cx": 6, "cy": 12, "r": 2.5 }"#, 2.0);
    r.modifiers.push(vmon_core::recipe::Modifier { kind: "rotate_array".into(), entities: vec!["o".into()], count: Some(vmon_core::recipe::Num::Lit(8.0)), ..Default::default() });
    let rep = report(&r, 24);
    assert_eq!(rep.curve_issues.len(), 1, "元と 90° ごとの複製だけ、まとめて 1 つ");
}
