#![allow(clippy::needless_range_loop)]
//! 受け入れ確認: サンプルの読込・パラメータ追随・保存往復・貼り付け・SVG・拘束・ドラッグ方針。

use vmon_core::constraints::ConstraintState;
use vmon_core::edit::{drag_handle, freeze_field, handles, hit_test, move_entity};
use vmon_core::eval::{Level, evaluate};
use vmon_core::geom::{Geom, p};
use vmon_core::recipe::{Constraint, Entity, Num, Recipe};
use vmon_core::render::{RenderOptions, png_bytes, render_icon};
use vmon_core::samples::SAMPLES;
use vmon_core::solve::solve;
use vmon_core::svg::to_svg;

fn sample(i: usize) -> Recipe {
    Recipe::from_json_str(SAMPLES[i].1).unwrap()
}

fn assert_clean(r: &Recipe) {
    let ev = evaluate(r);
    let errs: Vec<_> = ev
        .diagnostics
        .iter()
        .filter(|d| d.level == Level::Error)
        .collect();
    assert!(errs.is_empty(), "{}: {errs:?}", r.name);
    for c in &ev.constraints {
        assert_eq!(
            c.state,
            ConstraintState::Satisfied,
            "{} constraint {} ({:?}) residual {}",
            r.name,
            c.index,
            r.constraints[c.index].note,
            c.residual
        );
    }
}

fn set_param(r: &mut Recipe, name: &str, v: f64) {
    r.parameters.get_mut(name).unwrap().value = Num::Lit(v);
}

#[test]
fn samples_load_and_satisfy_constraints() {
    assert!(SAMPLES.len() >= 5);
    for i in 0..SAMPLES.len() {
        assert_clean(&sample(i));
    }
}

#[test]
fn folder_has_intended_shape() {
    let ev = evaluate(&sample(0));
    let body = ev.entities[0].as_ref().unwrap();
    assert_eq!(
        body.geom,
        Geom::Rect { x: 2.0, y: 6.0, w: 20.0, h: 15.0, r: 2.0 }
    );
    // タブの左足は角丸の終わり（x = 2 + 2）、本体の上辺上
    let tab = ev.entities[2].as_ref().unwrap();
    let Geom::Polyline { pts, .. } = &tab.geom else { panic!() };
    assert_eq!(pts[0], p(4.0, 6.0));
    assert_eq!(pts[3], p(11.0, 6.0));
    // 作図補助線は書き出さない
    let svg = to_svg(&ev, "");
    assert_eq!(svg.matches("<line").count(), 0);
}

#[test]
fn magnifier_handle_is_45_degrees_and_follows_lens() {
    let mut r = sample(1);
    for lens in [4.0, 5.5, 8.0] {
        for pad in [1.0, 3.0, 4.5] {
            set_param(&mut r, "lens_r", lens);
            set_param(&mut r, "padding", pad);
            assert_clean(&r);
            let ev = evaluate(&r);
            let lens_g = ev.entities[1].as_ref().unwrap().geom.clone();
            let Geom::Circle { c, r: rr } = lens_g else { panic!() };
            assert!((c.x - (pad + lens)).abs() < 1e-9 && (rr - lens).abs() < 1e-9);
        }
    }
}

#[test]
fn gear_rotate_array_follows_teeth_param() {
    let mut r = sample(2);
    for teeth in [5.0, 8.0, 12.0] {
        set_param(&mut r, "teeth", teeth);
        assert_clean(&r);
        let ev = evaluate(&r);
        let tooth_items = ev.scene.iter().filter(|s| s.entity == 2).count();
        assert_eq!(tooth_items, teeth as usize);
        let svg = to_svg(&ev, "");
        assert_eq!(svg.matches("transform=\"matrix(").count(), teeth as usize - 1);
    }
}

