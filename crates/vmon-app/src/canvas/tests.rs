use super::*;
use crate::storage::Settings;

fn app_with(entities: &str) -> VectorMonApp {
    let r = Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }}, "entities": [{entities}] }}"#
    ))
    .unwrap();
    VectorMonApp::with_state(Settings::default(), r)
}

/// キャンバスで a → b（ワールド座標）へドラッグする。`ctrl` は動かしている間ずっと押す。
/// 実機の操作ツールでは修飾キーが届かないので、egui への入力を直接作って確かめる。
fn drag(app: &mut VectorMonApp, a: P, b: P, ctrl: bool) {
    drag_with(app, a, b, egui::Modifiers { ctrl, command: ctrl, ..Default::default() });
}

fn drag_with(app: &mut VectorMonApp, a: P, b: P, mods: egui::Modifiers) {
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
    let mut area = Rect::NOTHING;
    let (w, h) = (app.ev.width as f32, app.ev.height as f32);
    let to_screen = move |q: P, area: Rect| {
        let scale = (area.width() / w).min(area.height() / h) * 0.88;
        let origin = area.center() - vec2(w, h) * scale / 2.0;
        pos2(origin.x + q.x as f32 * scale, origin.y + q.y as f32 * scale)
    };
    let mut sa = Pos2::ZERO;
    let mut sb = Pos2::ZERO;
    for frame in 0..7 {
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let ev = &mut input.events;
        match frame {
            1 => ev.push(egui::Event::PointerMoved(sa)),
            2 => ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: true, modifiers: mods }),
            3 | 4 => {
                ev.push(egui::Event::ModifiersChanged(mods));
                let t = if frame == 3 { 0.5 } else { 1.0 };
                ev.push(egui::Event::PointerMoved(sa + (sb - sa) * t));
            }
            5 => ev.push(egui::Event::PointerButton { pos: sb, button: PointerButton::Primary, pressed: false, modifiers: mods }),
            _ => {}
        }
        if frame >= 1 {
            input.events.insert(0, egui::Event::ModifiersChanged(mods));
        }
        let mut out = ctx.run_ui(input, |ui| {
            area = ui.available_rect_before_wrap();
            show_canvas(app, ui);
        });
        out.textures_delta.clear();
        if frame == 0 {
            sa = to_screen(a, area);
            sb = to_screen(b, area);
        }
    }
}

/// 速いクリック: 押すと離すが同じ一コマに入る（`moved_first` なら、その前のコマでカーソルを動かしておく）。
fn quick_click(app: &mut VectorMonApp, a: P, moved_first: bool) {
    quick_click_with(app, a, moved_first, Default::default());
}

fn quick_click_with(app: &mut VectorMonApp, a: P, moved_first: bool, mods: egui::Modifiers) {
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
    let mut area = Rect::NOTHING;
    let (w, h) = (app.ev.width as f32, app.ev.height as f32);
    let mut sa = Pos2::ZERO;
    for frame in 0..5 {
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let ev = &mut input.events;
        match frame {
            1 if moved_first => ev.push(egui::Event::PointerMoved(sa)),
            2 => {
                if !moved_first {
                    ev.push(egui::Event::PointerMoved(sa));
                }
                ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: true, modifiers: mods });
                ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: false, modifiers: mods });
            }
            _ => {}
        }
        if frame >= 1 {
            input.events.insert(0, egui::Event::ModifiersChanged(mods));
        }
        let mut out = ctx.run_ui(input, |ui| {
            area = ui.available_rect_before_wrap();
            show_canvas(app, ui);
        });
        out.textures_delta.clear();
        if frame == 0 {
            let scale = (area.width() / w).min(area.height() / h) * 0.88;
            let origin = area.center() - vec2(w, h) * scale / 2.0;
            sa = pos2(origin.x + a.x as f32 * scale, origin.y + a.y as f32 * scale);
        }
    }
}

#[test]
fn pen_tool_clicks_corners_drags_curves_and_closes() {
    let mut app = app_with("");
    app.canvas.tool = Tool::Pen;
    drag(&mut app, p(4.0, 18.0), p(4.0, 18.0), false); // 角
    drag(&mut app, p(12.0, 6.0), p(16.0, 6.0), false); // 押してドラッグ: 取っ手
    assert_eq!(app.canvas.pen[1], (p(12.0, 6.0), Some(p(8.0, 6.0)), Some(p(16.0, 6.0))));
    drag(&mut app, p(20.0, 18.0), p(20.0, 18.0), false);
    assert_eq!(app.canvas.pen.len(), 3);
    drag(&mut app, p(4.0, 18.0), p(4.0, 18.0), false); // 最初の節点を押すと閉じて確定
    assert!(app.canvas.pen.is_empty());
    let e = app.recipe.entities.last().expect("パスができる");
    assert_eq!(e.kind, "path");
    let sp = &e.paths.as_ref().unwrap()[0];
    assert!(sp.closed && sp.nodes.len() == 3);
    assert!(sp.nodes[0].ox.is_none() && sp.nodes[1].ox.is_some());
    assert_eq!(app.canvas.tool, Tool::Select);
    // 開いたまま確定（finish_pen）
    let mut app = app_with("");
    app.canvas.tool = Tool::Pen;
    drag(&mut app, p(4.0, 4.0), p(4.0, 4.0), false);
    drag(&mut app, p(10.0, 4.0), p(10.0, 4.0), false);
    finish_pen(&mut app, false);
    let sp = &app.recipe.entities[0].paths.as_ref().unwrap()[0];
    assert!(!sp.closed && sp.nodes.len() == 2);
}

#[test]
fn selecting_a_node_and_alt_breaking_a_smooth_handle() {
    let mut app = app_with(
        r#"{ "id": "w", "type": "path", "paths": [ { "nodes": [
             { "x": 2, "y": 12 },
             { "x": 12, "y": 4, "ix": 8, "iy": 4, "ox": 16, "oy": 4 },
             { "x": 22, "y": 12 } ] } ] }"#,
    );
    app.selected = Some(0);
    // 節点を押すと選ばれる（動かさなければ形は変わらない）
    drag(&mut app, p(12.0, 4.0), p(12.0, 4.0), false);
    assert_eq!(app.canvas.node_sel, Some((0, 0, 1)));
    assert_eq!(app.node_selected(), Some((0, 0, 1)));
    // 何もないところを押すと外れる
    drag(&mut app, p(12.0, 20.0), p(12.0, 20.0), false);
    assert_eq!(app.canvas.node_sel, None);
    // 取っ手: ふつうは反対側も回る、Alt なら片方だけ
    app.selected = Some(0);
    drag(&mut app, p(16.0, 4.0), p(16.0, 8.0), false);
    let n = &app.recipe.entities[0].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&n.ix), lit(&n.iy)), (9.1716, 1.1716), "一直線のまま反対へ（長さ 4 のまま）");
    assert_eq!(app.canvas.node_sel, Some((0, 0, 1)), "取っ手を押しても、その節点が選ばれる");
    drag_with(&mut app, p(9.1716, 1.1716), p(6.0, 2.0), egui::Modifiers { alt: true, ..Default::default() });
    let n = &app.recipe.entities[0].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&n.ix), lit(&n.iy), lit(&n.ox), lit(&n.oy)), (6.0, 2.0, 16.0, 8.0), "Alt なら反対側はそのまま");
}

