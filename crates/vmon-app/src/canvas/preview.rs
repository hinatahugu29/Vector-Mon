//! 作図の途中（プレビュー・置いた点・ペンの節点・範囲選択の枠・2 つ目の選択）の表示。

use super::*;

pub(super) fn draw_in_progress(app: &VectorMonApp, ui: &egui::Ui, rect: Rect, painter: &egui::Painter, view: &View, tol: f64) {
    // 作図中のプレビュー
    if let Some(Drag::Create { kind, a, b }) = &app.canvas.drag {
        let g = match *kind {
            "line" => Geom::Line { a: *a, b: *b },
            "rect" => Geom::Rect { x: a.x.min(b.x), y: a.y.min(b.y), w: (b.x - a.x).abs(), h: (b.y - a.y).abs(), r: 0.0 },
            "ellipse" => Geom::Ellipse { c: *a, rx: (b.x - a.x).abs(), ry: (b.y - a.y).abs() },
            "polygon" => Geom::Polyline { pts: vmon_core::geom::polygon_points(*a, a.dist(*b), POLYGON_SIDES, (b.y - a.y).atan2(b.x - a.x).to_degrees(), None), closed: true },
            "star" => {
                let r = a.dist(*b);
                let pts = vmon_core::geom::polygon_points(*a, r, STAR_SIDES, (b.y - a.y).atan2(b.x - a.x).to_degrees(), Some(r * STAR_INNER));
                Geom::Polyline { pts, closed: true }
            }
            _ => Geom::Circle { c: *a, r: a.dist(*b) },
        };
        for (pts, closed) in g.flatten(tol) {
            let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(*q)).collect();
            if closed && let Some(f) = sp.first().copied() {
                sp.push(f);
            }
            painter.add(Shape::line(sp, Stroke::new(1.5, ACCENT)));
        }
        painter.text(
            view.to_screen(*b) + vec2(10.0, 10.0),
            egui::Align2::LEFT_TOP,
            format!(
                "{} , {}{}",
                vmon_core::recipe::fmt_num(b.x),
                vmon_core::recipe::fmt_num(b.y),
                match *kind {
                    "line" => "（Ctrl で縦横・45°）",
                    "rect" => "（Ctrl で正方形）",
                    "circle" => "（Ctrl で半径をグリッドの刻みに）",
                    "ellipse" => "（Ctrl で円に）",
                    "polygon" => "（Ctrl で頂点を縦横・45° に）",
                    "star" => "（Ctrl で頂点を縦横・45° に。内側の半径はあとで点で動かせます）",
                    _ => "",
                }
            ),
            egui::FontId::monospace(12.0),
            ACCENT,
        );
    }

    // 折れ線・3 点円弧の途中（置いた点とカーソルまで）
    if app.canvas.tool.is_click_tool() && !app.canvas.clicks.is_empty() {
        let alt0 = ui.input(|i| i.modifiers.alt);
        let snap0 = if alt0 || app.settings.snap <= 0.0 { None } else { Some(app.settings.snap) };
        let mut pts = app.canvas.clicks.clone();
        if let Some(w) = app.canvas.hover_world {
            let targets = if !alt0 && app.settings.object_snap { snap_scene(&app.recipe, &app.ev, None, app.settings.show_construction, app.settings.curve_snap) } else { SnapScene::default() };
            // Ctrl: 縦・横・45° に固定（折れ線は前の点から、3 点円弧は始点から）
            let from = if ui.input(|i| i.modifiers.command) { lock_origin(app.canvas.tool, &app.canvas.clicks) } else { None };
            let (q, hit) = place_point(w, snap0, &targets, SNAP_PX / view.scale as f64, from);
            if let Some(o) = from {
                draw_guide(painter, view, rect, o, lock_angle(o, q, None).1);
            }
            if let Some(t) = &hit {
                draw_snap(painter, view, t);
            }
            pts.push(q);
        }
        let g = match (app.canvas.tool, pts.len()) {
            (Tool::Arc3, 3) => vmon_core::geom::arc_through(pts[0], pts[1], pts[2]).map(|(c, r, start, end)| Geom::Arc { c, r, start, end }),
            (Tool::Curve, _) => {
                // 最初の点に重ねたら閉じた曲線
                let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
                vmon_core::geom::smooth_geom(if closed { &pts[..pts.len() - 1] } else { &pts }, closed)
            }
            _ => Some(Geom::Polyline { pts: pts.clone(), closed: false }),
        };
        if let Some(g) = g {
            for (q, _) in g.flatten(tol) {
                painter.add(Shape::line(q.iter().map(|q| view.to_screen(*q)).collect(), Stroke::new(1.5, ACCENT)));
            }
        }
        for q in &app.canvas.clicks {
            painter.circle_filled(view.to_screen(*q), 3.5, ACCENT);
        }
        let hint = match app.canvas.tool {
            Tool::Arc3 => ["始点", "通過点（Ctrl で始点から縦横・45°）", "終点（Ctrl で弦を縦横・45°）"].get(app.canvas.clicks.len()).copied().unwrap_or(""),
            _ => "ダブルクリック・Enter で確定 / 最初の点で閉じる / Esc で取り消し / Ctrl で縦横・45° に固定",
        };
        if let Some(w) = app.canvas.hover_world {
            painter.text(view.to_screen(w) + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, hint, egui::FontId::proportional(12.0), ACCENT);
        }
    }
    // ペンで置いた節点（と、最後の節点からカーソルまで）
    if app.canvas.tool == Tool::Pen && !app.canvas.pen.is_empty() {
        let mut nodes = app.canvas.pen.clone();
        if !matches!(app.canvas.drag, Some(Drag::Pen { .. }))
            && let Some(w) = app.canvas.hover_world
        {
            nodes.push((w, None, None));
        }
        let mut segs = Vec::new();
        vmon_core::geom::bezier_segs(&nodes, false, &mut segs);
        let g = Geom::Path { start: nodes[0].0, segs, closed: false, base: Box::new(Geom::Polyline { pts: vec![nodes[0].0], closed: false }) };
        for (q, _) in g.flatten(tol) {
            painter.add(Shape::line(q.iter().map(|q| view.to_screen(*q)).collect(), Stroke::new(1.5, ACCENT)));
        }
        for (q, hi, ho) in &app.canvas.pen {
            for h in [hi, ho].into_iter().flatten() {
                painter.line_segment([view.to_screen(*q), view.to_screen(*h)], Stroke::new(1.0, ACCENT.gamma_multiply(0.7)));
                painter.circle_filled(view.to_screen(*h), 3.0, Color32::WHITE);
            }
            painter.rect_filled(Rect::from_center_size(view.to_screen(*q), Vec2::splat(7.0)), 1.0, ACCENT);
        }
        if let Some(w) = app.canvas.hover_world {
            let hint = if app.canvas.pen.len() >= 2 && view.to_screen(app.canvas.pen[0].0).distance(view.to_screen(w)) <= 8.0 {
                "押すと閉じて確定"
            } else {
                "クリックで角 / 押してドラッグで曲線 / ダブルクリック・Enter で確定 / 最初の節点で閉じる / Esc で取り消し"
            };
            painter.text(view.to_screen(w) + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, hint, egui::FontId::proportional(12.0), ACCENT);
        }
    }
    // 範囲選択の枠
    if let Some(Drag::Marquee { a, b, .. }) = &app.canvas.drag {
        let r = Rect::from_two_pos(view.to_screen(*a), view.to_screen(*b));
        painter.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.08));
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
    }
    // 2 つ目の選択（関係を付ける相手）
    if let Some(j) = app.selected2 {
        let col = Color32::from_rgb(167, 139, 250);
        for item in app.ev.scene.iter().filter(|s| s.entity == j && !s.copy) {
            for (pts, closed) in item.geom.flatten(tol) {
                let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(item.transform.apply(*q))).collect();
                if closed && let Some(f) = sp.first().copied() {
                    sp.push(f);
                }
                painter.add(Shape::line(sp, Stroke::new(2.5, col)));
            }
        }
    }

}
