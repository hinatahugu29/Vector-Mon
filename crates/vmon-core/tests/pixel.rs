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
