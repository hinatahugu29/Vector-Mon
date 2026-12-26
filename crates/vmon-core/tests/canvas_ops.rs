//! キャンバス上の直接操作の中身: 3 点の円弧、トリム・星・角丸の点、関係を付ける候補。
use vmon_core::constraints::ConstraintState;
use vmon_core::edit::{HandleKind, drag_handle, handles};
use vmon_core::eval::evaluate;
use vmon_core::geom::{Geom, arc_through, nearest_fraction, p, point_at_fraction};
use vmon_core::recipe::Recipe;
use vmon_core::relate::{suggest_pair, suggest_single};
use vmon_core::solve::solve;

fn recipe(entities: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2 }},
             "entities": [{entities}] }}"#
    ))
    .unwrap()
}

#[test]
fn arc_through_three_points_passes_the_middle() {
    // 上半分（y 下向き）: 左 → 上 → 右
    let (c, r, s, e) = arc_through(p(4.0, 12.0), p(12.0, 4.0), p(20.0, 12.0)).unwrap();
    assert!(c.dist(p(12.0, 12.0)) < 1e-9 && (r - 8.0).abs() < 1e-9);
    let g = Geom::Arc { c, r, start: s, end: e };
    assert!(g.outline_distance(p(12.0, 4.0)) < 0.06);
    assert!(g.outline_distance(p(12.0, 20.0)) > 1.0, "下側は通らない");
    // 逆回り（左 → 下 → 右）でも通過点を通る
    let (c, r, s, e) = arc_through(p(4.0, 12.0), p(12.0, 20.0), p(20.0, 12.0)).unwrap();
    let g = Geom::Arc { c, r, start: s, end: e };
    assert!(g.outline_distance(p(12.0, 20.0)) < 0.06);
    assert!(g.outline_distance(p(12.0, 4.0)) > 1.0);
    assert!(arc_through(p(0.0, 0.0), p(1.0, 1.0), p(2.0, 2.0)).is_none());
}

#[test]
fn fractions_along_open_shapes() {
    let l = Geom::Line { a: p(0.0, 0.0), b: p(10.0, 0.0) };
    assert_eq!(point_at_fraction(&l, 0.3), Some(p(3.0, 0.0)));
    assert!((nearest_fraction(&l, p(7.0, 5.0)).unwrap() - 0.7).abs() < 1e-9);
    let pl = Geom::Polyline { pts: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)], closed: false };
    assert!(point_at_fraction(&pl, 0.75).unwrap().dist(p(10.0, 5.0)) < 1e-9);
    assert!((nearest_fraction(&pl, p(12.0, 5.0)).unwrap() - 0.75).abs() < 1e-9);
    let a = Geom::Arc { c: p(0.0, 0.0), r: 5.0, start: 0.0, end: 180.0 };
    assert!((nearest_fraction(&a, p(0.0, 9.0)).unwrap() - 0.5).abs() < 1e-9);
    // 弧の外側は近い端
    assert_eq!(nearest_fraction(&a, p(5.0, -1.0)), Some(0.0));
}

#[test]
fn trim_inner_and_round_handles_drag() {
    let mut r = recipe(
        r#"{ "id": "l", "type": "line", "x1": 0, "y1": 12, "x2": 20, "y2": 12, "trim_end": 0.5 },
           { "id": "s", "type": "polygon", "cx": 12, "cy": 12, "r": 9, "sides": 5, "inner": 4 },
           { "id": "pl", "type": "polyline", "points": [[2, 20], [12, 4], [22, 20]], "round": 1 }"#,
    );
    let ev = evaluate(&r);
    let h = handles(&r, &ev, 0).into_iter().find(|h| h.name == "trim_end").unwrap();
    assert_eq!(h.pos, p(10.0, 12.0));
    drag_handle(&mut r, &ev, &h, p(15.2, 30.0), None);
    assert!((evaluate(&r).entities[0].as_ref().unwrap().value("trim_end").unwrap() - 0.76).abs() < 1e-9);

    let hi = handles(&r, &ev, 1).into_iter().find(|h| matches!(h.kind, HandleKind::Inner)).unwrap();
    assert!((hi.pos.dist(p(12.0, 12.0)) - 4.0).abs() < 1e-9);
    drag_handle(&mut r, &ev, &hi, p(12.0, 18.0), None);
    assert_eq!(r.entities[1].inner, Some(vmon_core::recipe::Num::lit(6.0)));

    let hr = handles(&r, &ev, 2).into_iter().find(|h| h.name == "round").unwrap();
    // 点は頂点 (12, 4) から辺に沿った位置
    assert!(hr.pos.dist(p(12.0, 4.0)) > 0.1);
    let far = p(12.0, 4.0).add(p(2.0, 20.0).sub(p(12.0, 4.0)).scale(0.25));
    drag_handle(&mut r, &ev, &hr, far, None);
    let round = evaluate(&r).entities[2].as_ref().unwrap().value("round").unwrap();
    assert!(round > 1.0, "{round}");
    // 拘束・参照の基準は元の線（トリムしても p2 は端のまま）
    assert_eq!(evaluate(&r).entities[0].as_ref().unwrap().geom.point("p2"), Some(p(20.0, 12.0)));
}

#[test]
fn pair_suggestions_follow_kinds_and_solve() {
    let r = recipe(
        r#"{ "id": "a", "type": "line", "x1": 2, "y1": 4, "x2": 20, "y2": 4 },
           { "id": "b", "type": "line", "x1": 3, "y1": 10, "x2": 19, "y2": 13 },
           { "id": "c", "type": "circle", "cx": 12, "cy": 18, "r": 3 },
           { "id": "d", "type": "arc", "cx": 12, "cy": 17, "r": 5, "start": 180, "end": 360 }"#,
    );
    let ev = evaluate(&r);
    let labels = |v: Vec<vmon_core::relate::Suggestion>| v.into_iter().map(|s| s.constraint.kind).collect::<Vec<_>>();
    let ll = labels(suggest_pair(&r, &ev, 0, 1));
    assert!(ll.contains(&"parallel".to_string()) && ll.contains(&"perpendicular".to_string()) && ll.contains(&"coincident".to_string()));
    assert!(!ll.contains(&"tangent".to_string()));
    let cc = labels(suggest_pair(&r, &ev, 2, 3));
    assert!(cc.contains(&"concentric".to_string()) && cc.contains(&"tangent".to_string()));
    let lc = labels(suggest_pair(&r, &ev, 1, 2));
    assert!(lc.contains(&"tangent".to_string()) && lc.contains(&"point_on".to_string()));
    assert!(labels(suggest_single(&r, &ev, 0)).contains(&"horizontal".to_string()));
    assert!(suggest_pair(&r, &ev, 1, 1).is_empty());

    // 候補はどれも判定できる（未評価にならない）。付けて解けば満たす
    for (i, j) in [(0, 1), (2, 3), (1, 2), (0, 2)] {
        for s in suggest_pair(&r, &ev, i, j) {
            let mut r2 = r.clone();
            r2.constraints.push(s.constraint.clone());
            let st = evaluate(&r2).constraints.into_iter().last().unwrap();
            assert!(!matches!(st.state, ConstraintState::Unevaluated(_)), "{}: {:?}", s.label, st.state);
            let pinned: Vec<(usize, String)> = r2.entities[i].field_keys().into_iter().map(|k| (i, k)).collect();
            let rep = solve(&mut r2, &pinned);
            assert!(rep.solved, "{} ({i},{j}): {}", s.label, rep.message);
            // 基準の図形は動いていない
            assert_eq!(r2.entities[i], r.entities[i], "{}", s.label);
        }
    }
}