#[test]
fn text_becomes_a_selected_path() {
    let Ok(font) = std::fs::read("C:/Windows/Fonts/arial.ttf") else {
        eprintln!("arial.ttf がないので飛ばします");
        return;
    };
    let mut app = app_with("");
    app.add_text_path(&font, "Hi", 12.0, 2.0, 18.0, true);
    let e = app.recipe.entities.last().expect("文字のパス");
    assert_eq!((e.kind.as_str(), e.id.as_str()), ("path", "text1"));
    assert_eq!(app.selected, Some(app.recipe.entities.len() - 1));
    assert!(app.ev.entities.last().unwrap().is_ok());
    // フォントでないものは知らせだけ
    let n = app.recipe.entities.len();
    app.add_text_path(b"xx", "A", 12.0, 0.0, 0.0, true);
    assert_eq!(app.recipe.entities.len(), n);
}

#[test]
fn quick_clicks_place_points() {
    for moved_first in [true, false] {
        let mut app = app_with("");
        app.canvas.tool = Tool::Curve;
        quick_click(&mut app, p(4.0, 4.0), moved_first);
        quick_click(&mut app, p(10.0, 6.0), moved_first);
        assert_eq!(app.canvas.clicks.len(), 2, "moved_first={moved_first}");
    }
}

fn lit(n: &Option<Num>) -> f64 {
    match n {
        Some(Num::Lit(v)) => *v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn ctrl_locks_new_line_to_an_axis_and_rect_to_square() {
    let mut app = app_with("");
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(4.0, 4.0), p(16.0, 7.0), true);
    let l = app.recipe.entities.last().expect("直線ができる");
    assert_eq!((lit(&l.y1), lit(&l.y2)), (4.0, 4.0), "横に固定");
    assert_eq!(lit(&l.x2), 16.0);
    // Ctrl なしなら斜めのまま
    let mut app = app_with("");
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(4.0, 4.0), p(16.0, 7.0), false);
    assert_eq!(lit(&app.recipe.entities.last().unwrap().y2), 7.0);
    // 矩形は正方形
    let mut app = app_with("");
    app.canvas.tool = Tool::Rect;
    drag(&mut app, p(4.0, 4.0), p(14.0, 8.0), true);
    let r = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&r.w), lit(&r.h)), (10.0, 10.0));
}

#[test]
fn ctrl_locks_to_45_degrees() {
    // 直線: 斜めに引くと 45° の線（グリッド 0.5 に乗る）
    let mut app = app_with("");
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(4.0, 4.0), p(12.0, 11.3), true);
    let l = app.recipe.entities.last().unwrap();
    let (dx, dy) = (lit(&l.x2) - 4.0, lit(&l.y2) - 4.0);
    assert!((dx - dy).abs() < 1e-9 && dx > 7.0, "45° の線: {dx} {dy}");
    assert_eq!((dx * 2.0).fract(), 0.0, "グリッドに乗る: {dx}");
    // 図形の移動も斜め 45°
    let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 10, "y2": 12 }"#);
    app.selected = Some(0);
    drag(&mut app, p(7.0, 12.0), p(10.2, 8.6), true);
    let l = &app.recipe.entities[0];
    let (dx, dy) = (lit(&l.x1) - 4.0, lit(&l.y1) - 12.0);
    assert!((dx + dy).abs() < 1e-9 && dx > 2.0, "右上へ 45°: {dx} {dy}");
    // 斜めに固定したまま吸着: 吸着先を 45° の線に下ろした点
    let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 4, "x2": 4, "y2": 4 }, { "id": "b", "type": "line", "x1": 20, "y1": 2, "x2": 15.2, "y2": 15.4 }"#);
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(4.0, 4.0), p(15.0, 15.2), true);
    let l = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&l.x1), lit(&l.y1)), (4.0, 4.0));
    assert!((lit(&l.x2) - 15.3).abs() < 1e-9 && (lit(&l.y2) - 15.3).abs() < 1e-9, "{} {}", lit(&l.x2), lit(&l.y2));
}

#[test]
fn ctrl_locks_moving_a_shape_and_a_point() {
    // 選んだ図形の本体を Ctrl で押してドラッグ: 横だけに動く（2 つ目の選択にはならない）
    let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#);
    app.selected = Some(0);
    drag(&mut app, p(12.0, 12.0), p(15.0, 13.0), true);
    let l = &app.recipe.entities[0];
    assert_eq!((lit(&l.x1), lit(&l.y1), lit(&l.x2), lit(&l.y2)), (7.0, 12.0, 23.0, 12.0));
    assert_eq!(app.selected2, None);
    // 点（端）を Ctrl でドラッグ: 縦だけに動く
    let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#);
    app.selected = Some(0);
    drag(&mut app, p(20.0, 12.0), p(21.0, 4.0), true);
    let l = &app.recipe.entities[0];
    assert_eq!((lit(&l.x2), lit(&l.y2)), (20.0, 4.0));
}

#[test]
fn marquee_shift_click_and_group_move() {
    let shapes = r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
                    { "id": "b", "type": "rect", "x": 10, "y": 4, "w": 4, "h": 4 },
                    { "id": "c", "type": "ellipse", "cx": 18, "cy": 18, "rx": 3, "ry": 2 }"#;
    let mut app = app_with(shapes);
    // 範囲選択: a と b がすっかり入る（c は入らない）
    drag(&mut app, p(1.0, 1.0), p(15.0, 10.0), false);
    assert_eq!(app.selection(), vec![0, 1]);
    // Shift+クリックで c を足し、もう一度で外す
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    drag_with(&mut app, p(21.0, 18.0), p(21.0, 18.0), shift);
    assert_eq!(app.selection(), vec![0, 1, 2]);
    drag_with(&mut app, p(21.0, 18.0), p(21.0, 18.0), shift);
    assert_eq!(app.selection(), vec![0, 1]);
    // まとめて動かす（押した b の動きを a にもそのまま）
    drag(&mut app, p(14.0, 6.0), p(16.0, 9.0), false);
    let (a, b) = (&app.recipe.entities[0], &app.recipe.entities[1]);
    assert_eq!((lit(&a.cx), lit(&a.cy)), (8.0, 9.0));
    assert_eq!((lit(&b.x), lit(&b.y)), (12.0, 7.0));
    assert_eq!(app.selection(), vec![0, 1], "動かしたあとも選択はそのまま");
    // 選んでいる中の 1 つをクリックだけすると、それだけになる
    drag(&mut app, p(8.0, 11.0), p(8.0, 11.0), false);
    assert_eq!(app.selection(), vec![0]);
    // 何もないところをクリックすると選択が外れる
    drag(&mut app, p(1.0, 22.0), p(1.0, 22.0), false);
    assert!(app.selection().is_empty());
}

