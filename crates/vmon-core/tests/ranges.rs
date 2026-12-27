//! パラメータの範囲の両端の点検。
use vmon_core::ranges::{End, check_ranges};
use vmon_core::recipe::Recipe;

fn recipe(params: &str, entities: &str, constraints: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }},
             "parameters": {{ {params} }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2, "cap": "round" }},
             "entities": [{entities}], "constraints": [{constraints}] }}"#
    ))
    .unwrap()
}

#[test]
fn padding_down_to_zero_pushes_the_stroke_out() {
    let r = recipe(
        r#""padding": { "value": 2, "min": 0, "max": 4 }"#,
        r#"{ "id": "box", "type": "rect", "x": "$padding", "y": "$padding", "w": "$width - 2 * $padding", "h": "$height - 2 * $padding" }"#,
        "",
    );
    let rep = check_ranges(&r);
    assert_eq!(rep.checked, 2);
    assert_eq!(rep.issues.len(), 1, "{:?}", rep.issues);
    let i = &rep.issues[0];
    assert_eq!((i.param.as_str(), i.end, i.value, i.entity), ("padding", End::Min, 0.0, Some(0)));
    assert!(i.text().starts_with("padding = 0（min）で: [見た目・はみ出し] box"), "{}", i.text());
}

#[test]
fn a_shape_that_shrinks_to_nothing_is_reported() {
    let r = recipe(
        r#""len": { "value": 8, "min": 0, "max": 10 }"#,
        r#"{ "id": "bar", "type": "line", "x1": 12, "y1": 12, "x2": "12 + $len", "y2": 12 }"#,
        "",
    );
    let rep = check_ranges(&r);
    assert!(rep.issues.iter().any(|i| i.end == End::Min && i.message.contains("bar が大きさ 0")), "{:?}", rep.issues);
    assert!(rep.issues.iter().all(|i| i.end == End::Min));
}

#[test]
fn a_constraint_that_only_holds_at_the_default_is_reported() {
    let r = recipe(
        r#""w": { "value": 8, "min": 6, "max": 10 }"#,
        r#"{ "id": "a", "type": "line", "x1": 4, "y1": 8, "x2": "4 + $w", "y2": 8 },
           { "id": "b", "type": "line", "x1": 4, "y1": 16, "x2": 12, "y2": 16 }"#,
        r#"{ "type": "equal", "a": "a", "b": "b", "note": "同じ長さ" }"#,
    );
    let rep = check_ranges(&r);
    assert_eq!(rep.issues.iter().filter(|i| i.message.contains("同じ長さ") && i.message.contains("満たさなくなります")).count(), 2, "{:?}", rep.issues);
}

#[test]
fn safe_ranges_and_expression_params_pass() {
    let r = recipe(
        r#""r": { "value": 6, "min": 4, "max": 8 }, "r2": "$r / 2", "fixed": 3"#,
        r#"{ "id": "ring", "type": "circle", "cx": 12, "cy": 12, "r": "$r" }"#,
        "",
    );
    let rep = check_ranges(&r);
    assert_eq!(rep.checked, 2);
    assert!(rep.issues.is_empty(), "{:?}", rep.issues);
}