#[test]
fn parameter_changes_keep_everything_consistent() {
    let mut r = sample(0);
    for (pad, sw, rad, tw) in [(0.0, 1.0, 0.0, 4.0), (3.0, 2.5, 4.0, 10.0), (5.0, 3.5, 5.0, 12.0)] {
        set_param(&mut r, "padding", pad);
        set_param(&mut r, "stroke_width", sw);
        set_param(&mut r, "radius", rad);
        set_param(&mut r, "tab_w", tw);
        assert_clean(&r);
        let ev = evaluate(&r);
        let Geom::Rect { x, w, .. } = ev.entities[0].as_ref().unwrap().geom else { panic!() };
        assert!((x - pad).abs() < 1e-9 && (x + w - (24.0 - pad)).abs() < 1e-9);
        assert!((ev.entities[0].as_ref().unwrap().style.width - sw).abs() < 1e-9);
    }
}

#[test]
fn save_and_reload_gives_same_shape() {
    for i in 0..SAMPLES.len() {
        let r = sample(i);
        let json = r.to_json_pretty();
        let back = Recipe::from_json_str(&json).unwrap();
        assert_eq!(back, r);
        assert_eq!(evaluate(&back).scene, evaluate(&r).scene);
        let dir = std::env::temp_dir().join(format!("vmon-test-{}-{i}", std::process::id()));
        let path = dir.join("icon.json");
        vmon_core::write_atomic(&path, json.as_bytes()).unwrap();
        let loaded = Recipe::from_json_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(to_svg(&evaluate(&loaded), ""), to_svg(&evaluate(&r), ""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn pasted_chat_answer_generates_shapes() {
    let answer = "はい、どうぞ。\n\n```json\n{\n  \"parameters\": {\"padding\": 2, \"stroke_width\": 2},\n  \"style\": {\"stroke\": \"currentColor\", \"stroke_width\": \"$stroke_width\"},\n  \"entities\": [\n    {\"id\": \"c\", \"type\": \"circle\", \"cx\": 12, \"cy\": 12, \"r\": \"12 - $padding\"}\n  ]\n}\n```\n角を丸めたい場合は…";
    let r = Recipe::from_ai_text(answer).unwrap();
    let ev = evaluate(&r);
    assert_eq!(ev.scene.len(), 1);
    assert_eq!(ev.scene[0].geom, Geom::Circle { c: p(12.0, 12.0), r: 10.0 });
}

#[test]
fn svg_is_well_formed() {
    for i in 0..SAMPLES.len() {
        let svg = to_svg(&evaluate(&sample(i)), SAMPLES[i].0);
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains("viewBox=\"0 0 24 24\""));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
        // 開始タグと終了タグの対応（自己終了タグ以外は svg と title だけ）
        let opens = svg.matches('<').count();
        let self_closing = svg.matches("/>").count();
        let closes = svg.matches("</").count();
        assert_eq!(opens - closes - self_closing, closes, "{svg}");
    }
}

#[test]
fn png_export_has_pixels() {
    let ev = evaluate(&sample(1));
    let opts = RenderOptions::from_eval(&ev, [17, 24, 39, 255]);
    let bytes = png_bytes(&ev, 64, &opts).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let pm = render_icon(&ev, 64, &opts).unwrap();
    let opaque = pm.data().chunks(4).filter(|px| px[3] > 0).count();
    assert!(opaque > 200, "{opaque}");
}

#[test]
fn unknown_constraint_is_reported_not_ignored() {
    let mut r = sample(0);
    r.constraints.push(Constraint {
        kind: "curvature_continuity".into(),
        a: Some("tab".into()),
        enabled: true,
        ..Constraint::default()
    });
    r.constraints.push(Constraint {
        kind: "coincident".into(),
        a: Some("nothing.p1".into()),
        b: Some("tab.p0".into()),
        enabled: true,
        ..Constraint::default()
    });
    let ev = evaluate(&r);
    let n = ev.constraints.len();
    assert!(matches!(ev.constraints[n - 2].state, ConstraintState::Unevaluated(_)));
    assert!(matches!(ev.constraints[n - 1].state, ConstraintState::Unevaluated(_)));
}

#[test]
fn expression_errors_and_cycles_are_diagnosed() {
    let mut r = Recipe::default();
    r.parameters.0[0].value = Num::Expr("$padding * 2".into());
    r.parameters.0[1].value = Num::Expr("$stroke_width + 1".into());
    let mut a = Entity::new_default("circle", "a".into());
    a.r = Some(Num::Expr("@b.r".into()));
    let mut b = Entity::new_default("circle", "b".into());
    b.r = Some(Num::Expr("@a.r".into()));
    let mut c = Entity::new_default("circle", "c".into());
    c.cx = Some(Num::Expr("12 +".into()));
    let bez = Entity { id: "z".into(), kind: "bezier".into(), ..Entity::default() };
    r.entities = vec![a, b, c, bez];
    let ev = evaluate(&r);
    assert!(ev.error_count() >= 5, "{:?}", ev.diagnostics);
    assert!(ev.diagnostics.iter().any(|d| d.message.contains("循環")));
    assert!(ev.diagnostics.iter().any(|d| d.message.contains("bezier")));
    assert!(ev.scene.is_empty());
}

#[test]
fn drag_does_not_overwrite_expressions() {
    let mut r = sample(1);
    let ev = evaluate(&r);
    let hs = handles(&r, &ev, 2); // handle line
    let p1 = hs.iter().find(|h| h.name == "p1").unwrap();
    assert!(p1.fully_locked());
    let before = r.clone();
    let res = drag_handle(&mut r, &ev, p1, p(5.0, 5.0), Some(0.5));
    assert_eq!(res.blocked, ["x1", "y1"]);
    assert!(res.changed.is_empty());
    assert_eq!(r, before);
    // 明示的に数値へ固定すると動かせる
    assert!(freeze_field(&mut r, &ev, 2, "x2"));
    assert_eq!(r.entities[2].x2, Some(Num::Lit(21.0)));
    let ev = evaluate(&r);
    let p2 = handles(&r, &ev, 2).into_iter().find(|h| h.name == "p2").unwrap();
    let res = drag_handle(&mut r, &ev, &p2, p(19.8, 19.2), Some(0.5));
    assert_eq!(res.changed, ["x2"]);
    assert_eq!(res.blocked, ["y2"]);
    assert_eq!(r.entities[2].x2, Some(Num::Lit(20.0)));
}

#[test]
fn drag_with_snap_and_move() {
    let mut r = Recipe::default();
    r.entities.push(Entity::new_default("rect", "box".into()));
    let ev = evaluate(&r);
    let res = move_entity(&mut r, &ev, 0, p(1.3, -0.2), Some(0.5));
    assert_eq!(res.changed, ["x", "y"]);
    assert_eq!(r.entities[0].x, Some(Num::Lit(7.5)));
    assert_eq!(r.entities[0].y, Some(Num::Lit(6.0)));
    let ev = evaluate(&r);
    let br = handles(&r, &ev, 0).into_iter().find(|h| h.name == "br").unwrap();
    drag_handle(&mut r, &ev, &br, p(20.1, 16.4), Some(0.5));
    assert_eq!(r.entities[0].w, Some(Num::Lit(12.5)));
    assert_eq!(r.entities[0].h, Some(Num::Lit(10.5)));
    assert_eq!(hit_test(&evaluate(&r), p(7.5, 10.0), 0.3, false), Some(0));
    assert_eq!(hit_test(&evaluate(&r), p(1.0, 1.0), 0.3, false), None);
}

#[test]
fn solver_satisfies_simple_constraints_minimally() {
    let mut r = Recipe::default();
    let mut l = Entity::new_default("line", "l".into());
    l.x1 = Some(Num::Lit(4.0));
    l.y1 = Some(Num::Lit(10.0));
    l.x2 = Some(Num::Lit(20.0));
    l.y2 = Some(Num::Lit(13.0));
    let mut c = Entity::new_default("circle", "c".into());
    c.cx = Some(Num::Expr("$cx".into()));
    c.cy = Some(Num::Expr("$cy".into()));
    c.r = Some(Num::Lit(3.0));
    c.lock = vec!["r".into()];
    r.entities = vec![l, c];
    r.constraints = vec![
        Constraint { kind: "horizontal".into(), a: Some("l".into()), enabled: true, ..Default::default() },
        Constraint { kind: "tangent".into(), a: Some("l".into()), b: Some("c".into()), enabled: true, ..Default::default() },
    ];
    let ev = evaluate(&r);
    assert!(ev.constraints.iter().all(|c| c.state == ConstraintState::Violated));
    // x 座標はほとんど動かない（減衰付きガウス・ニュートンは「なるべく動かさない」解に寄る）
    let rep = solve(&mut r, &[]);
    assert!(rep.solved, "{rep:?}");
    assert_clean(&r);
    let lit = |n: &Option<Num>| match n {
        Some(Num::Lit(v)) => *v,
        _ => f64::NAN,
    };
    assert!((lit(&r.entities[0].x1) - 4.0).abs() < 0.5);
    assert!((lit(&r.entities[0].x2) - 20.0).abs() < 0.5);
    // 円の上側（y = 9）か下側（y = 15）に接する
    let y = lit(&r.entities[0].y1);
    // 解いたあと切りのよい値にそろえるので、ちょうど 9 か 15 になる
    assert!(y == 9.0 || y == 15.0, "{y}");
}

/// 解いた値は、拘束を満たす範囲で切りのよい刻みにそろう（3.7293 のような値を残さない）。
/// 一緒に動く値（線の両端）は、1 つを決めてから残りで満たし直す。
#[test]
fn solver_prefers_round_values() {
    let mut r = Recipe::default();
    let mut a = Entity::new_default("line", "a".into());
    (a.x1, a.y1, a.x2, a.y2) = (Some(Num::Lit(2.0)), Some(Num::Lit(4.0)), Some(Num::Lit(12.0)), Some(Num::Lit(4.0)));
    a.lock = vec!["x1".into(), "y1".into(), "x2".into(), "y2".into()];
    let mut b = Entity::new_default("line", "b".into());
    (b.x1, b.y1, b.x2, b.y2) = (Some(Num::Lit(3.0)), Some(Num::Lit(10.0)), Some(Num::Lit(10.3)), Some(Num::Lit(13.3)));
    r.entities = vec![a, b];
    r.constraints = vec![
        Constraint { kind: "horizontal".into(), a: Some("b".into()), enabled: true, ..Default::default() },
        Constraint { kind: "equal".into(), a: Some("a".into()), b: Some("b".into()), enabled: true, ..Default::default() },
    ];
    let rep = solve(&mut r, &[]);
    assert!(rep.solved, "{rep:?}");
    assert_clean(&r);
    let b = &r.entities[1];
    let vals: Vec<f64> = [&b.x1, &b.y1, &b.x2, &b.y2]
        .iter()
        .map(|n| match n {
            Some(Num::Lit(v)) => *v,
            _ => f64::NAN,
        })
        .collect();
    // どれも 0.25 刻み以上にそろう
    for v in &vals {
        assert!(((v * 4.0).round() - v * 4.0).abs() < 1e-9, "{vals:?}");
    }
    assert!((vals[1] - vals[3]).abs() < 1e-9 && ((vals[2] - vals[0]).abs() - 10.0).abs() < 1e-9, "{vals:?}");
}

#[test]
fn solver_reverts_when_impossible() {
    let mut r = sample(1);
    // 柄の先を式から外して動かし、角度の拘束と矛盾させる（柄の根元は式なので動かせない）
    r.entities[2].x2 = Some(Num::Lit(22.0));
    r.entities[2].y2 = Some(Num::Lit(16.0));
    r.entities[2].lock = vec!["x2".into(), "y2".into()];
    let before = r.clone();
    let rep = solve(&mut r, &[]);
    assert!(!rep.solved);
    assert_eq!(r, before);
    let ev = evaluate(&r);
    assert!(ev.constraints.iter().any(|c| c.state == ConstraintState::Violated));
}

#[test]
fn rename_updates_all_references() {
    let mut r = sample(1);
    assert_eq!(r.reference_count("lens"), 6); // 式 4 + 拘束 2
    let n = r.rename_entity("lens", "glass").unwrap();
    assert_eq!(n, 6);
    assert_clean(&r);
    assert!(r.to_json_pretty().contains("@glass.cx"));
    assert!(!r.to_json_pretty().contains("lens\""));
    // 既存の id には変えない
    assert_eq!(r.rename_entity("glass", "handle"), None);
    let mut g = sample(2);
    g.rename_entity("tooth", "cog").unwrap();
    assert_eq!(g.modifiers[0].entities, ["cog"]);
    assert_clean(&g);
}

#[test]
fn shift_drag_adjusts_parameters_and_keeps_relations() {
    use vmon_core::edit::{drag_params, param_dependencies};
    let start = sample(0); // フォルダ
    // タブの右上の点は radius / tab_w / tab_h / padding に依存する
    let deps = param_dependencies(&start, 2, &["points.2.x".into(), "points.2.y".into()]);
    for d in ["padding", "radius", "tab_w", "tab_h"] {
        assert!(deps.contains(&d.to_string()), "{deps:?}");
    }
    // 本体の右下（w, h）を外側へ引くと padding が小さくなる
    let mut r = start.clone();
    let changed = drag_params(&mut r, &start, 0, "br", p(23.0, 22.0)).unwrap();
    assert!(changed.iter().any(|(n, _)| n == "padding"), "{changed:?}");
    let pad = r.parameters.get("padding").unwrap().value.clone();
    assert!(matches!(pad, Num::Lit(v) if v < 2.0), "{pad:?}");
    // 式は残り、拘束は満たしたまま
    assert!(r.entities[0].w.as_ref().unwrap().is_expr());
    assert_clean(&r);
    // 依存のない点はエラー
    let mut m = sample(1);
    let base = m.clone();
    assert!(drag_params(&mut m, &base, 0, "p1", p(1.0, 1.0)).is_err());
}

#[test]
fn create_and_duplicate() {
    use vmon_core::edit::{duplicate_entity, entity_from_drag};
    let mut r = Recipe::default();
    let e = entity_from_drag("rect", "box1".into(), p(10.0, 4.0), p(4.0, 12.0)).unwrap();
    assert_eq!((e.x.clone(), e.w.clone()), (Some(Num::Lit(4.0)), Some(Num::Lit(6.0))));
    r.entities.push(e);
    assert!(entity_from_drag("circle", "c".into(), p(1.0, 1.0), p(1.1, 1.0)).is_none());
    let i = duplicate_entity(&mut r, 0, 1.0);
    assert_eq!(r.entities[i].id, "box_1");
    assert_eq!(r.entities[i].x, Some(Num::Lit(5.0)));
    assert_clean(&r);
    // 式の位置は複製しても式のまま
    let mut g = sample(2);
    let j = duplicate_entity(&mut g, 2, 1.0);
    assert!(g.entities[j].x.as_ref().unwrap().is_expr());
}

#[test]
fn house_mirror_follows_parameters() {
    let mut r = vmon_core::samples::SAMPLES.iter().find(|s| s.0.starts_with("家")).map(|s| Recipe::from_json_str(s.1).unwrap()).unwrap();
    let ev = evaluate(&r);
    assert_eq!(ev.scene.iter().filter(|s| s.copy).count(), 2, "屋根と壁のミラー");
    assert_clean(&r);
    for v in [0.0, 4.0, 6.0] {
        r.parameters.get_mut("inset").unwrap().value = Num::Lit(v);
        assert_clean(&r);
    }
}

/// このアプリの知らない項目（新しい版が足したものなど）は、読んで保存してもそのまま残る。
#[test]
fn unknown_fields_survive_round_trip() {
    let text = r#"{
      "format": "vector-mon/recipe", "version": 1,
      "future_top": { "a": 1 },
      "entities": [ { "id": "l", "type": "line", "x1": 0, "y1": 0, "x2": 10, "y2": 10, "future_field": [1, 2] } ],
      "constraints": [ { "type": "horizontal", "a": "l", "future_c": true } ]
    }"#;
    let r = Recipe::from_json_str(text).unwrap();
    assert_eq!(r.unknown_fields(), vec!["future_top".to_string(), "l.future_field".into(), "拘束 1.future_c".into()]);
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back, r);
    let json = r.to_json_pretty();
    assert!(json.contains("\"future_field\"") && json.contains("\"future_top\"") && json.contains("\"future_c\""), "{json}");
    // 知らない項目のないレシピ（サンプル）は何も足さない
    assert!(sample(0).unknown_fields().is_empty());
    // セットも同じ
    let set = vmon_core::set::IconSet::from_json_str(r#"{ "format": "vector-mon/set", "version": 1, "future_set": "x" }"#).unwrap();
    assert!(set.to_json_pretty().contains("\"future_set\""));
}

#[test]
fn param_affects_finds_direct_indirect_style_and_modifier_users() {
    use vmon_core::edit::param_affects;
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": {
               "pad": { "value": 2 }, "inner": { "value": "$pad + 2" }, "sw": { "value": 2 },
               "n": { "value": 6, "min": 3, "max": 12, "step": 1 }, "unused": { "value": 5 },
               "cap": { "value": 30 }
             },
             "style": { "stroke": "currentColor", "fill": "none", "stroke_width": "$sw" },
             "entities": [
               { "id": "a", "type": "rect", "x": "$pad", "y": "$pad", "w": 10, "h": 10 },
               { "id": "b", "type": "circle", "cx": "@a.right + $inner", "cy": 12, "r": "min(2, $cap)" },
               { "id": "c", "type": "line", "x1": 2, "y1": 20, "x2": 6, "y2": 20 },
               { "id": "t", "type": "rect", "x": 11, "y": 1, "w": 2, "h": 3, "style": { "fill": "currentColor", "stroke": "none" } }
             ],
             "modifiers": [{ "type": "rotate_array", "entities": ["t"], "count": "$n", "cx": 12, "cy": 12 }] }"#,
    )
    .unwrap();
    let ev = vmon_core::evaluate(&r);
    let names = |v: Vec<usize>| v.into_iter().map(|i| r.entities[i].id.clone()).collect::<Vec<_>>();
    assert_eq!(names(param_affects(&r, &ev, "pad")), ["a", "b"], "b は @a と $inner を通して");
    assert_eq!(names(param_affects(&r, &ev, "inner")), ["b"], "式のパラメータも");
    assert_eq!(names(param_affects(&r, &ev, "sw")), ["a", "b", "c"], "style の線幅（塗りだけの t は変わらない）");
    assert_eq!(names(param_affects(&r, &ev, "n")), ["t"], "モディファイアの個数");
    assert!(param_affects(&r, &ev, "unused").is_empty());
    assert!(param_affects(&r, &ev, "cap").is_empty(), "min で今は効いていない");
    assert!(param_affects(&r, &ev, "nope").is_empty());
}