#[test]
fn group_move_names_each_shape_with_fixed_fields() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
           { "id": "b", "type": "line", "x1": "@a.cx", "y1": 12, "x2": 14, "y2": 12 }"#,
    );
    app.set_selection(&[0, 1], None);
    drag(&mut app, p(6.0, 8.0), p(8.0, 8.0), false);
    let (ok, msg, _) = app.status.clone().expect("知らせが出る");
    assert!(!ok && msg.contains("「b」の x1") && !msg.contains("「a」の"), "{msg}");
    assert_eq!(lit(&app.recipe.entities[1].x2), 16.0, "数値の項目は一緒に動く");
}

#[test]
fn copy_paste_and_delete_several() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
           { "id": "b", "type": "rect", "x": 10, "y": 4, "w": 4, "h": 4 }"#,
    );
    app.set_selection(&[0, 1], None);
    let text = vmon_core::clip::copy_entities(&app.recipe, &app.selection());
    app.paste_text(&text);
    assert_eq!(app.recipe.entities.len(), 4);
    assert_eq!(app.selection(), vec![2, 3], "貼り付けた図形を選ぶ");
    assert_eq!(lit(&app.recipe.entities[2].cx), 7.0, "1 ずらす");
    app.delete_entities(&app.selection());
    assert_eq!(app.recipe.entities.len(), 2);
    assert!(app.selection().is_empty());
    // 図形でない文字を貼っても何も変えない
    app.paste_text("hello");
    assert_eq!(app.recipe.entities.len(), 2);
    assert!(!app.status.as_ref().unwrap().0);
}

#[test]
fn ctrl_click_on_another_shape_still_picks_the_second() {
    let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 }, { "id": "b", "type": "line", "x1": 4, "y1": 18, "x2": 20, "y2": 18 }"#);
    app.selected = Some(0);
    let before = app.recipe.clone();
    drag(&mut app, p(12.0, 18.0), p(12.0, 18.0), true);
    assert_eq!(app.selected2, Some(1));
    assert_eq!(app.recipe, before);
}

#[test]
fn drawing_snaps_to_intersections_and_onto_lines() {
    let shapes = r#"{ "id": "h", "type": "line", "x1": 2, "y1": 10, "x2": 22, "y2": 10 },
                    { "id": "v", "type": "line", "x1": 7.3, "y1": 2, "x2": 7.3, "y2": 22 }"#;
    // 交点から線の上へ
    let mut app = app_with(shapes);
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(7.4, 10.1), p(15.8, 10.2), false);
    let e = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&e.x1), lit(&e.y1)), (7.3, 10.0), "交点");
    assert_eq!((lit(&e.x2), lit(&e.y2)), (15.8, 10.0), "線の上（x はそのまま、y は線に乗る）");
    // 「線・交点にも」を切ると、グリッドに丸める
    let mut app = app_with(shapes);
    app.settings.curve_snap = false;
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(7.4, 10.1), p(15.8, 10.2), false);
    let e = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&e.x1), lit(&e.y1), lit(&e.x2)), (7.5, 10.0, 16.0));
    // Ctrl の固定中は線の上へは吸着しない（固定した向きのまま）
    let mut app = app_with(shapes);
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(12.0, 4.0), p(7.5, 8.6), true);
    let e = app.recipe.entities.last().unwrap();
    let (dx, dy) = (lit(&e.x2) - 12.0, lit(&e.y2) - 4.0);
    assert!((dx.abs() - dy.abs()).abs() < 1e-9 || dx.abs() < 1e-9 || dy.abs() < 1e-9, "{dx} {dy}");
}

#[test]
fn snaps_to_points_of_other_shapes() {
    let base = r#"{ "id": "a", "type": "line", "x1": 2, "y1": 2.7, "x2": 8.3, "y2": 2.7 }, { "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#;
    // 直線の作図は、矩形の角 (14, 16) から始まる（少し外して押しても）
    let mut app = app_with(base);
    app.canvas.tool = Tool::Line;
    drag(&mut app, p(14.2, 15.8), p(20.0, 20.0), false);
    let l = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&l.x1), lit(&l.y1)), (14.0, 16.0));
    // 点のドラッグは、グリッドにない点 (8.3, 2.7) にもちょうど乗る
    let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
    app.selected = Some(2);
    drag(&mut app, p(16.0, 8.0), p(8.45, 2.55), false);
    let b = &app.recipe.entities[2];
    assert_eq!((lit(&b.x2), lit(&b.y2)), (8.3, 2.7));
    // 図形の移動: 円の中心が a の端 (8.3, 2.7) に乗る
    let mut app = app_with(&format!(r#"{base}, {{ "id": "c", "type": "circle", "cx": 18, "cy": 6, "r": 2 }}"#));
    app.selected = Some(2);
    drag(&mut app, p(18.0, 8.0), p(8.4, 4.6), false);
    let c = &app.recipe.entities[2];
    assert_eq!((lit(&c.cx), lit(&c.cy)), (8.3, 2.7));
    // Alt を押している間は吸着しない（グリッドも切れる）
    let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
    app.selected = Some(2);
    drag_with(&mut app, p(16.0, 8.0), p(8.45, 2.55), egui::Modifiers { alt: true, ..Default::default() });
    let b = &app.recipe.entities[2];
    assert!((lit(&b.x2) - 8.3).abs() > 1e-6, "吸着していない");
    // 設定で切ると、グリッドだけ
    let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
    app.selected = Some(2);
    app.settings.object_snap = false;
    drag(&mut app, p(16.0, 8.0), p(8.45, 2.55), false);
    let b = &app.recipe.entities[2];
    assert_eq!((lit(&b.x2), lit(&b.y2)), (8.5, 2.5));
}

#[test]
fn ctrl_locks_polyline_points_to_the_previous_point() {
    let mut app = app_with("");
    app.canvas.tool = Tool::Polyline;
    drag(&mut app, p(4.0, 4.0), p(4.0, 4.0), false);
    drag(&mut app, p(10.0, 6.0), p(10.0, 6.0), true);
    drag(&mut app, p(11.0, 15.0), p(11.0, 15.0), true);
    assert_eq!(app.canvas.clicks, vec![p(4.0, 4.0), p(10.0, 4.0), p(10.0, 15.0)]);
}

#[test]
fn curve_tool_makes_a_smooth_path_and_its_handles_drag() {
    let mut app = app_with("");
    app.canvas.tool = Tool::Curve;
    for q in [p(4.0, 12.0), p(12.0, 4.0), p(20.0, 12.0), p(12.0, 20.0), p(4.0, 12.0)] {
        drag(&mut app, q, q, false);
    }
    finish_click_tool(&mut app);
    let e = app.recipe.entities.last().expect("パスができる").clone();
    assert_eq!(e.kind, "path");
    let sp = &e.paths.as_ref().unwrap()[0];
    assert!(sp.closed, "最初の点に重ねたら閉じる");
    assert_eq!(sp.nodes.len(), 4);
    // なめらか: 上の節点 (12,4) の取っ手は水平（前 (4,12) と次 (20,12) の向き）
    assert_eq!((lit(&sp.nodes[1].ix), lit(&sp.nodes[1].iy), lit(&sp.nodes[1].ox)), (9.3333, 4.0, 14.6667));
    let i = app.recipe.entities.len() - 1;
    assert_eq!(app.selected, Some(i));
    assert!(app.ev.entities[i].as_ref().unwrap().geom.contains(p(12.0, 12.0)));
    // 取っ手をドラッグ
    drag(&mut app, p(14.6667, 4.0), p(16.0, 2.0), false);
    let n1 = &app.recipe.entities[i].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&n1.ox), lit(&n1.oy)), (16.0, 2.0));
    assert_eq!((lit(&n1.ix), lit(&n1.iy)), (9.6148, 5.1926), "なめらかな節点なので、入る側も一直線のまま回る");
    // 節点をドラッグすると取っ手も一緒に動く
    drag(&mut app, p(12.0, 4.0), p(12.0, 6.0), false);
    let n1 = &app.recipe.entities[i].paths.as_ref().unwrap()[0].nodes[1];
    assert_eq!((lit(&Some(n1.y.clone())), lit(&n1.iy), lit(&n1.oy)), (6.0, 7.1926, 4.0));
}

