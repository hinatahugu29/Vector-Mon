//! 拘束を式に変える（焼き込み）の確認。
use vmon_core::bake::bake_constraint;
use vmon_core::constraints::ConstraintState;
use vmon_core::eval::{Level, evaluate};
use vmon_core::recipe::{Num, Recipe};

fn recipe(entities: &str, constraints: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "name": "b",
        "entities": [ {entities} ], "constraints": [ {constraints} ] }}"#
    ))
    .unwrap()
}

fn all_satisfied(r: &Recipe) -> bool {
    let ev = evaluate(r);
    ev.diagnostics.iter().all(|d| d.level != Level::Error)
        && ev.constraints.iter().all(|c| c.state == ConstraintState::Satisfied)
}

fn set(r: &mut Recipe, id: &str, key: &str, v: f64) {
    let i = r.entity_index(id).unwrap();
    r.entities[i].set_field(key, Num::Lit(v));
}

#[test]
fn concentric_becomes_structural() {
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 6 },
           { "id": "b", "type": "circle", "cx": 12, "cy": 12, "r": 2 }"#,
        r#"{ "type": "concentric", "a": "b", "b": "a" }"#,
    );
    let msg = bake_constraint(&mut r, 0).unwrap();
    assert!(msg.contains("b.cx = @a.cx"), "{msg}");
    // a を動かしても b がついてくる（ソルバーなしで満たされる）
    set(&mut r, "a", "cx", 9.0);
    set(&mut r, "a", "cy", 14.0);
    assert!(all_satisfied(&r));
}

#[test]
fn coincident_and_reverse_direction() {
    // a 側が式で書けないときは b 側を書き換える
    let mut r = recipe(
        r#"{ "id": "l1", "type": "line", "x1": "$pad", "y1": "$pad", "x2": 10, "y2": 10 },
           { "id": "l2", "type": "line", "x1": 2, "y1": 2, "x2": 20, "y2": 4 }"#,
        r#"{ "type": "coincident", "a": "l1.p1", "b": "l2.p1" }"#,
    );
    let msg = bake_constraint(&mut r, 0).unwrap();
    assert!(msg.contains("l2.x1 = @l1.p1.x"), "{msg}");
    r.canvas.padding = Num::Lit(4.0);
    assert!(all_satisfied(&r));
}

#[test]
fn point_on_line_keeps_position_along_line() {
    let mut r = recipe(
        r#"{ "id": "rail", "type": "line", "x1": 2, "y1": 4, "x2": 22, "y2": 14 },
           { "id": "dot", "type": "circle", "cx": 12, "cy": 9, "r": 1 }"#,
        r#"{ "type": "point_on", "a": "dot.center", "b": "rail" }"#,
    );
    bake_constraint(&mut r, 0).unwrap();
    set(&mut r, "rail", "y2", 20.0);
    r.parameters.get_mut("dot_center_t").unwrap().value = Num::Lit(0.2);
    assert!(all_satisfied(&r), "{:?}", evaluate(&r).constraints);
}

#[test]
fn point_on_circle_and_symmetric() {
    let mut r = recipe(
        r#"{ "id": "ring", "type": "circle", "cx": 12, "cy": 12, "r": 6 },
           { "id": "knob", "type": "line", "x1": 18, "y1": 12, "x2": 21, "y2": 12 },
           { "id": "left", "type": "line", "x1": 4, "y1": 6, "x2": 4, "y2": 18 },
           { "id": "right", "type": "line", "x1": 20, "y1": 6, "x2": 20, "y2": 18 }"#,
        r#"{ "type": "point_on", "a": "knob.p1", "b": "ring" },
           { "type": "symmetric", "a": "right.p1", "b": "left.p1", "axis": "vertical" }"#,
    );
    bake_constraint(&mut r, 0).unwrap();
    bake_constraint(&mut r, 1).unwrap();
    set(&mut r, "ring", "r", 4.0);
    set(&mut r, "left", "x1", 6.0);
    // knob.p1 は輪の上、right.p1 は left.p1 の鏡像のまま
    let ev = evaluate(&r);
    assert_eq!(ev.constraints[0].state, ConstraintState::Satisfied);
    assert_eq!(ev.constraints[1].state, ConstraintState::Satisfied);
}

#[test]
fn refusals_leave_recipe_unchanged() {
    // 同じ図形の中
    let mut r = recipe(
        r#"{ "id": "l", "type": "line", "x1": 2, "y1": 5, "x2": 20, "y2": 5 }"#,
        r#"{ "type": "horizontal", "a": "l" }"#,
    );
    let before = r.clone();
    assert!(bake_constraint(&mut r, 0).is_err());
    assert_eq!(r, before);
    // 未対応の種類
    let mut r = recipe(
        r#"{ "id": "a", "type": "line", "x1": 2, "y1": 5, "x2": 20, "y2": 5 },
           { "id": "b", "type": "line", "x1": 2, "y1": 9, "x2": 20, "y2": 9 }"#,
        r#"{ "type": "parallel", "a": "a", "b": "b" }"#,
    );
    assert!(bake_constraint(&mut r, 0).unwrap_err().contains("式にできません"));
    // 両側とも式で決まっている
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": "$cx", "cy": "$cy", "r": 6 },
           { "id": "b", "type": "circle", "cx": "@a.cx", "cy": "@a.cy", "r": 2 }"#,
        r#"{ "type": "concentric", "a": "a", "b": "b" }"#,
    );
    let before = r.clone();
    let e = bake_constraint(&mut r, 0).unwrap_err();
    assert!(e.contains("書き換えられません"), "{e}");
    assert_eq!(r, before);
}

#[test]
fn cycle_is_reverted() {
    // b は a に従っている。a を b に従わせると循環になる
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": "@b.cx", "cy": 12, "r": "$width / 4" },
           { "id": "b", "type": "circle", "cx": 12, "cy": 12, "r": 6 }"#,
        r#"{ "type": "equal", "a": "a", "b": "b" }"#,
    );
    let before = r.clone();
    // a.r は式で書き換えられない。b.r = @a.r にすると、a は cx で b を参照しているので循環になる
    let e = bake_constraint(&mut r, 0).unwrap_err();
    assert!(e.contains("戻しました"), "{e}");
    assert_eq!(r, before);
}
