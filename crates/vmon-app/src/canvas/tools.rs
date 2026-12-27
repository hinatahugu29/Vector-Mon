//! 作図ツールの補助（固定・吸着・確定）。

use super::*;

/// クリックで点を置くツールで、Ctrl の固定の元になる点（折れ線は前の点、3 点円弧は始点: 弦が縦・横・45° になる）。
pub(super) fn lock_origin(tool: Tool, clicks: &[P]) -> Option<P> {
    match tool {
        Tool::Arc3 => clicks.first().copied(),
        _ => clicks.last().copied(),
    }
}

/// 固定した向きの補助線（`o` を通る、キャンバスいっぱいの破線）。
pub(super) fn draw_guide(painter: &egui::Painter, view: &View, rect: Rect, o: P, dir: P) {
    let s = view.to_screen(o);
    let v = vec2(dir.x as f32, dir.y as f32) * (rect.width() + rect.height());
    painter.with_clip_rect(rect).extend(Shape::dashed_line(&[s - v, s + v], Stroke::new(1.0, ACCENT), 6.0, 4.0));
}

/// `q` を、`o` を通り向き `dir`（単位ベクトル）の線に下ろした点。
pub(super) fn onto_line(o: P, dir: P, q: P) -> P {
    let t = (q.x - o.x) * dir.x + (q.y - o.y) * dir.y;
    p(o.x + dir.x * t, o.y + dir.y * t)
}

/// 点への吸着の届く範囲（画面のピクセル）。
pub(super) const SNAP_PX: f64 = 8.0;
/// 多角形ツールで作る辺の数（図形の既定と同じ。あとからインスペクタで変える）。
pub(super) const POLYGON_SIDES: usize = 6;

/// 作図の点: 吸着先が近ければそこ、なければグリッド。`lock_from` があれば、その点から縦・横・45° に固定する
/// （吸着先は固定した線に下ろした点になる）。
/// 範囲（a, b の矩形）にすっかり入る図形（複製や、表示していない補助線は除く）。
pub(super) fn entities_in_rect(ev: &Evaluation, a: P, b: P, show_construction: bool) -> Vec<usize> {
    let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
    let mut inside: Vec<(usize, bool)> = Vec::new();
    for item in ev.scene.iter().filter(|s| !s.copy && (!s.construction || show_construction)) {
        let ok = item.geom.flatten(0.05).iter().flat_map(|(pts, _)| pts.iter()).all(|q| {
            let q = item.transform.apply(*q);
            (x0..=x1).contains(&q.x) && (y0..=y1).contains(&q.y)
        });
        match inside.iter_mut().find(|(e, _)| *e == item.entity) {
            Some(slot) => slot.1 &= ok,
            None => inside.push((item.entity, ok)),
        }
    }
    let mut v: Vec<usize> = inside.into_iter().filter(|(_, ok)| *ok).map(|(e, _)| e).collect();
    v.sort_unstable();
    v
}

/// `lock_from` があるとき（Ctrl の固定中）は、線の上への吸着は使わない（固定した線に下ろすと線から外れるため）。
pub(super) fn place_point(world: P, grid: Option<f64>, targets: &SnapScene, tol: f64, lock_from: Option<P>) -> (P, Option<SnapTarget>) {
    let hit = targets.find(world, tol).filter(|t| lock_from.is_none() || t.kind != SnapKind::OnCurve);
    let mut q = match &hit {
        Some(t) => t.pos,
        None => p(snap_v(world.x, grid), snap_v(world.y, grid)),
    };
    if let Some(l) = lock_from {
        q = lock_angle(l, q, if hit.is_some() { None } else { grid }).0;
    }
    (q, hit)
}

/// 吸着した点の印（輪と、どの点か）。
/// 点は輪、交点は ×、線の上は ◇。
pub(super) fn draw_snap(painter: &egui::Painter, view: &View, t: &SnapTarget) {
    let s = view.to_screen(t.pos);
    let st = Stroke::new(2.0, SNAP_COLOR);
    match t.kind {
        SnapKind::Point => {
            painter.circle_stroke(s, 7.0, st);
        }
        SnapKind::Intersection => {
            painter.line_segment([s + vec2(-6.0, -6.0), s + vec2(6.0, 6.0)], st);
            painter.line_segment([s + vec2(-6.0, 6.0), s + vec2(6.0, -6.0)], st);
        }
        SnapKind::OnCurve => {
            let d = [vec2(0.0, -7.0), vec2(7.0, 0.0), vec2(0.0, 7.0), vec2(-7.0, 0.0)];
            painter.add(Shape::closed_line(d.iter().map(|v| s + *v).collect(), st));
        }
    }
    painter.text(s + vec2(10.0, 8.0), egui::Align2::LEFT_TOP, &t.label, egui::FontId::monospace(11.0), SNAP_COLOR);
}