#[test]
fn merging_the_selection_into_a_path_hides_the_originals() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 3 },
           { "id": "b", "type": "line", "x1": 2, "y1": 18, "x2": 20, "y2": 18 },
           { "id": "c", "type": "rect", "x": 14, "y": 2, "w": 6, "h": 6 }"#,
    );
    app.set_selection(&[0, 1], None);
    app.merge_to_path();
    assert_eq!(app.recipe.entities.len(), 4);
    let m = &app.recipe.entities[3];
    assert_eq!((m.kind.as_str(), m.id.as_str()), ("path", "merged1"));
    assert!(app.recipe.entities[0].hidden && app.recipe.entities[1].hidden && !app.recipe.entities[2].hidden);
    assert_eq!(app.selected, Some(3));
    assert!(app.ev.entities[3].as_ref().unwrap().geom.contains(p(10.0, 18.0)), "線の輪郭が入る");
    let (ok, msg, _) = app.status.clone().unwrap();
    assert!(ok && msg.contains("元の 2 個"), "{msg}");
    // 広げた形を足す（元はそのまま）
    app.set_selection(&[2], None);
    app.add_offset_path(1.0, false);
    let g = app.recipe.entities.last().unwrap();
    assert_eq!(g.id, "grown1");
    assert!(!app.recipe.entities[2].hidden);
    assert!(app.ev.entities[4].as_ref().unwrap().geom.contains(p(13.2, 1.2)), "矩形の線（幅 2）の外側からさらに 1");
    app.add_offset_path(-9.0, false);
    assert_eq!(app.recipe.entities.len(), 5, "縮めすぎたら足さない");
    assert!(!app.status.clone().unwrap().0);
}

#[test]
fn circle_and_ellipse_drawing() {
    // 楕円: 中心から角へ
    let mut app = app_with("");
    app.canvas.tool = Tool::Ellipse;
    drag(&mut app, p(12.0, 12.0), p(18.0, 15.0), false);
    let e = app.recipe.entities.last().expect("楕円ができる");
    assert_eq!(e.kind, "ellipse");
    assert_eq!((lit(&e.cx), lit(&e.cy), lit(&e.rx), lit(&e.ry)), (12.0, 12.0, 6.0, 3.0));
    // Ctrl なら円（rx = ry）
    let mut app = app_with("");
    app.canvas.tool = Tool::Ellipse;
    drag(&mut app, p(12.0, 12.0), p(18.0, 15.0), true);
    let e = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&e.rx), lit(&e.ry)), (6.0, 6.0));
    // 円: 斜めにドラッグすると半径は半端、Ctrl ならグリッドの刻み（0.5）
    let mut app = app_with("");
    app.canvas.tool = Tool::Circle;
    drag(&mut app, p(12.0, 12.0), p(15.0, 14.0), true);
    let c = app.recipe.entities.last().unwrap();
    assert_eq!(lit(&c.r), 3.5, "√13 ≈ 3.61 → 3.5");
    // 楕円の角は、ほかの図形の点に吸着する
    let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 2, "y1": 2.7, "x2": 18.3, "y2": 15.2 }"#);
    app.canvas.tool = Tool::Ellipse;
    drag(&mut app, p(12.0, 12.0), p(18.4, 15.1), false);
    let e = app.recipe.entities.last().unwrap();
    assert!((lit(&e.rx) - 6.3).abs() < 1e-9 && (lit(&e.ry) - 3.2).abs() < 1e-9, "{} {}", lit(&e.rx), lit(&e.ry));
}

#[test]
fn star_tool_and_polygon_vertex_rotates() {
    // 星: 中心から外側の頂点へ。角 5 つ、内側の半径は 0.45 倍
    let mut app = app_with("");
    app.canvas.tool = Tool::Star;
    drag(&mut app, p(12.0, 12.0), p(12.0, 2.0), false);
    let e = app.recipe.entities.last().expect("星ができる");
    assert_eq!(e.kind, "polygon");
    assert_eq!((lit(&e.r), lit(&e.sides), lit(&e.inner), lit(&e.rotation)), (10.0, 5.0, 4.5, -90.0));
    assert!(e.id.starts_with("star"), "{}", e.id);
    // 多角形の頂点の点: 動かすと大きさと向きが変わる（スナップ中の向きは 15° 刻み）
    let mut app = app_with(r#"{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": 6, "sides": 6 }"#);
    app.selected = Some(0);
    drag(&mut app, p(12.0, 6.0), p(18.1, 11.6), false);
    let e = &app.recipe.entities[0];
    assert_eq!(lit(&e.rotation), 0.0, "-3.7° → 0°");
    assert_eq!(lit(&e.r), 6.0);
    // 向きが式なら大きさだけ変わる
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "a": -90 },
             "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": 6, "sides": 6, "rotation": "$a" }] }"#,
    )
    .unwrap();
    let mut app = VectorMonApp::with_state(Settings::default(), r);
    app.selected = Some(0);
    drag(&mut app, p(12.0, 6.0), p(16.0, 4.0), false);
    let e = &app.recipe.entities[0];
    assert!(matches!(e.rotation, Some(Num::Expr(_))));
    assert_eq!(lit(&e.r), 9.0, "√(16+64) ≈ 8.94 → 9");
}