#[test]
fn list_linear_array_follows_rows_and_gap() {
    let i = SAMPLES.iter().position(|(n, _)| n.contains("線形配列")).unwrap();
    let mut r = sample(i);
    for (rows, gap) in [(3.0, 6.0), (2.0, 4.0), (4.0, 6.0), (4.0, 4.0)] {
        set_param(&mut r, "rows", rows);
        set_param(&mut r, "gap", gap);
        assert_clean(&r);
        let ev = evaluate(&r);
        let row = r.entity_index("row").unwrap();
        // 各行の線の y（複製は平行移動）。真ん中に揃い、gap ずつ空く
        let mut ys: Vec<f64> = ev
            .scene
            .iter()
            .filter(|s| s.entity == row)
            .map(|s| {
                let Geom::Line { a, .. } = s.geom else { panic!() };
                s.transform.apply(a).y
            })
            .collect();
        ys.sort_by(f64::total_cmp);
        assert_eq!(ys.len(), rows as usize);
        assert!(((ys[0] + ys[ys.len() - 1]) / 2.0 - 12.0).abs() < 1e-9);
        assert!(ys.windows(2).all(|w| (w[1] - w[0] - gap).abs() < 1e-9));
        // SVG は平行移動の形で書き、輪郭は行ごとの点と線（2 × rows 個の形）
        let svg = to_svg(&ev, "");
        assert_eq!(svg.matches("transform=\"translate(").count(), 2 * (rows as usize - 1));
        assert!(!svg.contains("matrix("));
        let o = vmon_core::outline::outline(&ev, vmon_core::outline::DEFAULT_TOL);
        assert_eq!(o.shapes.iter().map(|s| s.len()).sum::<usize>(), 2 * rows as usize);
    }
}