pub(super) const SNAP_COLOR: Color32 = Color32::from_rgb(52, 211, 153);

pub(super) fn snap_v(v: f64, step: Option<f64>) -> f64 {
    snap(v, step)
}

/// ペンで置いた節点からパスを作る（`closed` なら閉じる）。
pub fn finish_pen(app: &mut VectorMonApp, closed: bool) {
    let mut nodes = std::mem::take(&mut app.canvas.pen);
    nodes.dedup_by(|b, a| {
        // 同じ位置に続けて置いた節点（ダブルクリックの 2 回目など）は 1 つに（取っ手は先のものを残す）
        let same = a.0.dist(b.0) < 1e-9;
        if same && a.2.is_none() {
            a.2 = b.2;
        }
        same
    });
    app.canvas.drag = None;
    if nodes.len() < 2 {
        app.set_status(false, "ペンは節点を 2 つ以上置いてください（ダブルクリック・Enter で確定）");
        return;
    }
    let id = app.recipe.fresh_id("path");
    let e = vmon_core::edit::pen_path_entity(id.clone(), &nodes, closed);
    app.edit(None, |r| r.entities.push(e));
    app.selected2 = None;
    app.selected = Some(app.recipe.entities.len() - 1);
    app.canvas.tool = Tool::Select;
    app.set_status(true, format!("パス「{id}」を追加しました（節点 {}{}）", nodes.len(), if closed { "・閉じた形" } else { "" }));
}

/// 折れ線・3 点円弧のツールで置いた点から図形を作る（足りなければ何もしない）。
pub fn finish_click_tool(app: &mut VectorMonApp) {
    let pts = std::mem::take(&mut app.canvas.clicks);
    let e = match app.canvas.tool {
        Tool::Polyline => {
            let mut pts = pts;
            pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
            if pts.len() < 2 {
                app.set_status(false, "折れ線は 2 点以上置いてください（ダブルクリック・Enter で確定）");
                return;
            }
            // 最後の点を最初の点に重ねたら閉じた折れ線
            let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
            if closed {
                pts.pop();
            }
            let id = app.recipe.fresh_id("polyline");
            let mut e = Entity::new_default("polyline", id);
            e.points = Some(pts.iter().map(|q| [Num::lit(q.x), Num::lit(q.y)]).collect());
            e.closed = closed;
            e
        }
        Tool::Curve => {
            let mut pts = pts;
            pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
            if pts.len() < 2 {
                app.set_status(false, "曲線は 2 点以上置いてください（ダブルクリック・Enter で確定）");
                return;
            }
            let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
            if closed {
                pts.pop();
            }
            let id = app.recipe.fresh_id("path");
            vmon_core::edit::smooth_path_entity(id, &pts, closed)
        }
        Tool::Arc3 => {
            let [a, m, b] = [pts[0], pts[1], pts[2]];
            let Some((c, r, start, end)) = vmon_core::geom::arc_through(a, m, b) else {
                app.set_status(false, "3 点が一直線上にあるため円弧を作れません");
                return;
            };
            let id = app.recipe.fresh_id("arc");
            let mut e = Entity::new_default("arc", id);
            e.cx = Some(Num::lit(c.x));
            e.cy = Some(Num::lit(c.y));
            e.r = Some(Num::lit(r));
            e.start = Some(Num::lit(start));
            e.end = Some(Num::lit(end));
            e
        }
        _ => return,
    };
    let id = e.id.clone();
    app.edit(None, |r| r.entities.push(e));
    app.selected2 = None;
    app.selected = Some(app.recipe.entities.len() - 1);
    app.canvas.tool = Tool::Select;
    app.set_status(true, format!("図形「{id}」を追加しました"));
}