#[test]
fn polygon_drawing_snaps_and_ctrl_locks_the_vertex() {
    let rot = |e: &vmon_core::recipe::Entity| lit(&e.rotation);
    // 中心から最初の頂点へ: r は距離、rotation は向き
    let mut app = app_with("");
    app.canvas.tool = Tool::Polygon;
    drag(&mut app, p(12.0, 12.0), p(12.0, 4.0), false);
    let e = app.recipe.entities.last().expect("多角形ができる");
    assert_eq!(e.kind, "polygon");
    assert_eq!((lit(&e.cx), lit(&e.cy), lit(&e.r), rot(e)), (12.0, 12.0, 8.0, -90.0));
    assert_eq!(lit(&e.sides), POLYGON_SIDES as f64);
    // Ctrl: 頂点の向きを 45° 刻みに（(17, 6.5) → 右上 45°）
    let mut app = app_with("");
    app.canvas.tool = Tool::Polygon;
    drag(&mut app, p(12.0, 12.0), p(17.0, 6.5), true);
    let e = app.recipe.entities.last().unwrap();
    assert!((rot(e) + 45.0).abs() < 1e-9, "rotation = {}", rot(e));
    // 頂点はほかの図形の点に吸着する（矩形の角 (14, 16)）
    let mut app = app_with(r#"{ "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#);
    app.canvas.tool = Tool::Polygon;
    drag(&mut app, p(9.0, 13.0), p(14.2, 15.8), false);
    let e = app.recipe.entities.last().unwrap();
    let v0 = vmon_core::geom::polygon_points(p(lit(&e.cx), lit(&e.cy)), lit(&e.r), 6, rot(e), None)[0];
    // 値は小数 4 桁に丸めて書くので、頂点のずれはその分（1e-4 程度）
    assert!(v0.dist(p(14.0, 16.0)) < 1e-3, "頂点 {v0:?}");
    // 中心は、ほかの多角形の中心に吸着する（多角形の中心も吸着先）
    let mut app = app_with(r#"{ "id": "hex", "type": "polygon", "cx": 10.3, "cy": 10.7, "r": 4, "sides": 6 }"#);
    app.canvas.tool = Tool::Polygon;
    drag(&mut app, p(10.4, 10.6), p(10.4, 3.0), false);
    let e = app.recipe.entities.last().unwrap();
    assert_eq!((lit(&e.cx), lit(&e.cy)), (10.3, 10.7));
}

#[test]
fn moving_a_shape_snaps_to_a_polygon_center_and_shift_adjusts_its_radius() {
    // 円を動かすと、中心が多角形の中心に乗る
    let mut app = app_with(
        r#"{ "id": "hex", "type": "polygon", "cx": 10.3, "cy": 10.7, "r": 4, "sides": 6 },
           { "id": "c", "type": "circle", "cx": 18, "cy": 18, "r": 2 }"#,
    );
    app.selected = Some(1);
    drag(&mut app, p(18.0, 20.0), p(10.4, 12.6), false);
    let c = &app.recipe.entities[1];
    assert_eq!((lit(&c.cx), lit(&c.cy)), (10.3, 10.7));
    // Shift: 多角形の半径の点でパラメータを動かす
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "s": 6 },
             "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": "$s", "sides": 6 }] }"#,
    )
    .unwrap();
    let mut app = VectorMonApp::with_state(Settings::default(), r);
    app.selected = Some(0);
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    drag_with(&mut app, p(12.0, 6.0), p(12.0, 3.0), shift);
    match app.recipe.parameters.get("s").unwrap().value {
        Num::Lit(v) => assert!((v - 9.0).abs() < 1e-6, "s = {v}"),
        _ => panic!("数値のまま"),
    }
    assert!(matches!(app.recipe.entities[0].r, Some(Num::Expr(_))), "式は残る");
}

#[test]
fn shift_drag_tells_when_a_parameter_stops_at_its_range() {
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "s": { "value": 6, "min": 1, "max": 7, "step": 0.5 } },
             "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": "$s", "sides": 6 }] }"#,
    )
    .unwrap();
    let mut app = VectorMonApp::with_state(Settings::default(), r);
    app.selected = Some(0);
    drag_with(&mut app, p(12.0, 6.0), p(12.0, 3.0), egui::Modifiers { shift: true, ..Default::default() });
    match app.recipe.parameters.get("s").unwrap().value {
        Num::Lit(v) => assert_eq!(v, 7.0, "max で止まる"),
        _ => panic!(),
    }
    let (ok, msg, _) = app.status.clone().expect("知らせが出る");
    assert!(ok && msg.contains("$s=7（上限）") && msg.contains("範囲を広げられます"), "{msg}");
}

#[test]
fn shift_drag_on_ellipse_points_moves_parameters() {
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "rx": 6, "ry": 3, "a": 0 },
             "entities": [{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": "$rx", "ry": "$ry", "start": "$a", "end": 180 }] }"#,
    )
    .unwrap();
    let mut app = VectorMonApp::with_state(Settings::default(), r);
    app.selected = Some(0);
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    let pv = |app: &VectorMonApp, n: &str| match app.recipe.parameters.get(n).unwrap().value {
        Num::Lit(v) => v,
        _ => f64::NAN,
    };
    // 大きさの点 (18, 15) を (20, 16) へ → rx = 8, ry = 4（式はそのまま）
    drag_with(&mut app, p(18.0, 15.0), p(20.0, 16.0), shift);
    assert_eq!((pv(&app, "rx"), pv(&app, "ry")), (8.0, 4.0));
    assert!(matches!(app.recipe.entities[0].rx, Some(Num::Expr(_))), "式は残る");
    // 始まりの角の点 (20, 12) を楕円の真下 (12, 16) へ → a = 90（角度のパラメータでも届く）
    drag_with(&mut app, p(20.0, 12.0), p(12.0, 16.0), shift);
    assert!((pv(&app, "a") - 90.0).abs() < 0.5, "a = {}", pv(&app, "a"));
}

