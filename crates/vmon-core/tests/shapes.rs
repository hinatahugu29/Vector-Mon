//! 図形の一般化（楕円・正多角形・星・閉じた円弧・角丸・トリム）と、パラメータの簡便化。
use vmon_core::edit::{create_missing_param, promote_to_param};
use vmon_core::eval::{Level, evaluate};
use vmon_core::geom::{Geom, p};
use vmon_core::outline::outline;
use vmon_core::recipe::{Entity, Modifier, Num, Recipe, replace_param_ref};
use vmon_core::render::geom_path;
use vmon_core::svg::to_svg;

fn recipe(entities: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }},
             "parameters": {{ "r": 6, "r2": 3 }},
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2 }},
             "entities": [{entities}] }}"#
    ))
    .unwrap()
}

fn errors(r: &Recipe) -> Vec<String> {
    evaluate(r).diagnostics.iter().filter(|d| d.level == Level::Error).map(|d| format!("{}: {}", d.place, d.message)).collect()
}

fn geom(r: &Recipe, i: usize) -> Geom {
    evaluate(r).entities[i].clone().unwrap().geom
}

#[test]
fn ellipse_draws_and_exports() {
    let r = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": 8, "ry": 4 }"#);
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let g = geom(&r, 0);
    assert!(g.is_closed() && g.contains(p(19.0, 12.0)) && !g.contains(p(12.0, 17.0)));
    assert!(to_svg(&evaluate(&r), "").contains(r#"<ellipse cx="12" cy="12" rx="8" ry="4""#));
    assert!(geom_path(&g).is_some());
    let mut bad = r.clone();
    bad.entities[0].rx = Some(Num::lit(-1.0));
    assert!(errors(&bad).iter().any(|e| e.contains("rx")));
}

#[test]
fn semicircle_and_pie_are_closed_arcs() {
    let r = recipe(
        r#"{ "id": "half", "type": "arc", "cx": 12, "cy": 12, "r": 8, "start": 180, "end": 360, "close": "chord" },
           { "id": "pie", "type": "arc", "cx": 12, "cy": 12, "r": 8, "start": -90, "end": 0, "close": "pie" },
           { "id": "open", "type": "arc", "cx": 12, "cy": 12, "r": 8, "start": 0, "end": 90 }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let half = geom(&r, 0);
    // 上半分（y 下向きで 180→360 は上側）が内側、下側は外
    assert!(half.is_closed() && half.contains(p(12.0, 8.0)) && !half.contains(p(12.0, 15.0)));
    // 代表点は元の円弧のまま（参照・拘束はそのまま使える）
    assert!(half.point("start").unwrap().dist(p(4.0, 12.0)) < 1e-9);
    let pie = geom(&r, 1);
    assert!(pie.contains(p(15.0, 9.0)) && !pie.contains(p(9.0, 9.0)));
    assert!(!geom(&r, 2).is_closed());
    let svg = to_svg(&evaluate(&r), "");
    assert!(svg.contains("A8 8 0 0 1 20 12 Z"), "{svg}");
    let mut bad = r.clone();
    bad.entities[0].close = Some("round".into());
    assert!(errors(&bad).iter().any(|e| e.contains("close")));
}

#[test]
fn full_circle_chord_exports_as_two_arcs() {
    let r = recipe(r#"{ "id": "a", "type": "arc", "cx": 12, "cy": 12, "r": 8, "start": 0, "end": 360, "close": "chord" }"#);
    let svg = to_svg(&evaluate(&r), "");
    assert_eq!(svg.matches(" A8 8").count(), 2, "{svg}");
}

#[test]
fn polygon_and_star() {
    let r = recipe(
        r#"{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": 8, "sides": 6 },
           { "id": "star", "type": "polygon", "cx": 12, "cy": 12, "r": 9, "sides": 5, "inner": 4 }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let Geom::Polyline { pts, closed } = geom(&r, 0) else { panic!() };
    assert!(closed && pts.len() == 6);
    // 既定の向きは最初の頂点が真上
    assert!(pts[0].dist(p(12.0, 4.0)) < 1e-9);
    let Geom::Polyline { pts, .. } = geom(&r, 1) else { panic!() };
    assert_eq!(pts.len(), 10);
    assert!((pts[1].dist(p(12.0, 12.0)) - 4.0).abs() < 1e-9);
    // 頂点は p0, p1, … で参照できる
    assert!(geom(&r, 1).point("p2").is_some());
    let mut bad = r.clone();
    bad.entities[0].sides = Some(Num::lit(2.0));
    assert!(errors(&bad).iter().any(|e| e.contains("sides")));
    // 輪郭にもできる
    assert!(outline(&evaluate(&r), 0.05).contour_count() >= 1);
}

#[test]
fn rounded_corners_are_tangent_arcs() {
    let r = recipe(
        r#"{ "id": "tri", "type": "polygon", "cx": 12, "cy": 12, "r": 9, "sides": 3, "round": 2 },
           { "id": "pl", "type": "polyline", "points": [[4, 18], [12, 6], [20, 18]], "round": 3 }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    for i in 0..2 {
        let g = geom(&r, i);
        let Geom::Path { segs, .. } = &g else { panic!("{g:?}") };
        assert!(segs.iter().any(|s| matches!(s, vmon_core::geom::Seg::Arc { .. })));
        // 角は丸めた分だけ内側（尖った頂点から離れる）
        let corner = if i == 0 { p(12.0, 3.0) } else { p(12.0, 6.0) };
        let near = g.flatten(0.01).iter().flat_map(|(v, _)| v.clone()).map(|q| q.dist(corner)).fold(f64::INFINITY, f64::min);
        assert!(near > 0.3, "{near}");
    }
    // 開いた折れ線の両端はそのまま
    let Geom::Path { start, segs, .. } = geom(&r, 1) else { panic!() };
    assert_eq!(start, p(4.0, 18.0));
    assert_eq!(segs.last().unwrap().end(), p(20.0, 18.0));
    assert!(to_svg(&evaluate(&r), "").contains(" A"));
    // 辺より大きい半径は辺の半分で止まる（壊れない）
    let mut big = r.clone();
    big.entities[1].round = Some(Num::lit(100.0));
    assert!(errors(&big).is_empty());
}

#[test]
fn trim_line_polyline_and_arc() {
    let r = recipe(
        r#"{ "id": "l", "type": "line", "x1": 0, "y1": 12, "x2": 20, "y2": 12, "trim_start": 0.25, "trim_end": 0.75 },
           { "id": "pl", "type": "polyline", "points": [[0, 0], [10, 0], [10, 10]], "trim_end": 0.75 },
           { "id": "a", "type": "arc", "cx": 12, "cy": 12, "r": 8, "start": 0, "end": 180, "trim_end": 0.5 }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let Geom::Path { start, segs, .. } = geom(&r, 0) else { panic!() };
    assert_eq!(start, p(5.0, 12.0));
    assert_eq!(segs[0].end(), p(15.0, 12.0));
    // 元の図形の代表点は変わらない
    assert_eq!(geom(&r, 0).point("p2"), Some(p(20.0, 12.0)));
    let Geom::Path { segs, .. } = geom(&r, 1) else { panic!() };
    assert!(segs.last().unwrap().end().dist(p(10.0, 5.0)) < 1e-9);
    let Geom::Path { segs, .. } = geom(&r, 2) else { panic!() };
    assert!(segs[0].end().dist(p(12.0, 20.0)) < 1e-9);
    // 範囲外・逆順はエラー
    let mut bad = r.clone();
    bad.entities[0].trim_start = Some(Num::lit(0.9));
    assert!(errors(&bad).iter().any(|e| e.contains("trim_start")));
    // 式でも書ける
    let mut ex = r.clone();
    ex.entities[0].trim_end = Some(Num::Expr("$r2 / 4".into()));
    assert!(errors(&ex).is_empty(), "{:?}", errors(&ex));
}

#[test]
fn optional_fields_round_trip_and_are_edited_by_key() {
    let r = recipe(r#"{ "id": "s", "type": "polygon", "cx": 12, "cy": 12, "r": 9, "sides": 5, "inner": "$r2" }"#);
    let e = &r.entities[0];
    assert!(e.field_keys().contains(&"inner".to_string()));
    assert!(!e.field_keys().contains(&"round".to_string()));
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back, r);
    let mut e2 = e.clone();
    e2.clear_optional("inner");
    assert!(e2.inner.is_none());
    for preset in ["semicircle", "pie", "triangle", "star"] {
        let mut r2 = recipe("");
        r2.entities.push(Entity::new_preset(preset, "x".into()).unwrap());
        assert!(errors(&r2).is_empty(), "{preset}: {:?}", errors(&r2));
        assert!(geom(&r2, 0).is_closed(), "{preset}");
    }
}

#[test]
fn promote_and_create_parameters() {
    let mut r = recipe(r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 5 }"#);
    let name = promote_to_param(&mut r, 0, "r", 0.5).unwrap();
    assert_eq!(name, "dot_r");
    assert_eq!(r.entities[0].r, Some(Num::Expr("$dot_r".into())));
    let p = r.parameters.get("dot_r").unwrap();
    assert_eq!((p.value.clone(), p.min, p.step), (Num::lit(5.0), Some(0.0), Some(0.5)));
    assert!(errors(&r).is_empty());
    // 2 回目は別の名前、式の項目は対象外
    r.entities[0].cx = Some(Num::lit(12.0));
    assert_eq!(promote_to_param(&mut r, 0, "cx", 1.0).as_deref(), Some("dot_cx"));
    assert_eq!(promote_to_param(&mut r, 0, "r", 1.0), None);
    // 未定義の $名前 は今の値で作る。既にある名前・式は作らない
    assert_eq!(create_missing_param(&mut r, &Num::Expr("$gap".into()), 2.0, 0.5).as_deref(), Some("gap"));
    assert_eq!(create_missing_param(&mut r, &Num::Expr("$gap".into()), 2.0, 0.5), None);
    assert_eq!(create_missing_param(&mut r, &Num::Expr("$gap + 1".into()), 2.0, 0.5), None);
    assert_eq!(r.parameters.get("gap").unwrap().value, Num::lit(2.0));
}

#[test]
fn rename_param_rewrites_only_whole_names() {
    assert_eq!(replace_param_ref("$r + $r2 - $r*2", "r", "rad"), ("$rad + $r2 - $rad*2".to_string(), 2));
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": "$r" },
           { "id": "b", "type": "circle", "cx": 12, "cy": 12, "r": "$r2 + $r / 2" }"#,
    );
    assert_eq!(r.rename_param("r", "rad"), Some(2));
    assert_eq!(r.entities[1].r, Some(Num::Expr("$r2 + $rad / 2".into())));
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    assert_eq!(r.rename_param("rad", "r2"), None);
    assert_eq!(r.rename_param("rad", "bad-name"), None);
}

#[test]
fn elliptical_arc_from_start_end() {
    // 下半分（0° → 180°、時計回り = 下側）を扇形で
    let r = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": 8, "ry": 4, "start": 0, "end": 180, "close": "pie" }"#);
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let g = geom(&r, 0);
    let Geom::Path { start, segs, closed, base } = &g else { panic!("{g:?}") };
    assert!(*closed);
    assert!(matches!(**base, Geom::Ellipse { .. }), "名前付きの点・ハンドルは元の楕円から");
    assert!(start.dist(p(20.0, 12.0)) < 1e-9);
    // 点は楕円の上、下側（y ≥ 12）。最後は中心へ戻る
    let pts: Vec<_> = segs.iter().map(|s| match s { vmon_core::geom::Seg::Line(q) => *q, other => panic!("{other:?}") }).collect();
    assert!(pts.last().unwrap().dist(p(12.0, 12.0)) < 1e-9);
    for q in &pts[..pts.len() - 1] {
        let v = ((q.x - 12.0) / 8.0).powi(2) + ((q.y - 12.0) / 4.0).powi(2);
        assert!((v - 1.0).abs() < 1e-9 && q.y >= 12.0 - 1e-9, "{q:?}");
    }
    // 90° の向きは真下 (12, 16)
    assert!(pts.iter().any(|q| q.dist(p(12.0, 16.0)) < 1e-9));
    assert!(g.contains(p(12.0, 14.0)) && !g.contains(p(12.0, 10.0)));
    assert!(to_svg(&evaluate(&r), "").contains("<path"));
    // 書いていなければ今までどおりの楕円、開いた線なら閉じない
    let mut open = r.clone();
    open.entities[0].close = None;
    assert!(!geom(&open, 0).is_closed());
    let mut full = r.clone();
    full.entities[0].clear_optional("start");
    full.entities[0].clear_optional("end");
    assert!(matches!(geom(&full, 0), Geom::Ellipse { .. }));
}

/// 楕円の円弧は、開始角・終了角の点をキャンバスで動かせる（点は楕円の上）。
#[test]
fn elliptical_arc_angle_handles() {
    use vmon_core::edit::{drag_handle, handles};
    let mut r = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": 8, "ry": 4, "start": 0, "end": 90 }"#);
    let ev = evaluate(&r);
    let hs = handles(&r, &ev, 0);
    let start = hs.iter().find(|h| h.name == "start").expect("開始角の点");
    let end = hs.iter().find(|h| h.name == "end").expect("終了角の点");
    assert!(start.pos.dist(p(20.0, 12.0)) < 1e-9, "{:?}", start.pos);
    assert!(end.pos.dist(p(12.0, 16.0)) < 1e-9, "{:?}", end.pos);
    // 終了角の点を左（180°の向き）へ動かす → end = 180
    let end = end.clone();
    drag_handle(&mut r, &ev, &end, p(2.0, 12.3), Some(0.5));
    assert_eq!(r.entities[0].end, Some(Num::Lit(180.0)));
    // 書いていない楕円には出さない
    let plain = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": 8, "ry": 4 }"#);
    assert!(!handles(&plain, &evaluate(&plain), 0).iter().any(|h| h.name == "start" || h.name == "end"));
}

#[test]
fn per_corner_rounding() {
    use vmon_core::edit::{HandleKind, drag_handle, handles};
    use vmon_core::geom::Seg;
    // 閉じた正方形。角 0 は丸めず、角 1 は 3、角 2 は既定の round（1）、角 3 は $r2（3）
    let r = recipe(
        r#"{ "id": "sq", "type": "polyline", "points": [[4,4],[20,4],[20,20],[4,20]], "closed": true,
             "round": 1, "rounds": [0, 3] }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let radii = |r: &Recipe| -> Vec<f64> {
        let Geom::Path { segs, .. } = geom(r, 0) else { panic!() };
        segs.iter().filter_map(|s| if let Seg::Arc { r, .. } = s { Some((*r * 1000.0).round() / 1000.0) } else { None }).collect()
    };
    // 角 0 は丸めない → 円弧は 3 つ（角 1 = 3、角 2 = 1、角 3 = 1）
    let mut got = radii(&r);
    got.sort_by(f64::total_cmp);
    assert_eq!(got, [1.0, 1.0, 3.0]);
    let mut r2 = r.clone();
    r2.entities[0].rounds.as_mut().unwrap().push(Num::Expr("$r2".into()));
    r2.entities[0].rounds.as_mut().unwrap().insert(2, Num::lit(2.0));
    let mut got = radii(&r2);
    got.sort_by(f64::total_cmp);
    assert_eq!(got, [2.0, 3.0, 3.0]);
    // 項目として読める（インスペクタ・式）
    assert!(r.entities[0].field_keys().contains(&"rounds.1".to_string()));
    let ev = evaluate(&r);
    assert_eq!(ev.entities[0].as_ref().unwrap().value("rounds.1"), Some(3.0));
    // 角ごとの点を動かすと、その角の値だけ変わる
    let hs = handles(&r, &ev, 0);
    let h1 = hs.iter().find(|h| matches!(h.kind, HandleKind::Round { corner: 1 })).expect("角 1 の点");
    assert!(!hs.iter().any(|h| h.keys == ["round"]), "rounds があるときは round の点を出さない");
    let mut m = r.clone();
    // 角 1 = (20,4)。入りの辺は (4,4) → (20,4)、接点までの距離 5 → 直角なので半径 5
    drag_handle(&mut m, &ev, h1, p(15.0, 4.0), Some(0.5));
    assert_eq!(m.entities[0].rounds.as_ref().unwrap()[1], Num::lit(5.0));
    assert_eq!(m.entities[0].rounds.as_ref().unwrap()[0], Num::lit(0.0));
    // 負の数はエラー、JSON に残る
    let mut bad = r.clone();
    bad.entities[0].rounds.as_mut().unwrap()[0] = Num::lit(-1.0);
    assert!(errors(&bad).iter().any(|e| e.contains("rounds[0]")));
    assert!(r.to_json_pretty().contains("\"rounds\""));
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back.entities[0].rounds, r.entities[0].rounds);
}

/// Ctrl を押しながらのドラッグの軸固定と、矩形の正方形化。
#[test]
fn axis_lock_and_square() {
    use vmon_core::geom::{lock_axis, square_corner};
    assert_eq!(lock_axis(p(2.0, 2.0), p(10.0, 3.0)), (p(10.0, 2.0), true));
    assert_eq!(lock_axis(p(2.0, 2.0), p(3.0, -9.0)), (p(2.0, -9.0), false));
    assert_eq!(square_corner(p(2.0, 2.0), p(10.0, 5.0)), p(10.0, 10.0));
    assert_eq!(square_corner(p(10.0, 10.0), p(7.0, 2.0)), p(2.0, 2.0));
}

/// 吸着先: ほかの図形の点（複製の点も）、近いものを選ぶ、図形の移動では点が吸着先に乗るよう動きを直す。
#[test]
fn snap_targets_and_offsets() {
    use vmon_core::edit::{nearest_target, snap_offset, snap_targets};
    let mut r = recipe(r#"{ "id": "a", "type": "line", "x1": 2, "y1": 2, "x2": 8, "y2": 2 },
                          { "id": "b", "type": "circle", "cx": 16, "cy": 16, "r": 3 }"#);
    r.modifiers = vec![vmon_core::recipe::Modifier { kind: "mirror".into(), entities: vec!["a".into()], axis: Some("vertical".into()), at: Some(Num::Lit(12.0)), ..Default::default() }];
    let ev = evaluate(&r);
    let t = snap_targets(&r, &ev, Some(1), true);
    let labels: Vec<&str> = t.iter().map(|t| t.label.as_str()).collect();
    assert!(labels.contains(&"a.p1") && labels.contains(&"a.mid"), "{labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("b.")), "動かしている図形は含めない");
    // ミラーの複製（x = 24 - x）の端も吸着先
    let copy = t.iter().find(|t| t.label == "a.p1（複製）").expect("複製の点");
    assert!(copy.pos.dist(p(22.0, 2.0)) < 1e-9, "{:?}", copy.pos);
    // 近いもの・範囲外
    assert_eq!(nearest_target(&t, p(7.7, 2.3), 0.5).map(|t| t.label.as_str()), Some("a.p2"));
    assert!(nearest_target(&t, p(12.0, 12.0), 0.5).is_none());
    // 円（中心 16,16）を (-7.8, -14.2) 動かす → 中心がちょうど a.p2 (8, 2) に乗る
    let (d, hit) = snap_offset(&[p(16.0, 16.0)], p(-7.8, -14.2), &t, 0.5);
    assert_eq!(hit.map(|t| t.label), Some("a.p2".to_string()));
    assert!(d.dist(p(-8.0, -14.0)) < 1e-9, "{d:?}");
}

/// 45° 刻みの固定: いちばん近い向き（縦横・斜め）の線に乗せる。斜めはグリッドの刻みに丸める。
#[test]
fn angle_lock_snaps_to_45_degrees() {
    use vmon_core::geom::lock_angle;
    let o = p(4.0, 4.0);
    // ほぼ横 → 横
    let (q, d) = lock_angle(o, p(12.0, 5.0), None);
    assert!(q.dist(p(12.0, 4.0)) < 1e-9 && d.y == 0.0, "{q:?}");
    // ほぼ縦（上向き）→ 縦
    let (q, _) = lock_angle(o, p(4.6, -6.0), None);
    assert!(q.dist(p(4.0, -6.0)) < 1e-9, "{q:?}");
    // 右下の斜め: (10, 9.2) → 45° の線上 (9.6, 9.6)、刻み 0.5 なら (9.5, 9.5)
    let (q, _) = lock_angle(o, p(10.0, 9.2), None);
    assert!(q.dist(p(9.6, 9.6)) < 1e-9, "{q:?}");
    let (q, _) = lock_angle(o, p(10.0, 9.2), Some(0.5));
    assert!(q.dist(p(9.5, 9.5)) < 1e-9, "{q:?}");
    // 左下の斜め（135°）
    let (q, _) = lock_angle(o, p(-1.0, 9.0), Some(0.5));
    assert!(q.dist(p(-1.0, 9.0)) < 1e-9, "{q:?}");
}

/// 円の半径を刻みにそろえる（向きは保つ）。
#[test]
fn radius_rounding() {
    use vmon_core::geom::round_radius;
    let q = round_radius(p(0.0, 0.0), p(3.0, 4.2), 0.5);
    assert!((q.dist(p(0.0, 0.0)) - 5.0).abs() < 1e-9, "{q:?}");
    assert!((q.y / q.x - 1.4).abs() < 1e-9, "向きはそのまま");
    // 刻みより小さくても 0 にはしない
    assert!((round_radius(p(0.0, 0.0), p(0.1, 0.0), 0.5).x - 0.5).abs() < 1e-9);
}

/// 楕円の点（中心・大きさ・楕円の円弧の始まりと終わり）でも、Shift のパラメータ調整が効く。
#[test]
fn ellipse_handles_drive_parameters() {
    use vmon_core::edit::drag_params;
    let mut r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "r": 6, "r2": 3, "a": 0 },
             "entities": [{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": "$r", "ry": "$r2", "start": "$a", "end": 180 }] }"#,
    )
    .unwrap();
    let pv = |r: &Recipe, n: &str| match r.parameters.get(n).unwrap().value { vmon_core::recipe::Num::Lit(v) => v, _ => f64::NAN };
    // 大きさの点 (12 + r, 12 + r2) を (20, 16) へ → r = 8, r2 = 4
    let start = r.clone();
    let ch = drag_params(&mut r, &start, 0, "size", p(20.0, 16.0)).expect("size");
    assert!((pv(&r, "r") - 8.0).abs() < 0.05 && (pv(&r, "r2") - 4.0).abs() < 0.05, "{ch:?}");
    // 始まりの角の点を楕円の真下へ → a = 90
    let start = r.clone();
    drag_params(&mut r, &start, 0, "start", p(12.0, 16.0)).expect("start");
    assert!((pv(&r, "a") - 90.0).abs() < 1.0, "a = {}", pv(&r, "a"));
    // 中心は数値なので、パラメータに依存していないと知らせる
    let start = r.clone();
    assert!(drag_params(&mut r, &start, 0, "center", p(10.0, 10.0)).is_err());
}

#[test]
fn polygon_center_is_a_snap_target_and_polygons_can_be_drawn() {
    use vmon_core::edit::{entity_from_drag, snap_targets};
    let r = recipe(r#"{ "id": "hex", "type": "polygon", "cx": 10, "cy": 11, "r": 4, "sides": 6 }"#);
    let ev = evaluate(&r);
    let t = snap_targets(&r, &ev, None, true);
    assert!(t.iter().any(|t| t.label == "hex.center" && t.pos.dist(p(10.0, 11.0)) < 1e-9));
    assert_eq!(t.len(), 7, "頂点 6 つと中心");
    // 中心 (12, 12) から右下 (15, 15) へ: r = 3√2、rotation = 45
    let e = entity_from_drag("polygon", "g".into(), p(12.0, 12.0), p(15.0, 15.0)).unwrap();
    assert_eq!(e.rotation, Some(Num::Lit(45.0)));
    assert!(entity_from_drag("polygon", "g".into(), p(12.0, 12.0), p(12.1, 12.0)).is_none());
}

#[test]
fn typing_a_value_outside_the_range_widens_it() {
    use vmon_core::recipe::Param;
    let mut prm = Param { name: "hole_r".into(), value: Num::Lit(2.5), min: Some(1.0), max: Some(4.0), step: Some(0.25), group: None };
    assert_eq!(prm.set_value_widening(Num::Lit(3.0)), None, "範囲内ならそのまま");
    assert_eq!((prm.min, prm.max), (Some(1.0), Some(4.0)));
    assert_eq!(prm.set_value_widening(Num::Lit(6.0)).as_deref(), Some("max を 6 に"));
    assert_eq!((prm.value.clone(), prm.max), (Num::Lit(6.0), Some(6.0)));
    assert_eq!(prm.set_value_widening(Num::Lit(0.5)).as_deref(), Some("min を 0.5 に"));
    assert_eq!(prm.min, Some(0.5));
    // 式や、範囲を書いていないパラメータは広げない
    let mut free = Param { name: "k".into(), value: Num::Lit(1.0), min: None, max: None, step: None, group: None };
    assert_eq!(free.set_value_widening(Num::Lit(100.0)), None);
    assert_eq!(free.max, None);
}

#[test]
fn snap_only_points_on_circles_ellipses_and_rect_edges() {
    use vmon_core::edit::snap_targets;
    let r = recipe(r#"{ "id": "c", "type": "circle", "cx": 6, "cy": 6, "r": 3 },
                      { "id": "e", "type": "ellipse", "cx": 16, "cy": 6, "rx": 4, "ry": 2 },
                      { "id": "b", "type": "rect", "x": 4, "y": 14, "w": 10, "h": 6, "r": 1 }"#);
    let ev = evaluate(&r);
    let t = snap_targets(&r, &ev, None, true);
    let at = |l: &str| t.iter().find(|t| t.label == l).map(|t| t.pos);
    assert_eq!(at("c.top"), Some(p(6.0, 3.0)));
    assert_eq!(at("c.left"), Some(p(3.0, 6.0)));
    assert_eq!(at("e.top"), Some(p(16.0, 4.0)));
    assert_eq!(at("e.left"), Some(p(12.0, 6.0)));
    assert_eq!(at("b.top"), Some(p(9.0, 14.0)), "角丸の矩形でも辺の真ん中");
    assert_eq!(at("b.right"), Some(p(14.0, 17.0)));
    // 拘束の名前付きの点は増やしていない
    let names: Vec<String> = ev.entities[0].as_ref().unwrap().geom.named_points().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, vec!["center".to_string()]);
}

#[test]
fn snapping_to_intersections_and_onto_lines() {
    use vmon_core::edit::SnapKind;
    use vmon_core::snap::snap_scene;
    let r = recipe(r#"{ "id": "h", "type": "line", "x1": 2, "y1": 10, "x2": 22, "y2": 10 },
                      { "id": "v", "type": "line", "x1": 7.3, "y1": 2, "x2": 7.3, "y2": 22 },
                      { "id": "c", "type": "circle", "cx": 16, "cy": 10, "r": 3 },
                      { "id": "d", "type": "circle", "cx": 16, "cy": 14, "r": 3 }"#);
    let ev = evaluate(&r);
    let s = snap_scene(&r, &ev, None, true, true);
    // 線と線の交点
    let t = s.find(p(7.5, 10.2), 0.5).unwrap();
    assert_eq!((t.kind, t.label.as_str()), (SnapKind::Intersection, "h × v"));
    assert!(t.pos.dist(p(7.3, 10.0)) < 1e-9, "{:?}", t.pos);
    // 線と円の交点（(13, 10) は c の左端の点なので点が先、(19, 10) も同じ）。円と円の交点は y = 12
    let t = s.find(p(18.5, 12.2), 0.5).unwrap();
    assert_eq!(t.kind, SnapKind::Intersection, "{}", t.label);
    assert!((t.pos.y - 12.0).abs() < 1e-9 && (t.pos.x - (16.0 + 5f64.sqrt())).abs() < 1e-9, "{:?}", t.pos);
    // 点が先: 円の上の点 (16, 7)
    assert_eq!(s.find(p(16.2, 7.1), 0.5).unwrap().label, "c.top");
    // 線の上: いちばん近い位置
    let t = s.find(p(4.0, 10.3), 0.5).unwrap();
    assert_eq!((t.kind, t.pos), (SnapKind::OnCurve, p(4.0, 10.0)));
    // 円の上は円の式のまま（折れ線にしない）
    let t = s.find(p(16.0 + 3.0 * 0.6 + 0.1, 10.0 + 3.0 * 0.8 - 0.05), 0.3).unwrap();
    assert_eq!(t.kind, SnapKind::OnCurve);
    assert!((t.pos.dist(p(16.0, 10.0)) - 3.0).abs() < 1e-9 || (t.pos.dist(p(16.0, 14.0)) - 3.0).abs() < 1e-9);
    // 動かしている図形は除く・線を切れば点だけ
    let s2 = snap_scene(&r, &ev, Some(1), true, true);
    assert_ne!(s2.find(p(7.5, 10.2), 0.5).map(|t| t.kind), Some(SnapKind::Intersection));
    let s3 = snap_scene(&r, &ev, None, true, false);
    assert!(s3.find(p(4.0, 10.3), 0.5).is_none());
}

#[test]
fn copy_and_paste_entities_with_their_parameters() {
    use vmon_core::clip::{copy_entities, paste_entities};
    let src = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "rad": 3, "gap": "$rad * 2", "unused": 5 },
             "entities": [
               { "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": "$rad" },
               { "id": "b", "type": "circle", "cx": "@a.cx + $gap", "cy": 6, "r": 1 },
               { "id": "c", "type": "rect", "x": 1, "y": 1, "w": 2, "h": 2 } ] }"#,
    )
    .unwrap();
    let text = copy_entities(&src, &[0, 1]);
    // 別のレシピへ: パラメータ rad と、rad に依存する gap も一緒に入る（unused は入らない）
    let mut other = recipe(r#"{ "id": "x", "type": "line", "x1": 0, "y1": 0, "x2": 1, "y2": 1 }"#);
    let res = paste_entities(&mut other, &text, 1.0).unwrap();
    assert_eq!(res.added, vec![1, 2]);
    assert_eq!(res.renamed, 0);
    let mut names = res.new_params.clone();
    names.sort();
    assert_eq!(names, vec!["gap".to_string(), "rad".to_string()]);
    let ev = evaluate(&other);
    assert_eq!(ev.error_count(), 0, "{:?}", ev.entities);
    assert_eq!(other.entities[1].cx, Some(Num::Lit(6.0)), "重ならなければずらさない");
    // 同じレシピへ: id が重なるので付け直し、`@a.` の参照も新しい id に。数値の位置は 1 ずらす
    let mut same = src.clone();
    let res = paste_entities(&mut same, &text, 1.0).unwrap();
    assert_eq!(res.renamed, 2);
    assert_eq!(res.kept_params.len(), 2);
    let (na, nb) = (&same.entities[3], &same.entities[4]);
    assert!(na.id != "a" && nb.id != "b", "{} {}", na.id, nb.id);
    assert_eq!(nb.cx, Some(Num::Expr(format!("@{}.cx + $gap", na.id))));
    assert_eq!(na.cx, Some(Num::Lit(7.0)));
    assert_eq!(evaluate(&same).error_count(), 0);
    // 図形 1 つの JSON も読む。図形でないものは断る
    let mut r = recipe("");
    assert_eq!(paste_entities(&mut r, r#"{ "id": "q", "type": "ellipse", "cx": 5, "cy": 5, "rx": 2, "ry": 1 }"#, 1.0).unwrap().added, vec![0]);
    assert!(paste_entities(&mut r, "hello", 1.0).is_err());
    assert!(paste_entities(&mut r, r#"{ "id": "z", "type": "blob" }"#, 1.0).is_err());
}

#[test]
fn ellipses_and_polygons_move_and_duplicate_with_offset() {
    use vmon_core::edit::{duplicate_entities, move_entity};
    let mut r = recipe(r#"{ "id": "e", "type": "ellipse", "cx": 6, "cy": 6, "rx": 3, "ry": 2 },
                          { "id": "g", "type": "polygon", "cx": 16, "cy": 16, "r": 4, "sides": 6 }"#);
    let ev = evaluate(&r);
    move_entity(&mut r, &ev, 0, p(2.0, 1.0), Some(0.5));
    move_entity(&mut r, &ev, 1, p(-1.0, -1.0), Some(0.5));
    assert_eq!((r.entities[0].cx.clone(), r.entities[0].cy.clone()), (Some(Num::Lit(8.0)), Some(Num::Lit(7.0))));
    assert_eq!((r.entities[1].cx.clone(), r.entities[1].cy.clone()), (Some(Num::Lit(15.0)), Some(Num::Lit(15.0))));
    let news = duplicate_entities(&mut r, &[0, 1], 1.0);
    assert_eq!(news, vec![2, 3]);
    assert_eq!(r.entities[3].cx, Some(Num::Lit(16.0)));
    assert_ne!(r.entities[2].id, "e");
}

#[test]
fn paths_with_bezier_curves_draw_export_and_edit() {
    use vmon_core::edit::{drag_handle, handles, move_entity};
    // 部分パス 2 つ: 取っ手のある閉じた曲線（葉）と、直線だけの開いた線
    let mut r = recipe(
        r#"{ "id": "leaf", "type": "path", "paths": [
              { "closed": true, "nodes": [
                  { "x": 6, "y": 18, "ix": 14, "iy": 18, "ox": 6, "oy": 10 },
                  { "x": 18, "y": 6, "ix": 10, "iy": 6, "ox": 18, "oy": 14 } ] },
              { "nodes": [ { "x": 2, "y": 2 }, { "x": "$r", "y": 2 } ] } ] }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let g = geom(&r, 0);
    assert!(g.is_closed(), "閉じた部分パスがあれば内側を持つ");
    assert!(g.contains(p(12.0, 12.0)) && !g.contains(p(3.0, 3.0)), "葉の中だけが内側");
    let flat = g.flatten(0.01);
    assert_eq!(flat.len(), 2, "部分パスごとに分かれる");
    assert!(flat[0].1 && !flat[1].1);
    let svg = to_svg(&evaluate(&r), "");
    assert!(svg.contains("M6 18 C6 10 10 6 18 6 C18 14 14 18 6 18 Z M2 2 L6 2"), "{svg}");
    assert!(geom_path(&g).is_some());
    // 長さは曲線に沿って測る（直線部分は 4）
    let len = g.derived_scalar("length").unwrap();
    assert!(len > 4.0 + 2.0 * 12.0 * std::f64::consts::SQRT_2, "{len}");
    // JSON の往復
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back.entities[0], r.entities[0]);

    // 代表点: 節点（通し番号）と取っ手
    let ev = evaluate(&r);
    let hs = handles(&r, &ev, 0);
    let names: Vec<&str> = hs.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["p0", "in0", "out0", "p1", "in1", "out1", "p2", "p3"]);
    assert_eq!(hs.iter().find(|h| h.name == "p3").unwrap().locked, ["paths.1.1.x"], "式の項目は固定");
    // 節点を動かすと取っ手も一緒に動く
    let p0 = hs.iter().find(|h| h.name == "p0").unwrap();
    drag_handle(&mut r, &ev, p0, p(7.0, 19.0), Some(0.5));
    let n0 = &r.entities[0].paths.as_ref().unwrap()[0].nodes[0];
    assert_eq!((n0.x.clone(), n0.ox.clone(), n0.iy.clone()), (Num::Lit(7.0), Some(Num::Lit(7.0)), Some(Num::Lit(19.0))));
    // 取っ手だけを動かす
    let ev = evaluate(&r);
    let out1 = handles(&r, &ev, 0).into_iter().find(|h| h.name == "out1").unwrap();
    drag_handle(&mut r, &ev, &out1, p(20.0, 16.0), None);
    assert_eq!(r.entities[0].paths.as_ref().unwrap()[0].nodes[1].oy, Some(Num::Lit(16.0)));
    // 全体を動かす（式の項目は動かさずに知らせる）
    let ev = evaluate(&r);
    let res = move_entity(&mut r, &ev, 0, p(1.0, 0.0), None);
    assert_eq!(r.entities[0].paths.as_ref().unwrap()[0].nodes[1].x, Num::Lit(19.0));
    assert_eq!(res.blocked, ["paths.1.1.x"]);

    // 書き間違い
    let mut bad = r.clone();
    bad.entities[0].paths.as_mut().unwrap()[1].nodes.pop();
    assert!(errors(&bad).iter().any(|e| e.contains("paths[1]")), "{:?}", errors(&bad));
    let mut bad = r.clone();
    bad.entities[0].paths.as_mut().unwrap()[0].nodes[0].iy = None;
    assert!(errors(&bad).iter().any(|e| e.contains("ix, iy")), "{:?}", errors(&bad));
    // 「図形を追加」の既定
    let e = Entity::new_default("path", "p".into());
    let mut r2 = recipe("");
    r2.entities.push(e);
    assert!(errors(&r2).is_empty(), "{:?}", errors(&r2));
    assert!(geom(&r2, 0).contains(p(12.0, 12.0)));
}

#[test]
fn smoothing_and_straightening_a_path() {
    use vmon_core::edit::{smooth_path, smooth_path_entity, straighten_path};
    let mut r = recipe("");
    r.entities.push(smooth_path_entity("c".into(), &[p(2.0, 12.0), p(12.0, 2.0), p(22.0, 12.0)], false));
    let n = &r.entities[0].paths.as_ref().unwrap()[0].nodes;
    // 開いた線の両端は取っ手なし、中の点は前後の向き（水平）
    assert!(n[0].ox.is_none() && n[2].ix.is_none());
    assert_eq!((n[1].ix.clone(), n[1].oy.clone()), (Some(Num::lit(12.0 - 20.0 / 6.0)), Some(Num::Lit(2.0))));
    straighten_path(&mut r, 0);
    assert!(r.entities[0].paths.as_ref().unwrap()[0].nodes.iter().all(|n| n.ix.is_none() && n.ox.is_none()));
    assert!(to_svg(&evaluate(&r), "").contains("M2 12 L12 2 L22 12"));
    // 式の取っ手は残す
    r.entities[0].paths.as_mut().unwrap()[0].nodes[1].ix = Some(Num::Expr("$r".into()));
    r.entities[0].paths.as_mut().unwrap()[0].nodes[1].iy = Some(Num::Lit(2.0));
    let ev = evaluate(&r);
    assert_eq!(smooth_path(&mut r, &ev, 0), 3);
    let n = &r.entities[0].paths.as_ref().unwrap()[0].nodes;
    assert_eq!(n[1].ix, Some(Num::Expr("$r".into())));
    assert!(n[1].ox.is_some());
    assert!(outline(&evaluate(&r), 0.05).contour_count() >= 1, "線の輪郭にもできる");
}

#[test]
fn merged_outline_becomes_a_path_with_holes() {
    use vmon_core::outline::{outline_of, outline_to_path};
    // 線だけの円（輪）と、塗った矩形から円で切り抜いたもの
    let mut r = recipe(
        r#"{ "id": "ring", "type": "circle", "cx": 6, "cy": 6, "r": 4 },
           { "id": "box", "type": "rect", "x": 12, "y": 12, "w": 10, "h": 10, "style": { "fill": "currentColor", "stroke": "none" } }"#,
    );
    let ev = evaluate(&r);
    let o = outline_of(&ev, Some(&[0]), 0.02);
    let e = outline_to_path(&o, "merged1".into()).expect("形がある");
    assert_eq!(e.paths.as_ref().unwrap().len(), 2, "輪は外周と穴");
    r.entities.push(e);
    let g = geom(&r, 2);
    assert!(g.contains(p(6.0, 2.0)) && g.contains(p(10.0, 6.0)), "線のところは内側");
    assert!(!g.contains(p(6.0, 6.0)), "輪の穴は外");
    assert!(!g.contains(p(17.0, 17.0)), "選んでいない矩形は入らない");
    // 矩形は 4 点に省かれる（一直線に並んだ点を残さない）
    let o = outline_of(&ev, Some(&[1]), 0.02);
    let e = outline_to_path(&o, "m".into()).unwrap();
    assert_eq!(e.paths.as_ref().unwrap()[0].nodes.len(), 4);
    assert_eq!(e.style.fill.as_deref(), Some("currentColor"));
    // 形がなければ None
    assert!(outline_to_path(&outline_of(&ev, Some(&[]), 0.02), "x".into()).is_none());
}

#[test]
fn offsetting_a_closed_shape_out_and_in() {
    use vmon_core::outline::{offset_outline, outline_of, outline_to_path};
    let mut r = recipe(r#"{ "id": "box", "type": "rect", "x": 6, "y": 6, "w": 12, "h": 12, "style": { "fill": "currentColor", "stroke": "none" } }"#);
    let o = outline_of(&evaluate(&r), None, 0.02);
    // 外へ 2: 角をとがらせると 16 × 16 の正方形
    let out = outline_to_path(&offset_outline(&o, 2.0, false), "grow".into()).unwrap();
    let nodes = &out.paths.as_ref().unwrap()[0].nodes;
    assert_eq!(nodes.len(), 4, "{nodes:?}");
    let xs: Vec<f64> = nodes.iter().map(|n| lit(&Some(n.x.clone()))).collect();
    assert!(xs.iter().all(|x| (x - 4.0).abs() < 1e-3 || (x - 20.0).abs() < 1e-3), "{xs:?}");
    // 角を丸くすると角の外の点は入らない
    let round = outline_to_path(&offset_outline(&o, 2.0, true), "g2".into()).unwrap();
    // 内へ 3: 6 × 6
    let inn = outline_to_path(&offset_outline(&o, -3.0, false), "shrink".into()).unwrap();
    r.entities.push(out);
    r.entities.push(round);
    r.entities.push(inn);
    assert!(geom(&r, 1).contains(p(4.2, 4.2)) && !geom(&r, 2).contains(p(4.2, 4.2)));
    assert!(geom(&r, 2).contains(p(4.2, 12.0)));
    let g = geom(&r, 3);
    assert!(g.contains(p(9.2, 9.2)) && !g.contains(p(8.8, 12.0)) && !g.contains(p(15.2, 12.0)));
    // 内へ広げすぎると消える
    assert!(outline_to_path(&offset_outline(&o, -7.0, false), "x".into()).is_none());
}

fn lit(n: &Option<Num>) -> f64 {
    match n {
        Some(Num::Lit(v)) => *v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn editing_path_nodes_and_mirrored_handles() {
    use vmon_core::edit::{delete_path_node, drag_handle, handles, insert_path_node, pen_path_entity, toggle_node_smooth};
    // 0 と 2 は角、1 はなめらか（取っ手が一直線）
    let nodes = [(p(2.0, 12.0), None, None), (p(12.0, 4.0), Some(p(8.0, 4.0)), Some(p(14.0, 4.0))), (p(22.0, 12.0), None, None)];
    let mut r = recipe("");
    r.entities.push(pen_path_entity("pen".into(), &nodes, false));
    let ev = evaluate(&r);
    // なめらかな節点の取っ手を動かすと、反対側も一直線のまま回る（長さは 4 のまま）
    let out1 = handles(&r, &ev, 0).into_iter().find(|h| h.name == "out1").unwrap();
    drag_handle(&mut r, &ev, &out1, p(12.0, 8.0), None);
    let n1 = &r.entities[0].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&n1.ix), lit(&n1.iy)), (12.0, 0.0), "反対側は上へ 4");
    // 曲線の区間に節点を足しても形は変わらない
    let ev = evaluate(&r);
    let before = geom(&r, 0).flatten(0.001);
    let mid = |g: &Geom| g.outline_distance(p(7.0, 8.0));
    let d0 = mid(&geom(&r, 0));
    assert_eq!(insert_path_node(&mut r, &ev, 0, 0, 0), Some(1));
    assert_eq!(r.entities[0].paths.as_ref().unwrap()[0].nodes.len(), 4);
    assert!((mid(&geom(&r, 0)) - d0).abs() < 1e-3, "形が同じ");
    assert!(!before.is_empty());
    // 直線の区間（最後の区間は直線ではないので、角の間を足す例として 2 点の直線を使う）
    let mut s = recipe("");
    s.entities.push(pen_path_entity("l".into(), &[(p(0.0, 0.0), None, None), (p(10.0, 0.0), None, None)], false));
    let ev2 = evaluate(&s);
    assert_eq!(insert_path_node(&mut s, &ev2, 0, 0, 0), Some(1));
    let n = &s.entities[0].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&Some(n.x.clone())), n.ix.clone()), (5.0, None));
    let ev3 = evaluate(&s);
    assert_eq!(insert_path_node(&mut s, &ev3, 0, 0, 2), None, "開いた線の最後の後ろには足せない");
    // 角 ↔ なめらか（節点 0 は曲線を分けたので取っ手を持っている → まず角に）
    let ev = evaluate(&r);
    assert_eq!(toggle_node_smooth(&mut r, &ev, 0, 0, 0), Some(false));
    assert!(r.entities[0].paths.as_ref().unwrap()[0].nodes[0].ox.is_none());
    let ev = evaluate(&r);
    assert_eq!(toggle_node_smooth(&mut r, &ev, 0, 0, 0), Some(true));
    let n0 = &r.entities[0].paths.as_ref().unwrap()[0].nodes[0];
    assert!(n0.ix.is_none() && n0.ox.is_some(), "開いた線の端は出る側だけ");
    // 消す（2 つより少なくはしない）
    assert!(delete_path_node(&mut r, 0, 0, 1).is_ok());
    assert!(delete_path_node(&mut r, 0, 0, 0).is_ok());
    assert!(delete_path_node(&mut r, 0, 0, 0).is_err());
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
}

#[test]
fn trimming_closed_shapes_and_paths() {
    use vmon_core::edit::{drag_handle, handles};
    let ends = |g: &Geom| {
        let f = g.flatten(0.001);
        assert_eq!(f.len(), 1);
        assert!(!f[0].1, "トリムすると開いた線になる");
        (f[0].0[0], *f[0].0.last().unwrap())
    };
    let near = |a: vmon_core::geom::P, b: vmon_core::geom::P| a.dist(b) < 0.01;
    let mut r = recipe(
        r#"{ "id": "c", "type": "circle", "cx": 12, "cy": 12, "r": 4, "trim_end": 0.25 },
           { "id": "b", "type": "rect", "x": 2, "y": 2, "w": 10, "h": 10, "trim_end": 0.5 },
           { "id": "rr", "type": "rect", "x": 2, "y": 2, "w": 10, "h": 10, "r": 2, "trim_end": 0.1 },
           { "id": "g", "type": "polygon", "cx": 12, "cy": 12, "r": 4, "sides": 4, "trim_end": 0.25 },
           { "id": "pl", "type": "polyline", "points": [[2, 2], [10, 2], [10, 10], [2, 10]], "closed": true, "trim_start": 0.5 },
           { "id": "leaf", "type": "path", "trim_end": 0.5, "paths": [ { "closed": true, "nodes": [
               { "x": 6, "y": 18, "ix": 14, "iy": 18, "ox": 6, "oy": 10 },
               { "x": 18, "y": 6, "ix": 10, "iy": 6, "ox": 18, "oy": 14 } ] } ] }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    // 円: 右から時計回り（y は下向き）に 1/4 → 下
    let (a, b) = ends(&geom(&r, 0));
    assert!(near(a, p(16.0, 12.0)) && near(b, p(12.0, 16.0)), "{a:?} {b:?}");
    // 矩形: 左上から右上を通って右下まで
    let (a, b) = ends(&geom(&r, 1));
    assert!(near(a, p(2.0, 2.0)) && near(b, p(12.0, 12.0)), "{a:?} {b:?}");
    // 角丸の矩形は上の辺の左端から
    assert!(near(ends(&geom(&r, 2)).0, p(4.0, 2.0)));
    // 正方形（多角形）: 最初の頂点（真上）から次の頂点（右）まで
    let (a, b) = ends(&geom(&r, 3));
    assert!(near(a, p(12.0, 8.0)) && near(b, p(16.0, 12.0)), "{a:?} {b:?}");
    // 閉じた折れ線: 半分から最後（最初の点に戻る）まで
    let (a, b) = ends(&geom(&r, 4));
    assert!(near(a, p(10.0, 10.0)) && near(b, p(2.0, 2.0)), "{a:?} {b:?}");
    // パス: 左右対称の葉の半分 → 2 つ目の節点まで
    let (a, b) = ends(&geom(&r, 5));
    assert!(near(a, p(6.0, 18.0)) && near(b, p(18.0, 6.0)), "{a:?} {b:?}");
    // パスのトリムもインスペクタの項目に並び、動かしても変わらない
    assert!(r.entities[5].field_keys().contains(&"trim_end".to_string()));
    assert!(vmon_core::edit::position_keys(&r, 5).iter().all(|(k, _)| k.starts_with("paths.")));
    // 名前付きの点は元の形のまま
    assert_eq!(geom(&r, 1).point("br"), Some(p(12.0, 12.0)));
    // SVG は開いた線
    let svg = to_svg(&evaluate(&r), "");
    assert!(svg.contains(r#"<path d="M16 12"#), "{svg}");

    // トリムの点: 円の終わりの点を左へ動かすと半分
    let ev = evaluate(&r);
    let h = handles(&r, &ev, 0).into_iter().find(|h| h.name == "trim_end").expect("トリムの点");
    assert!(h.pos.dist(p(12.0, 16.0)) < 0.01);
    drag_handle(&mut r, &ev, &h, p(7.0, 12.0), None);
    let v = match &r.entities[0].trim_end {
        Some(Num::Lit(v)) => *v,
        o => panic!("{o:?}"),
    };
    assert!((v - 0.5).abs() < 0.01, "{v}");
    // 部分パスが 2 つのパスには使えない
    let mut bad = recipe(r#"{ "id": "two", "type": "path", "trim_end": 0.5, "paths": [
        { "nodes": [ { "x": 0, "y": 0 }, { "x": 4, "y": 0 } ] }, { "nodes": [ { "x": 0, "y": 4 }, { "x": 4, "y": 4 } ] } ] }"#);
    assert!(errors(&bad).iter().any(|e| e.contains("部分パスが 1 つ")), "{:?}", errors(&bad));
    bad.entities[0].trim_end = None;
    assert!(errors(&bad).is_empty());
}

#[test]
fn offset_modifier_follows_parameters_and_keeps_the_recipe() {
    let mut r = recipe(
        r##"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 4, "style": { "fill": "currentColor", "stroke": "none" } },
           { "id": "sq", "type": "rect", "x": 2, "y": 2, "w": 4, "h": 4, "style": { "fill": "#ff0000", "stroke": "none" } }"##,
    );
    r.parameters.0.push(vmon_core::recipe::Param { name: "d".into(), value: Num::Lit(1.0), min: None, max: None, step: None, group: None });
    r.modifiers.push(Modifier { kind: "offset".into(), entities: vec!["dot".into()], amount: Some(Num::Expr("$d".into())), ..Default::default() });
    let ev = evaluate(&r);
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    // 広げた形は元の図形の下（前）に入り、元の図形も描く
    let k = ev.scene.iter().position(|it| it.copy).expect("広げた形");
    assert_eq!(ev.scene[k].entity, 0);
    assert!(!ev.scene[k + 1].copy && ev.scene[k + 1].entity == 0 && !ev.scene[k + 1].cutter);
    let g = &ev.scene[k].geom;
    assert!(g.contains(p(16.8, 12.0)) && !g.contains(p(17.3, 12.0)), "半径 4 + 1");
    // パラメータを変えると広げた形も変わる（レシピは変わらない）
    r.parameters.0.iter_mut().find(|p| p.name == "d").unwrap().value = Num::Lit(2.0);
    let ev = evaluate(&r);
    let g = &ev.scene.iter().find(|it| it.copy).unwrap().geom;
    assert!(g.contains(p(17.8, 12.0)) && !g.contains(p(18.3, 12.0)));
    // 内へ（負）
    r.parameters.0.iter_mut().find(|p| p.name == "d").unwrap().value = Num::Lit(-1.0);
    let ev = evaluate(&r);
    let g = &ev.scene.iter().find(|it| it.copy).unwrap().geom;
    assert!(g.contains(p(14.8, 12.0)) && !g.contains(p(15.3, 12.0)));
    // keep: false なら元を描かない。角は miter でとがる、round で丸い
    r.parameters.0.iter_mut().find(|p| p.name == "d").unwrap().value = Num::Lit(1.0);
    r.modifiers[0].entities = vec!["sq".into()];
    r.modifiers[0].keep = Some(false);
    r.modifiers[0].join = Some("miter".into());
    let ev = evaluate(&r);
    assert!(ev.scene.iter().filter(|it| it.entity == 1 && !it.copy).all(|it| it.cutter));
    let it = ev.scene.iter().find(|it| it.copy).unwrap();
    assert!(it.geom.contains(p(1.1, 1.1)), "とがった角");
    assert_eq!(it.style.fill, vmon_core::eval::Paint::parse("#ff0000").unwrap(), "元の塗りの色");
    r.modifiers[0].join = None;
    let ev = evaluate(&r);
    assert!(!ev.scene.iter().find(|it| it.copy).unwrap().geom.contains(p(1.1, 1.1)), "丸い角");
    // 書き出しにも入る
    let svg = to_svg(&ev, "");
    assert!(svg.contains("fill=\"#ff0000\""), "{svg}");
    // まちがい
    r.modifiers[0].join = Some("bevel".into());
    assert!(errors(&r).iter().any(|e| e.contains("round / miter")));
    r.modifiers[0].join = None;
    r.modifiers[0].entities.clear();
    assert!(errors(&r).iter().any(|e| e.contains("entities")));
}

#[test]
fn offset_of_a_stroked_line_and_a_mirrored_copy() {
    let mut r = recipe(r#"{ "id": "bar", "type": "line", "x1": 4, "y1": 6, "x2": 10, "y2": 6, "style": { "stroke": "currentColor", "stroke_width": 2, "cap": "butt" } }"#);
    r.modifiers.push(Modifier { kind: "mirror".into(), entities: vec!["bar".into()], axis: Some("vertical".into()), at: Some(Num::Lit(12.0)), ..Default::default() });
    r.modifiers.push(Modifier { kind: "offset".into(), entities: vec!["bar".into()], amount: Some(Num::Lit(1.0)), ..Default::default() });
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let ev = evaluate(&r);
    let g = &ev.scene.iter().find(|it| it.copy && it.style.stroke == vmon_core::eval::Paint::None).expect("広げた形").geom;
    // 線の幅 2 の外へ 1: 上下 2 まで
    assert!(g.contains(p(7.0, 7.9)) && !g.contains(p(7.0, 8.2)));
    // ミラーした複製（右側）も広げる
    assert!(g.contains(p(17.0, 4.1)));
    assert!(!g.contains(p(12.0, 6.0)), "間はつながらない");
}

#[test]
fn later_modifiers_take_an_offset_only_with_all_its_sources() {
    let mut r = recipe(
        r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2, "style": { "fill": "currentColor", "stroke": "none" } },
           { "id": "b", "type": "circle", "cx": 6, "cy": 14, "r": 2, "style": { "fill": "currentColor", "stroke": "none" } }"#,
    );
    r.modifiers.push(Modifier { kind: "offset".into(), entities: vec!["a".into(), "b".into()], amount: Some(Num::Lit(1.0)), ..Default::default() });
    r.modifiers.push(Modifier { kind: "mirror".into(), entities: vec!["a".into()], at: Some(Num::Lit(12.0)), ..Default::default() });
    let ev = evaluate(&r);
    let grown: Vec<_> = ev.scene.iter().filter(|it| !it.sources.is_empty()).collect();
    assert_eq!(grown.len(), 1, "a だけのミラーでは、a と b を合わせた広げた形は複製しない");
    assert_eq!(grown[0].sources, [0, 1]);
    r.modifiers[1].entities = vec!["a".into(), "b".into()];
    let ev = evaluate(&r);
    assert_eq!(ev.scene.iter().filter(|it| !it.sources.is_empty()).count(), 2, "両方ならミラーする");
}

#[test]
fn a_cut_without_entities_takes_everything_drawn_before_the_cutter() {
    let mut r = recipe(
        r##"{ "id": "guide", "type": "line", "construction": true, "x1": 0, "y1": 6, "x2": 24, "y2": 6 },
           { "id": "body", "type": "rect", "x": 2, "y": 2, "w": 20, "h": 20 },
           { "id": "hole", "type": "circle", "cx": 6, "cy": 18, "r": 2 },
           { "id": "bar", "type": "line", "x1": 2, "y1": 6, "x2": 22, "y2": 6 },
           { "id": "badge", "type": "circle", "cx": 18, "cy": 6, "r": 3 },
           { "id": "later", "type": "line", "x1": 14, "y1": 6, "x2": 22, "y2": 6 }"##,
    );
    r.modifiers.push(Modifier { kind: "subtract".into(), entities: vec!["body".into()], cutters: vec!["hole".into()], ..Default::default() });
    r.modifiers.push(Modifier { kind: "subtract".into(), cutters: vec!["badge".into()], ..Default::default() });
    let ev = evaluate(&r);
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let cut_by = |id: &str, n: usize| {
        let i = r.entity_index(id).unwrap();
        ev.scene.iter().filter(|it| it.entity == i).all(|it| it.cuts.iter().any(|c| ev.cuts[c.cut].modifier == n))
            && ev.scene.iter().any(|it| it.entity == i)
    };
    // 型より前の図形は切る
    assert!(cut_by("body", 1) && cut_by("bar", 1));
    // 補助線・それまでの型・型より後の図形は切らない
    let idx = |id: &str| r.entity_index(id).unwrap();
    for id in ["guide", "hole", "later"] {
        assert!(ev.scene.iter().filter(|it| it.entity == idx(id)).all(|it| it.cuts.iter().all(|c| ev.cuts[c.cut].modifier != 1)), "{id}");
    }
    // 前のモディファイアの複製（ミラー）も切る
    let bar_i = idx("bar");
    r.modifiers.insert(0, Modifier { kind: "mirror".into(), entities: vec!["bar".into()], ..Default::default() });
    let ev = evaluate(&r);
    let bars: Vec<_> = ev.scene.iter().filter(|it| it.entity == bar_i).collect();
    assert_eq!(bars.len(), 2);
    assert!(bars.iter().all(|it| it.cuts.iter().any(|c| ev.cuts[c.cut].modifier == 2)));
    // 型がいちばん下なら、切られる図形がないと知らせる
    let mut low = recipe(
        r#"{ "id": "badge", "type": "circle", "cx": 18, "cy": 6, "r": 3 },
           { "id": "body", "type": "rect", "x": 2, "y": 2, "w": 20, "h": 20 }"#,
    );
    low.modifiers.push(Modifier { kind: "subtract".into(), cutters: vec!["badge".into()], ..Default::default() });
    assert!(evaluate(&low).diagnostics.iter().any(|d| d.level == Level::Warning && d.message.contains("切られる図形がありません")));
    // 型もなければエラー
    low.modifiers[0].cutters.clear();
    assert!(errors(&low).iter().any(|e| e.contains("cutters")));
}
