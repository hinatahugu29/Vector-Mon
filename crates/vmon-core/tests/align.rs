//! 複数の図形を揃える・等間隔に並べる（拘束と式で残す）の確認。
use vmon_core::align::{Edge, align, distribute};
use vmon_core::bake::bake_constraint;
use vmon_core::constraints::ConstraintState;
use vmon_core::eval::{Ctx, evaluate};
use vmon_core::recipe::{Num, Recipe};

fn recipe(entities: &str) -> Recipe {
    Recipe::from_json_str(&format!(r#"{{ "format": "vector-mon/recipe", "version": 1, "entities": [ {entities} ] }}"#)).unwrap()
}

const SHAPES: &str = r#"
    { "id": "box", "type": "rect", "x": 3, "y": 4, "w": 8, "h": 5 },
    { "id": "dot", "type": "circle", "cx": 15, "cy": 12, "r": 2 },
    { "id": "eye", "type": "ellipse", "cx": 9, "cy": 17, "rx": 4, "ry": 2 },
    { "id": "bar", "type": "line", "x1": 20, "y1": 6, "x2": 14, "y2": 9 },
    { "id": "tri", "type": "polygon", "cx": 12, "cy": 12, "r": 3, "sides": 3 },
    { "id": "zig", "type": "polyline", "points": [[2, 20], [5, 14], [9, 21]] },
    { "id": "leaf", "type": "path", "paths": [ { "closed": true, "nodes": [
        { "x": 4, "y": 10, "ox": 4, "oy": 4 }, { "x": 14, "y": 10, "ix": 14, "iy": 4 } ] } ] }"#;

fn at(r: &Recipe, id: &str, prop: &str) -> f64 {
    Ctx::new(r).entity_scalar(id, prop).unwrap_or_else(|e| panic!("{id}.{prop}: {e}"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

fn satisfied(r: &Recipe) -> bool {
    let ev = evaluate(r);
    ev.error_count() == 0 && ev.constraints.iter().all(|c| c.state == ConstraintState::Satisfied)
}

#[test]
fn every_shape_has_edges() {
    let r = recipe(SHAPES);
    for (id, want) in [
        ("box", [3.0, 7.0, 11.0, 4.0, 6.5, 9.0]),
        ("dot", [13.0, 15.0, 17.0, 10.0, 12.0, 14.0]),
        ("eye", [5.0, 9.0, 13.0, 15.0, 17.0, 19.0]),
        ("bar", [14.0, 17.0, 20.0, 6.0, 7.5, 9.0]),
        ("zig", [2.0, 5.5, 9.0, 14.0, 17.5, 21.0]),
        // 取っ手（y = 4）でなく、曲線のいちばん上（10 と 4 の 3/4 の所）
        ("leaf", [4.0, 9.0, 14.0, 5.5, 7.75, 10.0]),
    ] {
        for (e, w) in Edge::ALL.into_iter().zip(want) {
            assert!(close(at(&r, id, e.prop()), w), "{id}.{}: {} != {w}", e.prop(), at(&r, id, e.prop()));
        }
    }
}

#[test]
fn align_moves_without_resizing_and_leaves_constraints() {
    for edge in Edge::ALL {
        for as_expr in [false, true] {
            let mut r = recipe(SHAPES);
            let before = r.clone();
            let all: Vec<usize> = (0..r.entities.len()).collect();
            let rep = align(&mut r, &all, edge, as_expr);
            assert!(rep.skipped.is_empty(), "{edge:?} {as_expr}: {:?}", rep.skipped);
            assert_eq!(r.constraints.len(), 6);
            assert!(satisfied(&r), "{edge:?} {as_expr}");
            assert_eq!(r.entities[0], before.entities[0], "基準は動かない");
            for e in &before.entities {
                for (lo, hi) in [("left", "right"), ("top", "bottom")] {
                    let size = |r: &Recipe| at(r, &e.id, hi) - at(r, &e.id, lo);
                    assert!(close(size(&r), size(&before)), "{edge:?} {as_expr} {}", e.id);
                }
            }
            // 動かない向きはそのまま
            let other = if edge.is_x() { "top" } else { "left" };
            assert!(close(at(&r, "zig", other), at(&before, "zig", other)));
            // もう一度揃えても、同じ拘束を重ねない
            if !as_expr {
                align(&mut r, &all, edge, false);
                assert_eq!(r.constraints.len(), 6);
            }
        }
    }
}

#[test]
fn aligned_expressions_follow_the_base_and_sizes() {
    for edge in Edge::ALL {
        let mut r = recipe(SHAPES);
        align(&mut r, &[0, 1, 2, 3, 4, 5, 6], edge, true);
        for (k, v) in [("x", 6.0), ("y", 2.0), ("w", 10.0), ("h", 7.0)] {
            r.entities[0].set_field(k, Num::Lit(v));
        }
        assert!(satisfied(&r), "{edge:?}");
    }
}

#[test]
fn solving_moves_aligned_shapes_without_resizing() {
    use vmon_core::solve::solve;
    for edge in Edge::ALL {
        let mut r = recipe(SHAPES);
        align(&mut r, &[0, 1, 2, 3, 4, 5, 6], edge, false);
        // 上下も左右も、途中の図形（鎖の先）も動かしてから解く
        let sizes = |r: &Recipe| -> Vec<f64> {
            r.entities.iter().flat_map(|e| [at(r, &e.id, "right") - at(r, &e.id, "left"), at(r, &e.id, "bottom") - at(r, &e.id, "top")]).collect()
        };
        for (i, k) in [(0, "x"), (0, "y"), (1, "cx"), (1, "cy")] {
            let mut m = r.clone();
            let v = m.entities[i].field(k).cloned().unwrap();
            let Num::Lit(v) = v else { panic!() };
            m.entities[i].set_field(k, Num::Lit(v + 1.5));
            let rep = solve(&mut m, &[(i, k.to_string())]);
            assert!(rep.solved && satisfied(&m), "{edge:?} {i}.{k}: {}", rep.message);
            assert_eq!(m.entities[i].field(k), Some(&Num::Lit(v + 1.5)), "動かした図形はそのまま");
            assert!(sizes(&m).iter().zip(sizes(&r)).all(|(a, b)| close(*a, b)), "{edge:?} {i}.{k}");
        }
    }
    // 両方とも動かせない（式と lock）なら、解けずにそのまま
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": "$cx", "cy": 4, "r": 2, "lock": ["r"] },
           { "id": "b", "type": "circle", "cx": 5, "cy": 9, "r": 2, "lock": ["cx", "r", "cy"] }"#,
    );
    r.constraints = serde_json::from_str(r#"[{ "type": "equal", "a": "a.left", "b": "b.left" }]"#).unwrap();
    let before = r.clone();
    assert!(!solve(&mut r, &[]).solved);
    assert_eq!(r, before);
}

#[test]
fn align_skips_what_it_cannot_move() {
    let mut r = recipe(
        r#"{ "id": "a", "type": "rect", "x": 2, "y": 2, "w": 4, "h": 4 },
           { "id": "b", "type": "circle", "cx": "$cx", "cy": 8, "r": 2 },
           { "id": "c", "type": "circle", "cx": 9, "cy": 8, "r": 2, "lock": ["cx"] },
           { "id": "d", "type": "circle", "cx": 9, "cy": 8, "r": 2 }"#,
    );
    let before = r.clone();
    let rep = align(&mut r, &[0, 1, 2, 3], Edge::Left, false);
    assert_eq!(rep.aligned, ["d"]);
    assert_eq!(rep.skipped.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    assert_eq!(r.entities[..3], before.entities[..3]);
    assert_eq!(r.constraints.len(), 1);

    // 基準が相手を参照している: 式にすると循環、数値でも一緒に動くので揃わない → 何も変えない
    for as_expr in [false, true] {
        let mut r = recipe(
            r#"{ "id": "a", "type": "circle", "cx": "@b.cx + 3", "cy": 8, "r": 2 },
               { "id": "b", "type": "circle", "cx": 5, "cy": 8, "r": 2 }"#,
        );
        let before = r.clone();
        let rep = align(&mut r, &[0, 1], Edge::CenterX, as_expr);
        assert_eq!(rep.skipped.len(), 1, "{as_expr}");
        assert_eq!(r, before);
    }
}

#[test]
fn distribute_makes_a_gap_parameter() {
    let mut r = recipe(
        r#"{ "id": "c", "type": "line", "x1": 20, "y1": 4, "x2": 22, "y2": 9 },
           { "id": "a", "type": "rect", "x": 2, "y": 2, "w": 4, "h": 4 },
           { "id": "b", "type": "circle", "cx": 9, "cy": 8, "r": 2 }"#,
    );
    let name = distribute(&mut r, &[0, 1, 2], true).unwrap();
    // 並びは位置の順（a, b, c）。両端は動かず、すき間は (20 - 6 - 4) / 2 = 5
    assert_eq!(name, "gap_x");
    assert_eq!(r.parameters.get("gap_x").unwrap().value, Num::Lit(5.0));
    let gaps = |r: &Recipe| (at(r, "b", "left") - at(r, "a", "right"), at(r, "c", "left") - at(r, "b", "right"));
    assert_eq!(gaps(&r), (5.0, 5.0));
    assert_eq!((at(&r, "a", "left"), at(&r, "c", "right")), (2.0, 22.0));
    // 間隔も大きさも、変えれば並びがついてくる
    r.parameters.get_mut("gap_x").unwrap().value = Num::Lit(3.0);
    r.entities[2].set_field("r", Num::Lit(1.0));
    assert!(close(gaps(&r).1, 3.0), "{:?}", gaps(&r));
    assert_eq!(evaluate(&r).error_count(), 0);

    // もう一度は、位置が式なのでできない（レシピは変わらない）
    let before = r.clone();
    assert!(distribute(&mut r, &[0, 1, 2], true).is_err());
    assert_eq!(r, before);
    // 縦の順（a, c, b）は横の参照の向き（c → b）と逆なので循環する → 断って、レシピは変えない
    assert!(distribute(&mut r, &[0, 1, 2], false).unwrap_err().contains("循環"));
    assert_eq!(r, before);
    assert!(distribute(&mut r, &[0, 1], true).is_err());
}

#[test]
fn distribute_both_ways_when_the_order_agrees() {
    // 階段状の並びなら、横にも縦にも等間隔にできる
    let mut r = recipe(
        r#"{ "id": "a", "type": "rect", "x": 2, "y": 2, "w": 2, "h": 2 },
           { "id": "b", "type": "rect", "x": 7, "y": 9, "w": 4, "h": 2 },
           { "id": "c", "type": "polyline", "points": [[18, 18], [22, 22]] }"#,
    );
    assert_eq!(distribute(&mut r, &[2, 0, 1], true).unwrap(), "gap_x");
    assert_eq!(distribute(&mut r, &[2, 0, 1], false).unwrap(), "gap_y");
    assert_eq!(evaluate(&r).error_count(), 0);
    assert!(close(at(&r, "b", "top") - at(&r, "a", "bottom"), at(&r, "c", "top") - at(&r, "b", "bottom")));
    assert_eq!((at(&r, "c", "right"), at(&r, "c", "bottom")), (22.0, 22.0));
}

#[test]
fn baking_equal_uses_the_named_property() {
    // 端どうしの equal を式にしても、半径には触れない
    let mut r = recipe(SHAPES);
    align(&mut r, &[1, 2], Edge::Left, false);
    let msg = bake_constraint(&mut r, 0).unwrap();
    assert!(msg.contains("dot.cx = @eye.left + 2"), "{msg}");
    assert_eq!(r.entities[1].field("r"), Some(&Num::Lit(2.0)));
    r.entities[2].set_field("cx", Num::Lit(14.0));
    assert!(satisfied(&r));

    // 項目どうし・半径どうし
    let mut r = recipe(SHAPES);
    r.constraints = serde_json::from_str(r#"[{ "type": "equal", "a": "box.w", "b": "eye.rx" }, { "type": "equal", "a": "dot.d", "b": "eye.rx" }]"#).unwrap();
    assert!(bake_constraint(&mut r, 0).unwrap().contains("box.w = @eye.rx"));
    // 直径は直接の項目でないので、逆向き（楕円の側）を式にする
    assert!(bake_constraint(&mut r, 1).unwrap().contains("eye.rx = @dot.d"));
    assert!(satisfied(&r));
}

#[test]
fn center_moves_shapes_as_one_group() {
    use vmon_core::align::center_on_canvas;
    for h in [true, false] {
        let (lo, hi) = if h { ("left", "right") } else { ("top", "bottom") };
        let mid = |r: &Recipe, id: &str| (at(r, id, lo) + at(r, id, hi)) / 2.0;
        // 1 つずつ: どの種類も中央に来る。式にすると、キャンバスを変えても中央のまま
        for i in 0..7 {
            for as_expr in [false, true] {
                let mut r = recipe(SHAPES);
                let id = r.entities[i].id.clone();
                let size = at(&r, &id, hi) - at(&r, &id, lo);
                center_on_canvas(&mut r, &[i], h, as_expr).unwrap();
                assert!(close(mid(&r, &id), 12.0) && close(at(&r, &id, hi) - at(&r, &id, lo), size), "{id} {h} {as_expr}");
                (r.canvas.width, r.canvas.height) = (Num::Lit(32.0), Num::Lit(32.0));
                assert!(close(mid(&r, &id), if as_expr { 16.0 } else { 12.0 }), "{id} {h} {as_expr}");
            }
        }
        // まとめて: 並びはそのまま、全体が中央
        let before = recipe(SHAPES);
        let mut r = before.clone();
        assert_eq!(center_on_canvas(&mut r, &[0, 1, 2, 3, 4, 5, 6], h, true), Ok(true));
        let ids: Vec<&str> = before.entities.iter().map(|e| e.id.as_str()).collect();
        let d = at(&r, ids[0], lo) - at(&before, ids[0], lo);
        assert!(ids.iter().all(|id| close(at(&r, id, lo) - at(&before, id, lo), d)));
        let (a, b) = ids.iter().fold((f64::MAX, f64::MIN), |(a, b), id| (a.min(at(&r, id, lo)), b.max(at(&r, id, hi))));
        assert!(close(a + b, 24.0));
        assert_eq!(center_on_canvas(&mut r, &[0, 1, 2, 3, 4, 5, 6], h, false), Ok(false), "もう中央");
    }
}

#[test]
fn center_handles_expressions_and_copies() {
    use vmon_core::align::center_on_canvas;
    // b は a に式で付いているので、a を動かせば一緒に動く
    let mut r = recipe(
        r#"{ "id": "a", "type": "rect", "x": 2, "y": 4, "w": 4, "h": 4 },
           { "id": "b", "type": "rect", "x": "@a.right + 2", "y": 4, "w": 4, "h": 4 }"#,
    );
    assert_eq!(center_on_canvas(&mut r, &[0, 1], true, false), Ok(true));
    assert!(close(at(&r, "a", "left"), 7.0) && close(at(&r, "b", "right"), 17.0));
    // 動かせない図形があれば、全体を変えない
    let mut r = recipe(
        r#"{ "id": "a", "type": "rect", "x": 2, "y": 4, "w": 4, "h": 4 },
           { "id": "b", "type": "circle", "cx": "$pad + 7", "cy": 4, "r": 1 }"#,
    );
    let before = r.clone();
    assert!(center_on_canvas(&mut r, &[0, 1], true, false).unwrap_err().contains("b.cx"));
    assert_eq!(r, before);
    // 線形配列は、増えた分も含めて測る（3 個で 2〜14 → 6〜18）
    let array = |m: &str| {
        let mut r = recipe(r#"{ "id": "a", "type": "rect", "x": 2, "y": 4, "w": 2, "h": 4 }"#);
        r.modifiers = serde_json::from_str(m).unwrap();
        assert_eq!(evaluate(&r).error_count(), 0);
        r
    };
    for as_expr in [false, true] {
        let mut r = array(r#"[{ "type": "linear_array", "entities": ["a"], "count": 3, "dx": 5, "dy": 0 }]"#);
        assert_eq!(center_on_canvas(&mut r, &[0], true, as_expr), Ok(true));
        assert!(close(at(&r, "a", "left"), 6.0), "{}", at(&r, "a", "left"));
    }
    // 左右のミラー: 左右には動かさない（見た目が崩れる）が、上下には動かせる
    let mut r = array(r#"[{ "type": "mirror", "entities": ["a"], "axis": "vertical", "at": 12 }]"#);
    assert!(center_on_canvas(&mut r, &[0], true, false).unwrap_err().contains("ミラー"));
    assert_eq!(center_on_canvas(&mut r, &[0], false, false), Ok(true));
    assert!(close(at(&r, "a", "cy"), 12.0));
}