#[test]
fn arc3_snaps_and_ctrl_locks_the_chord() {
    // 始点は矩形の角 (14, 16) に吸着、通過点はそのまま、終点は Ctrl で始点から横（弦が水平）
    let mut app = app_with(r#"{ "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#);
    app.canvas.tool = Tool::Arc3;
    drag(&mut app, p(14.2, 15.8), p(14.2, 15.8), false);
    drag(&mut app, p(18.0, 12.0), p(18.0, 12.0), false);
    drag(&mut app, p(22.0, 16.5), p(22.0, 16.5), true);
    assert!(app.canvas.clicks.is_empty(), "3 点で確定");
    let a = app.recipe.entities.last().expect("円弧ができる");
    assert_eq!(a.kind, "arc");
    let ev = vmon_core::eval::evaluate(&app.recipe);
    let Ok(ee) = &ev.entities[app.recipe.entities.len() - 1] else { panic!() };
    let (s, e) = (ee.geom.point("start").unwrap(), ee.geom.point("end").unwrap());
    let mut ends = [s, e];
    ends.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert!(ends[0].dist(p(14.0, 16.0)) < 1e-6 && ends[1].dist(p(22.0, 16.0)) < 1e-6, "{ends:?}");
}

#[test]
fn offset_modifier_follows_the_shape() {
    let mut app = app_with(r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 4 }"#);
    app.selected = Some(0);
    app.add_offset_modifier(1.0, true);
    assert_eq!(app.recipe.modifiers.len(), 1);
    assert_eq!(app.recipe.modifiers[0].entities, ["dot"]);
    let grown = |app: &VectorMonApp| app.ev.scene.iter().find(|it| it.copy).map(|it| it.geom.clone()).expect("広げた形");
    // 線幅 2 の円（外側 5）をさらに 1 広げる
    assert!(grown(&app).contains(p(17.8, 12.0)) && !grown(&app).contains(p(18.3, 12.0)));
    // 元の円を大きくすると、広げた形もついてくる
    drag(&mut app, p(16.0, 12.0), p(18.0, 12.0), false);
    assert_eq!(lit(&app.recipe.entities[0].r), 6.0);
    assert!(grown(&app).contains(p(19.8, 12.0)));
}

#[test]
fn adding_a_cut_fills_both_fields_from_the_selection() {
    let mut app = app_with(
        r#"{ "id": "body", "type": "rect", "x": 2, "y": 2, "w": 20, "h": 20 },
           { "id": "tab", "type": "rect", "x": 2, "y": 0, "w": 8, "h": 4 },
           { "id": "badge", "type": "circle", "cx": 18, "cy": 6, "r": 3 }"#,
    );
    // 2 つ以上: いちばん上（並びで最後）の図形が型、ほかが切られる図形（選んだ順によらない）
    app.set_selection(&[2, 0], Some(2));
    app.add_modifier("subtract");
    let m = &app.recipe.modifiers[0];
    assert_eq!((m.entities.clone(), m.cutters.clone()), (vec!["body".to_string()], vec!["badge".to_string()]));
    // 1 つだけ: それを型にして、それより前の図形すべてを切る（entities は書かない）
    app.set_selection(&[2], None);
    app.add_modifier("intersect");
    let m = &app.recipe.modifiers[1];
    assert!(m.entities.is_empty());
    assert_eq!(m.cutters, ["badge"]);
    assert!(app.ev.diagnostics.iter().all(|d| d.level != vmon_core::eval::Level::Error), "{:?}", app.ev.diagnostics);
    // ほかの種類は、選んでいる図形すべてが対象
    app.set_selection(&[0, 1], None);
    app.add_modifier("mirror");
    assert_eq!(app.recipe.modifiers[2].entities, ["body", "tab"]);
}

#[test]
fn unticking_cut_all_before_writes_out_the_targets() {
    let mut app = app_with(
        r#"{ "id": "body", "type": "rect", "x": 2, "y": 2, "w": 20, "h": 20 },
           { "id": "badge", "type": "circle", "cx": 18, "cy": 6, "r": 3 }"#,
    );
    app.set_selection(&[1], None);
    app.add_modifier("subtract");
    // 外すと、今切っている図形を書き出す
    app.set_cut_all_before(0, false);
    assert_eq!(app.recipe.modifiers[0].entities, ["body"]);
    app.set_cut_all_before(0, true);
    assert!(app.recipe.modifiers[0].entities.is_empty());
    // 型がいちばん下で切る相手がないとき: 選んでいる図形（型を除く）を入れる
    app.edit(None, |r| r.modifiers[0].cutters = vec!["body".into()]);
    assert!(app.cut_targets(0).is_empty());
    app.set_selection(&[0, 1], None);
    app.set_cut_all_before(0, false);
    assert_eq!(app.recipe.modifiers[0].entities, ["badge"]);
    // 選んでいる図形もなければ外さない（空のままだと「前の全部」の意味に戻るため）
    app.set_cut_all_before(0, true);
    app.selected = None;
    app.set_cut_all_before(0, false);
    assert!(app.recipe.modifiers[0].entities.is_empty());
    assert!(matches!(&app.status, Some((false, ..))));
}

#[test]
fn shift_click_adds_to_a_selected_cutter() {
    let mut app = app_with(
        r#"{ "id": "body", "type": "rect", "x": 2, "y": 8, "w": 20, "h": 14 },
           { "id": "tab", "type": "rect", "x": 4, "y": 2, "w": 8, "h": 4 }"#,
    );
    app.edit(None, |r| r.modifiers.push(vmon_core::recipe::Modifier { kind: "subtract".into(), cutters: vec!["body".into()], ..Default::default() }));
    app.set_selection(&[0], None);
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    drag_with(&mut app, p(8.0, 2.0), p(8.0, 2.0), shift);
    assert_eq!(app.selection(), [0, 1], "selected {:?} multi {:?}", app.selected, app.multi);
}

#[test]
fn quick_shift_click_adds_to_a_selected_cutter() {
    let mut app = app_with(
        r#"{ "id": "body", "type": "rect", "x": 2, "y": 8, "w": 20, "h": 14 },
           { "id": "tab", "type": "rect", "x": 4, "y": 2, "w": 8, "h": 4 }"#,
    );
    app.edit(None, |r| r.modifiers.push(vmon_core::recipe::Modifier { kind: "subtract".into(), cutters: vec!["body".into()], ..Default::default() }));
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    for moved_first in [false, true] {
        app.set_selection(&[0], None);
        quick_click_with(&mut app, p(8.0, 2.0), moved_first, shift);
        assert_eq!(app.selection(), [0, 1], "moved_first {moved_first}: selected {:?} multi {:?}", app.selected, app.multi);
    }
}

#[test]
fn range_check_waits_until_editing_stops() {
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "parameters": { "len": { "value": 8, "min": 0, "max": 10 } },
             "entities": [{ "id": "bar", "type": "line", "x1": 6, "y1": 12, "x2": "6 + $len", "y2": 12 }] }"#,
    )
    .unwrap();
    let mut app = VectorMonApp::with_state(Settings::default(), r);
    // 初めは待たずに作る
    let (rep, stale) = app.ranges();
    assert!(!stale);
    assert_eq!(rep.issues.len(), 1, "len = 0 で bar が消える");
    // 編集の直後は前の結果のまま（x1 = 7 にすると、len = 0 でも消えなくなる）
    app.edit(None, |r| r.entities[0].x1 = Some(Num::lit(7.0)));
    let (rep, stale) = app.ranges();
    assert!(stale);
    assert_eq!(rep.issues.len(), 1);
    // 止まってしばらくすると作り直す
    std::thread::sleep(crate::app::RANGES_WAIT + std::time::Duration::from_millis(50));
    let (rep, stale) = app.ranges();
    assert!(!stale);
    assert_eq!(rep.issues.len(), 0, "x1 = 7 なら len = 0 でも長さ 1 残るので消えない（作り直した結果）");
}