#[test]
fn linear_array_copies_are_snap_targets_and_follow_renames() {
    let i = SAMPLES.iter().position(|(n, _)| n.contains("線形配列")).unwrap();
    let mut r = sample(i);
    let ev = evaluate(&r);
    let targets = vmon_core::edit::snap_targets(&r, &ev, None, false);
    // 3 行目の線の始点（複製）にも吸着できる
    assert!(targets.iter().any(|t| (t.pos.x - 9.0).abs() < 1e-9 && (t.pos.y - 18.0).abs() < 1e-9 && t.label.contains("複製")));
    // パラメータの名前を変えると dx・dy・count の式も書き換わる
    r.rename_param("gap", "spacing").unwrap();
    r.rename_param("rows", "n").unwrap();
    assert_eq!(r.modifiers[0].dy, Some(Num::Expr("$spacing".into())));
    assert_eq!(r.modifiers[0].count, Some(Num::Expr("$n".into())));
    assert_clean(&r);
}

#[test]
fn linear_array_warns_when_copies_overlap() {
    let r = Recipe::from_json_str(
        r#"{ "canvas": { "width": 24, "height": 24 },
             "entities": [{ "id": "a", "type": "circle", "cx": 4, "cy": 12, "r": 2 }],
             "modifiers": [{ "type": "linear_array", "entities": ["a"], "count": 3 },
                           { "type": "linear_array", "entities": ["a"], "count": 2, "dx": "6", "dy": 1 }] }"#,
    )
    .unwrap();
    let ev = evaluate(&r);
    let warn: Vec<_> = ev.diagnostics.iter().filter(|d| d.level == Level::Warning).collect();
    assert_eq!(warn.len(), 1, "{warn:?}");
    assert!(warn[0].place == "modifiers[0]" && warn[0].message.contains("重なります"));
    // 後の配列は前の複製も対象にする: 3 × 2 = 6 個。2 つ目の複製は (6, 1) ずれる
    assert_eq!(ev.scene.len(), 6);
    let moved = ev.scene.iter().filter(|s| (s.transform.0[4] - 6.0).abs() < 1e-9 && (s.transform.0[5] - 1.0).abs() < 1e-9).count();
    assert_eq!(moved, 3);
}