#[test]
fn keylines_follow_the_live_area() {
    // 24 グリッド・余白 2: 円 20、正方形 18、縦長 16×20、横長 20×16
    let k = keylines(24.0, 24.0, 2.0);
    assert_eq!(k.center, p(12.0, 12.0));
    assert!((k.radius - 10.0).abs() < 1e-9);
    let size = |(a, b): (P, P)| (b.x - a.x, b.y - a.y);
    let close = |(x, y): (f64, f64), (ex, ey): (f64, f64)| (x - ex).abs() < 1e-9 && (y - ey).abs() < 1e-9;
    assert!(close(size(k.square), (18.0, 18.0)));
    assert!(close(size(k.portrait), (16.0, 20.0)));
    assert!(close(size(k.landscape), (20.0, 16.0)));
    assert!((k.square.0.x - 3.0).abs() < 1e-9);
    // 余白なし・余白が大きすぎるときはキャンバス全体が基準
    assert!((keylines(24.0, 24.0, 0.0).radius - 12.0).abs() < 1e-9);
    assert!((keylines(24.0, 24.0, 12.0).radius - 12.0).abs() < 1e-9);
    // 横長のキャンバスでは短い辺が基準で、真ん中に置く
    let k = keylines(32.0, 24.0, 2.0);
    assert_eq!(k.center, p(16.0, 12.0));
    assert!((k.radius - 10.0).abs() < 1e-9);
}

#[test]
fn keylines_are_off_by_default_and_old_settings_still_load() {
    assert!(!Settings::default().show_keylines);
    let old: Settings = serde_json::from_str(r#"{ "show_grid": false }"#).unwrap();
    assert!(!old.show_keylines);
    assert!(!old.show_grid);
}

#[test]
fn adding_a_linear_array_starts_with_three_rows() {
    let mut app = app_with(r#"{ "id": "row", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 }"#);
    app.set_selection(&[0], None);
    app.add_modifier("linear_array");
    let m = &app.recipe.modifiers[0];
    assert_eq!(m.entities, ["row"]);
    assert_eq!((m.count.clone(), m.dx.clone(), m.dy.clone()), (Some(Num::Lit(3.0)), None, Some(Num::Lit(6.0))));
    assert_eq!(app.ev.scene.len(), 3);
    assert!(app.ev.diagnostics.is_empty(), "{:?}", app.ev.diagnostics);
    // 元に戻せる
    app.undo();
    assert!(app.recipe.modifiers.is_empty());
}

#[test]
fn review_preview_shows_what_the_chosen_changes_do() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 4 },
           { "id": "b", "type": "line", "x1": 4, "y1": 20, "x2": 20, "y2": 20 }"#,
    );
    // AI の返答: 円を大きく、線を傾け、線を水平にする拘束を足す（満たしていない）
    let reply = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
        "entities": [{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 8 },
                     { "id": "b", "type": "line", "x1": 4, "y1": 20, "x2": 20, "y2": 17 }],
        "constraints": [{ "type": "horizontal", "a": "b" }] }"#;
    assert!(app.review_text(reply));
    let rv = app.review.as_mut().unwrap();
    assert!(rv.changes.len() >= 3, "{:?}", rv.changes);

    // 何も選ばなければ見た目も数も変わらない
    rv.accept.iter_mut().for_each(|a| *a = false);
    let (b, a, d, s) = rv.preview(&app.recipe, &app.ev, 48);
    assert_eq!(b, a);
    assert!(d.is_some());
    assert_eq!(s.changed.map(|c| c.0), Some(0));
    assert_eq!((s.errors, s.violated), ((0, 0), (0, 0)));

    // 全部選ぶと、絵が変わり、満たしていない拘束が増える
    rv.accept.iter_mut().for_each(|a| *a = true);
    let (_, _, _, s) = rv.preview(&app.recipe, &app.ev, 48);
    let (n, total) = s.changed.unwrap();
    assert!(n > 0 && total == 48 * 48);
    assert_eq!(s.violated, (0, 1), "{s:?}");

    // キャンバスの大きさが変わるときは違いの絵を作らない
    let wide = reply.replace(r#""width": 24"#, r#""width": 32"#);
    app.review = None;
    assert!(app.review_text(&wide));
    let rv = app.review.as_ref().unwrap();
    let (b, a, d, s) = rv.preview(&app.recipe, &app.ev, 48);
    assert_ne!(b.1, a.1);
    assert!(d.is_none() && s.changed.is_none());
}

#[test]
fn align_and_distribute_keep_relations_and_undo() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "rect", "x": 2, "y": 2, "w": 4, "h": 4 },
           { "id": "b", "type": "circle", "cx": 9, "cy": 8, "r": 2 },
           { "id": "c", "type": "line", "x1": 20, "y1": 4, "x2": 22, "y2": 9 }"#,
    );
    let before = app.recipe.clone();
    app.set_selection(&[0, 1, 2], Some(0));
    let shapes = app.selection();
    app.align_shapes(&shapes, vmon_core::align::Edge::Top);
    assert_eq!(app.recipe.constraints.len(), 2);
    assert_eq!(app.ev.entities[1].as_ref().unwrap().value("cy"), Some(4.0));
    app.distribute_shapes(&shapes, true);
    assert!(app.recipe.parameters.get("gap_x").is_some());
    assert_eq!(app.ev.error_count(), 0);
    // それぞれ 1 回の操作として戻せる
    app.undo();
    assert!(app.recipe.parameters.get("gap_x").is_none());
    app.undo();
    assert_eq!(app.recipe, before);

    // 右の欄: 複数選んでいるときに揃えるの欄が出る（描いて落ちないこと）
    let ctx = egui::Context::default();
    for sel in [vec![0], vec![0, 1], vec![0, 1, 2]] {
        app.set_selection(&sel, Some(0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| crate::panels::right_panel(&mut app, ui, &ctx));
        out.textures_delta.clear();
    }
}