#[test]
fn deep_references_and_huge_widths_are_errors_not_crashes() {
    let chain = |n: usize| {
        let ps: Vec<String> = (0..n).map(|i| if i + 1 < n { format!(r#""p{i}": "$p{}""#, i + 1) } else { format!(r#""p{i}": 5"#) }).collect();
        let es: Vec<String> = (0..n)
            .map(|i| if i + 1 < n { format!(r#"{{ "id": "c{i}", "type": "circle", "cx": 12, "cy": 12, "r": "@c{}.r" }}"#, i + 1) } else { format!(r#"{{ "id": "c{i}", "type": "circle", "cx": 12, "cy": 12, "r": 5 }}"#) })
            .collect();
        vmon_core::recipe::Recipe::from_json_str(&format!(
            r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }}, "parameters": {{ {} }}, "entities": [{}] }}"#,
            ps.join(","),
            es.join(",")
        ))
        .unwrap()
    };
    assert_eq!(vmon_core::evaluate(&chain(60)).error_count(), 0);
    let ev = vmon_core::evaluate(&chain(3000));
    assert!(ev.diagnostics.iter().any(|d| d.message.contains("参照が深すぎます")));
    let mut r = chain(2);
    r.style.stroke_width = Some(vmon_core::recipe::Num::lit(1e5));
    assert!(vmon_core::evaluate(&r).diagnostics.iter().any(|d| d.message.contains("stroke_width は")));
    // 引き算のすき間も同じ
    let mut r = chain(2);
    r.modifiers = vec![serde_json::from_str(r#"{ "type": "subtract", "entities": ["c0"], "cutters": ["c1"], "gap": 1e5 }"#).unwrap()];
    assert!(vmon_core::evaluate(&r).diagnostics.iter().any(|d| d.message.contains("gap は")));
}

#[test]
fn removing_shapes_cleans_up_modifiers() {
    let base = vmon_core::recipe::Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "entities": [
               { "id": "a", "type": "circle", "cx": 8, "cy": 8, "r": 3 },
               { "id": "b", "type": "circle", "cx": "@a.cx", "cy": 16, "r": 3 },
               { "id": "c", "type": "circle", "cx": 16, "cy": 8, "r": 3 }],
             "modifiers": [
               { "type": "mirror", "entities": ["a", "b"] },
               { "type": "subtract", "cutters": ["c"], "gap": 1 }] }"#,
    )
    .unwrap();
    let after = |sel: &[usize]| {
        let mut r = base.clone();
        let gone = r.remove_entities(sel);
        let kinds: Vec<String> = r.modifiers.iter().map(|m| format!("{}{:?}", m.kind, m.entities)).collect();
        (kinds.join(" "), gone.modifiers, gone.broken_refs, vmon_core::evaluate(&r).error_count())
    };
    // 対象の一部を消したら、その id だけ外す
    assert_eq!(after(&[1]), (r#"mirror["a"] subtract[]"#.into(), 0, 0, 0));
    // 型を消したら、切り抜きも消す
    assert_eq!(after(&[2]), (r#"mirror["a", "b"]"#.into(), 1, 0, 0));
    // 対象を全部消したら、省略した対象（型より前の全部）も同じ。残った型の図形は普通に描かれる
    assert_eq!(after(&[0, 1]), (String::new(), 2, 0, 0));
    assert_eq!(after(&[2, 1, 0]), (String::new(), 2, 0, 0));
    // 残った式からの参照は、今までどおりエラーで知らせる
    let (m, n, refs, errors) = after(&[0]);
    assert_eq!((m.as_str(), n, refs, errors > 0), (r#"mirror["b"] subtract[]"#, 0, 1, true));
    // 同じ id の図形が残るなら、モディファイアはそのまま
    let mut r = base.clone();
    r.entities.push(r.entities[2].clone());
    assert_eq!(r.remove_entities(&[3]).modifiers, 0);
}

#[test]
fn huge_numbers_are_errors_and_do_not_hang() {
    let eval = |canvas: &str, e: &str, m: &str| {
        let r = vmon_core::recipe::Recipe::from_json_str(&format!(
            r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": {canvas}, "height": 24 }}, "style": {{ "stroke": "currentColor", "stroke_width": 2 }}, "entities": [{e}], "modifiers": [{m}] }}"#
        ))
        .unwrap();
        vmon_core::evaluate(&r)
    };
    for kind in [r#""type": "arc", "r": 5"#, r#""type": "ellipse", "rx": 5, "ry": 3"#] {
        for (s, e) in [("1e15", "90"), ("0", "-1e300")] {
            let ev = eval("24", &format!(r#"{{ "id": "a", {kind}, "cx": 12, "cy": 12, "start": {s}, "end": {e} }}"#), "");
            assert!(ev.diagnostics.iter().any(|d| d.message.contains("値が大きすぎます")), "{kind}");
        }
    }
    let circle = r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": "$width / 2 - 2" }"#;
    assert!(eval("1e15", circle, "").error_count() > 0);
    assert!(eval("24", circle, r#"{ "type": "linear_array", "entities": ["a"], "count": 4, "dx": 1e300 }"#).error_count() > 0);
    // 普通の範囲の大きい角度は、今までどおり
    let ev = eval("24", r#"{ "id": "a", "type": "arc", "r": 5, "cx": 12, "cy": 12, "start": 3690, "end": 90 }"#, "");
    assert_eq!(ev.error_count(), 0);
}

#[test]
fn point_on_a_rect_side_says_what_can_be_used() {
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "entities": [
            { "id": "body", "type": "rect", "x": 4, "y": 4, "w": 16, "h": 16 },
            { "id": "l", "type": "line", "x1": 4, "y1": 9, "x2": 20, "y2": 9 }],
            "constraints": [{ "type": "point_on", "a": "l.p1", "b": "body.s3" }, { "type": "point_on", "a": "l.p1", "b": "nai" }] }"#,
    )
    .unwrap();
    let ev = evaluate(&r);
    let m: Vec<String> = ev.constraints.iter().map(|c| format!("{c:?}")).collect();
    assert!(m[0].contains("body.s3") && m[0].contains("line") && m[0].contains("円・円弧だけ"), "{m:?}");
    assert!(!m[1].contains("円・円弧だけ") && m[1].contains("nai"), "{m:?}");
}