#[test]
fn set_variants_show_in_bar_without_touching_the_recipe() {
    let mut app = app_with("");
    app.open_set(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/sets/basic.json"));
    let recipe = app.recipe.clone();
    assert_eq!(app.set.as_ref().unwrap().set.variants.len(), 2);
    let ctx = egui::Context::default();
    let frame = |app: &mut VectorMonApp| {
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0))), ..Default::default() }, |ui| {
            crate::setview::set_bar(app, ui, &ctx);
            crate::setview::variants_window(app, &ctx);
        });
        out.textures_delta.clear();
    };
    app.set.as_mut().unwrap().variants_open = true;
    for k in [None, Some(0), Some(1), None] {
        app.set.as_mut().unwrap().preview_variant = k;
        for _ in 0..5 {
            frame(&mut app);
        }
    }
    // 見るだけでは、レシピもセットも変わらない
    assert_eq!(app.recipe, recipe);
    assert!(!app.dirty && !app.set.as_ref().unwrap().any_dirty());
}

/// 使い方（docs/manual.md）の 3 章のとおりに作ると、書いてある形になる。
#[test]
fn manual_first_icon_works_as_written() {
    let mut app = VectorMonApp::with_state(Settings::default(), Recipe::default());
    for (tool, a, b) in [(Tool::Circle, p(12.0, 12.0), p(21.0, 12.0)), (Tool::Line, p(12.0, 8.0), p(12.0, 16.0)), (Tool::Line, p(8.0, 12.0), p(16.0, 12.0))] {
        app.canvas.tool = tool;
        drag(&mut app, a, b, false);
        assert!(app.canvas.tool == Tool::Select);
    }
    let text = include_str!("../../../../docs/manual.md").replace("\r\n", "\n");
    let json = text.split("```json\n").nth(1).unwrap().split("```").next().unwrap();
    let want = Recipe::from_json_str(json).unwrap();
    let ids: Vec<&str> = app.recipe.entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["circle1", "line1", "line2"]);
    let ev = vmon_core::evaluate(&want);
    for (i, e) in want.entities.iter().enumerate() {
        for k in e.field_keys() {
            assert_eq!(app.ev.entities[i].as_ref().unwrap().value(&k), ev.entities[i].as_ref().unwrap().value(&k), "{}.{k}", e.id);
        }
    }
}

/// 揃えた図形をドラッグしても（ドラッグ後に拘束を解く）、相手は大きさを変えずに位置だけついてくる。
#[test]
fn dragging_an_aligned_shape_moves_the_others_without_resizing() {
    for id in ["box", "dot"] {
        let mut app = app_with(
            r#"{ "id": "box", "type": "rect", "x": 4, "y": 4, "w": 6, "h": 4 },
               { "id": "dot", "type": "circle", "cx": 9, "cy": 12, "r": 2 },
               { "id": "bar", "type": "line", "x1": 5, "y1": 19, "x2": 18, "y2": 19 }"#,
        );
        app.settings.object_snap = false;
        app.align_shapes(&[0, 1, 2], vmon_core::align::Edge::Left);
        assert!(app.settings.auto_solve);
        let i = app.recipe.entity_index(id).unwrap();
        app.set_selection(&[i], None);
        let from = if id == "box" { p(7.0, 4.0) } else { p(6.0, 10.0) };
        drag(&mut app, from, p(from.x + 2.0, from.y), false);
        let v = |i: usize, k: &str| app.ev.entities[i].as_ref().unwrap().value(k).unwrap();
        let got = [v(0, "x"), v(0, "w"), v(1, "cx"), v(1, "r"), v(2, "x1"), v(2, "x2")];
        assert_eq!(got, [6.0, 6.0, 8.0, 2.0, 6.0, 19.0], "{id} を動かしたとき");
    }
}

/// Ctrl+A は見えている図形だけを選び、入力欄にカーソルがあるときは何もしない。中央へはまとめて動く。
#[test]
fn select_all_then_center_keeps_the_layout() {
    let mut app = app_with(
        r#"{ "id": "a", "type": "circle", "cx": 4, "cy": 5, "r": 2 },
           { "id": "h", "type": "circle", "cx": 1, "cy": 1, "r": 1, "hidden": true },
           { "id": "g", "type": "line", "x1": 0, "y1": 0, "x2": 1, "y2": 0, "construction": true },
           { "id": "b", "type": "rect", "x": 8, "y": 3, "w": 4, "h": 6 }"#,
    );
    let press = |app: &mut VectorMonApp, focus: bool| {
        let ctx = egui::Context::default();
        let mut text = "abc".to_string();
        for frame in 0..3 {
            let mut input = egui::RawInput::default();
            if frame == 2 {
                input.events.push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
                input.events.push(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND });
            }
            let mut out = ctx.run_ui(input, |ui| {
                app.shortcuts(&ctx);
                let r = ui.text_edit_singleline(&mut text);
                if focus {
                    r.request_focus();
                }
            });
            out.textures_delta.clear();
        }
    };
    press(&mut app, true);
    assert!(app.selection().is_empty());
    app.settings.show_construction = false;
    press(&mut app, false);
    assert_eq!(app.selection(), [0, 3]);
    assert!(app.canvas.tool == Tool::Select);
    app.center_shapes(&[0, 3], true);
    app.center_shapes(&[0, 3], false);
    let v = |app: &VectorMonApp, i: usize, k: &str| app.ev.entities[i].as_ref().unwrap().value(k).unwrap();
    assert_eq!([v(&app, 0, "cx"), v(&app, 3, "x"), v(&app, 0, "cy"), v(&app, 3, "y")], [9.0, 13.0, 11.0, 9.0]);
    assert_eq!(v(&app, 1, "cx"), 1.0);
    app.undo();
    app.undo();
    assert_eq!(v(&app, 0, "cx"), 4.0);
    app.settings.show_construction = true;
    app.select_all();
    assert_eq!(app.selection().len(), 3);
}

#[test]
fn deleting_all_shapes_takes_their_modifiers_and_undoes_at_once() {
    let mut app = app_with(r#"{ "id": "a", "type": "circle", "cx": 8, "cy": 8, "r": 3 }, { "id": "b", "type": "circle", "cx": 9, "cy": 9, "r": 2 }"#);
    app.edit(None, |r| r.modifiers.push(serde_json::from_str(r#"{ "type": "subtract", "entities": [], "cutters": ["b"] }"#).unwrap()));
    let before = app.recipe.clone();
    app.delete_entities(&[0, 1]);
    assert!(app.recipe.entities.is_empty() && app.recipe.modifiers.is_empty());
    assert_eq!(app.ev.error_count(), 0);
    app.undo();
    assert!(app.recipe == before);
}
