//! キャンバスのマウス操作（押す・動かす・離す、作図・ドラッグ・範囲選択）。

use super::*;

/// 表示の側で決めた、マウス操作に要るもの。
pub(super) struct Mouse<'a> {
    pub panning: bool,
    pub space: bool,
    pub primary_down: bool,
    pub rect: Rect,
    pub hover: Option<Pos2>,
    pub hovered_handle: &'a Option<Handle>,
}

pub(super) fn handle_mouse(app: &mut VectorMonApp, ui: &mut egui::Ui, response: &egui::Response, view: &View, painter: &egui::Painter, m: Mouse<'_>) {
    let Mouse { panning, space, primary_down, rect, hover, hovered_handle } = m;
    // ---- マウス操作 ----
    if panning || space {
        return;
    }
    let alt = ui.input(|i| i.modifiers.alt);
    let snap = if alt || app.settings.snap <= 0.0 { None } else { Some(app.settings.snap) };
    // 点への吸着（Alt で切れる）。作図ではすべての図形の点、ドラッグでは動かしている図形を除いた点
    let osnap = !alt && app.settings.object_snap;
    let show_c = app.settings.show_construction;
    let stol = SNAP_PX / view.scale as f64;
    let curves = app.settings.curve_snap;
    let draw_targets = if osnap && app.canvas.tool != Tool::Select { snap_scene(&app.recipe, &app.ev, None, show_c, curves) } else { SnapScene::default() };
    // 作図ツールで、まだ押していないときも吸着先を示す
    if app.canvas.drag.is_none()
        && !(app.canvas.tool.is_click_tool() && !app.canvas.clicks.is_empty())
        && let Some(w) = app.canvas.hover_world
        && let Some(t) = draw_targets.find(w, stol)
    {
        draw_snap(painter, view, &t);
    }
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if pressed && response.hovered() && let Some(hp) = hover {
        app.canvas.param_mode = false;
        let world = view.to_world(hp);
        let ctrl = ui.input(|i| i.modifiers.command);
        // 節点の選択は、節点（か取っ手）を押したときだけ残す
        app.canvas.node_sel = None;
        if app.canvas.tool == Tool::Pen {
            let from = if ctrl { app.canvas.pen.last().map(|n| n.0) } else { None };
            let q = place_point(world, snap, &draw_targets, stol, from).0;
            let near_first = app.canvas.pen.len() >= 2 && view.to_screen(app.canvas.pen[0].0).distance(hp) <= 8.0;
            if near_first {
                finish_pen(app, true);
            } else if !app.canvas.pen.last().is_some_and(|l| l.0.dist(q) < 1e-9) {
                // （ダブルクリックの 2 回目は同じ点なので足さない）
                app.canvas.pen.push((q, None, None));
                app.canvas.drag = Some(Drag::Pen { idx: app.canvas.pen.len() - 1, press: hp });
            }
        } else if app.canvas.tool.is_click_tool() {
            let from = if ctrl { lock_origin(app.canvas.tool, &app.canvas.clicks) } else { None };
            let q = place_point(world, snap, &draw_targets, stol, from).0;
            // ダブルクリックの 2 回目は同じ点なので足さない（確定は下の double_clicked で）
            if !app.canvas.clicks.last().is_some_and(|l| l.dist(q) < 1e-9) {
                app.canvas.clicks.push(q);
            }
            if app.canvas.tool == Tool::Arc3 && app.canvas.clicks.len() >= 3 {
                finish_click_tool(app);
            }
        } else if ctrl
            && app.canvas.tool == Tool::Select
            && app.selected.is_some()
            && !hovered_handle.as_ref().is_some_and(|h| Some(h.entity) == app.selected)
            && hit_test(&app.ev, world, 6.0 / view.scale as f64, app.settings.show_construction) != app.selected
        {
            // （選んでいる図形の点・本体を Ctrl で押したときは、下の軸固定のドラッグにする）
            // Ctrl+クリック: 2 つ目の図形（関係を付ける相手）
            let tol = 6.0 / view.scale as f64;
            let hit = hit_test(&app.ev, world, tol, app.settings.show_construction);
            app.selected2 = hit.filter(|h| Some(*h) != app.selected);
        } else if let Some(kind) = app.canvas.tool.kind() {
            let a = place_point(world, snap, &draw_targets, stol, None).0;
            app.canvas.drag = Some(Drag::Create { kind, a, b: a });
        } else if let Some(h) = hovered_handle.clone() {
            if let HandleKind::Node { s, n } | HandleKind::Ctrl { s, n, .. } = h.kind {
                app.canvas.node_sel = Some((h.entity, s, n));
            }
            app.canvas.drag = Some(Drag::Handle {
                handle: h,
                start: app.recipe.clone(),
                start_ev: app.ev.clone(),
                press: hp,
                moved: false,
                last: DragResult::default(),
            });
        } else {
            let tol = 6.0 / view.scale as f64;
            let hit = hit_test(&app.ev, world, tol, app.settings.show_construction);
            let shift_key = ui.input(|i| i.modifiers.shift);
            let sel = app.selection();
            if let Some(entity) = hit {
                // Shift: 動かさずに離したら選択に足す・外す（動かしたら式のパラメータ調整）
                // まとめて選んでいる図形を押したら、まとめて動かす
                let group = if !shift_key && sel.len() > 1 && sel.contains(&entity) {
                    sel.iter().copied().filter(|&j| j != entity).collect()
                } else {
                    if !shift_key {
                        app.selected = Some(entity);
                    }
                    Vec::new()
                };
                if !shift_key {
                    app.selected2 = None;
                }
                app.canvas.drag = Some(Drag::Body {
                    entity,
                    start_world: world,
                    start: app.recipe.clone(),
                    start_ev: app.ev.clone(),
                    press: hp,
                    moved: false,
                    last: DragResult::default(),
                    group,
                    toggle: shift_key,
                });
            } else {
                if !shift_key {
                    app.selected = None;
                    app.selected2 = None;
                }
                app.canvas.drag = Some(Drag::Marquee { a: world, b: world, add: shift_key });
            }
        }
    }

    if matches!(app.canvas.tool, Tool::Polyline | Tool::Curve) && response.double_clicked() && app.canvas.clicks.len() >= 2 {
        finish_click_tool(app);
    }
    if app.canvas.tool == Tool::Pen && response.double_clicked() && app.canvas.pen.len() >= 2 {
        finish_pen(app, false);
    }

    if primary_down {
        app.canvas.param_mode |= app.canvas.param_lock || ui.input(|i| i.modifiers.shift);
        let shift = app.canvas.param_mode;
        // Ctrl: 動きを縦・横・45° の斜めのいちばん近い向きに固定する（その向きの補助線を出す）
        let lock = ui.input(|i| i.modifiers.command);
        let mut guide: Option<(P, P)> = None;
        let mut snapped: Option<SnapTarget> = None;
        if let (Some(drag), Some(pos)) = (app.canvas.drag.as_mut(), ui.input(|i| i.pointer.interact_pos())) {
            let world = view.to_world(pos);
            let mut param_msg: Option<(bool, String)> = None;
            // Shift: 代表点の式が依存しているパラメータを動かす（式は残す）
            let mut by_params = |r: &mut Recipe, start: &Recipe, entity: usize, name: &str, to: P, last: &mut DragResult| {
                *last = DragResult::default();
                match drag_params(r, start, entity, name, to) {
                    Ok(ch) => {
                        // 範囲（min・max）の端で止まったパラメータには印を付ける
                        let mut at_edge = false;
                        let s: Vec<String> = ch
                            .iter()
                            .map(|(n, v)| {
                                let edge = r.parameters.get(n).and_then(|p| {
                                    if p.max == Some(*v) {
                                        Some("（上限）")
                                    } else if p.min == Some(*v) {
                                        Some("（下限）")
                                    } else {
                                        None
                                    }
                                });
                                at_edge |= edge.is_some();
                                format!("${n}={}{}", vmon_core::recipe::fmt_num(*v), edge.unwrap_or(""))
                            })
                            .collect();
                        let tail = if at_edge { " — 範囲の端です。パラメータの値の欄に入力すると範囲を広げられます" } else { "" };
                        param_msg = Some((true, if s.is_empty() { "パラメータ調整: 変化なし".into() } else { format!("パラメータ調整: {}{tail}", s.join(", ")) }));
                    }
                    Err(m) => param_msg = Some((false, m)),
                }
            };
            let new_recipe = match drag {
                Drag::Handle { handle, start, start_ev, press, moved, last } => {
                    *moved |= press.distance(pos) > 2.0;
                    if !*moved {
                        None
                    } else {
                        let mut r = start.clone();
                        let world = if lock {
                            let pw = view.to_world(*press);
                            let (lw, dir) = lock_angle(pw, world, None);
                            guide = Some((handle.pos, dir));
                            p(handle.pos.x + lw.x - pw.x, handle.pos.y + lw.y - pw.y)
                        } else {
                            world
                        };
                        // ほかの図形の点へ吸着（固定中は、吸着先を固定した線に下ろした点）
                        let mut step = snap;
                        let mut world = world;
                        if osnap {
                            let targets = snap_scene(start, start_ev, Some(handle.entity), show_c, curves);
                            // 固定中は線の上への吸着は使わない（固定した線に下ろすと線から外れるため）
                            if let Some(t) = targets.find(world, stol).filter(|t| guide.is_none() || t.kind != SnapKind::OnCurve) {
                                world = match guide {
                                    Some((o, dir)) => onto_line(o, dir, t.pos),
                                    None => t.pos,
                                };
                                step = None;
                                snapped = Some(t);
                            }
                        }
                        // Alt: なめらかな節点の取っ手を、反対側と切り離して片方だけ動かす
                        let mut h = handle.clone();
                        if alt && let HandleKind::Ctrl { mirror, .. } = &mut h.kind {
                            *mirror = false;
                        }
                        if shift {
                            by_params(&mut r, start, handle.entity, &handle.name, world, last);
                        } else {
                            *last = drag_handle(&mut r, start_ev, &h, world, step);
                        }
                        Some(r)
                    }
                }
                Drag::Create { kind, a, b } => {
                    // Ctrl の固定をする作図では、線の上への吸着は使わない
                    let fixes = lock && matches!(*kind, "line" | "polygon" | "star");
                    let (q, hit) = place_point(world, snap, &draw_targets, stol, if fixes { Some(*a) } else { None });
                    *b = q;
                    snapped = hit;
                    if lock {
                        match *kind {
                            // 直線・多角形の頂点は縦・横・45°、矩形・楕円は正方形・円
                            "line" | "polygon" | "star" => {
                                let (q, dir) = lock_angle(*a, *b, if snapped.is_some() { None } else { snap });
                                *b = q;
                                guide = Some((*a, dir));
                            }
                            "rect" | "ellipse" => *b = square_corner(*a, *b),
                            // 円は半径をグリッドの刻みに（吸着より優先）
                            "circle" => {
                                let step = if app.settings.snap > 0.0 { app.settings.snap } else { 1.0 };
                                let q = round_radius(*a, *b, step);
                                if q.dist(*b) > 1e-9 {
                                    snapped = None;
                                }
                                *b = q;
                            }
                            _ => {}
                        }
                    }
                    None
                }
                Drag::Marquee { b, .. } => {
                    *b = world;
                    None
                }
                Drag::Pen { idx, press } => {
                    // 押した位置から離れたら取っ手を引き出す（反対側は点対称）
                    if press.distance(pos) > 3.0
                        && let Some(n) = app.canvas.pen.get_mut(*idx)
                    {
                        let q = p(snap_v(world.x, snap), snap_v(world.y, snap));
                        n.2 = Some(q);
                        n.1 = Some(n.0.add(n.0.sub(q)));
                    }
                    None
                }
                Drag::Body { entity, start_world, start, start_ev, press, moved, last, group, .. } => {
                    *moved |= press.distance(pos) > 2.0;
                    if !*moved {
                        None
                    } else {
                        let mut r = start.clone();
                        let world = if lock {
                            let (lw, dir) = lock_angle(*start_world, world, None);
                            guide = Some((*start_world, dir));
                            lw
                        } else {
                            world
                        };
                        let mut d = p(world.x - start_world.x, world.y - start_world.y);
                        let mut step = snap;
                        if osnap && let Some(Ok(ee)) = start_ev.entities.get(*entity) {
                            // 図形の点（端・角・中心）のどれかが、ほかの図形の点に乗るよう動きを直す
                            let pts: Vec<P> = vmon_core::edit::entity_points(start, start_ev, *entity, &ee.geom).into_iter().map(|(_, q)| q).collect();
                            let mut pts = pts;
                            for &j in group.iter() {
                                if let Some(Ok(ej)) = start_ev.entities.get(j) {
                                    pts.extend(vmon_core::edit::entity_points(start, start_ev, j, &ej.geom).into_iter().map(|(_, q)| q));
                                }
                            }
                            let mut except = group.clone();
                            except.push(*entity);
                            let targets = snap_targets_except(start, start_ev, &except, show_c);
                            let (nd, hit) = vmon_core::edit::snap_offset(&pts, d, &targets, stol);
                            if hit.is_some() {
                                d = match guide {
                                    Some((_, dir)) => onto_line(p(0.0, 0.0), dir, nd),
                                    None => nd,
                                };
                                step = None;
                                snapped = hit;
                            }
                        }
                        if shift {
                            if let Some(h0) = handles(start, start_ev, *entity).into_iter().next() {
                                let to = p(h0.pos.x + d.x, h0.pos.y + d.y);
                                by_params(&mut r, start, *entity, &h0.name, to, last);
                            }
                        } else if group.is_empty() {
                            *last = move_entity(&mut r, start_ev, *entity, d, step);
                        } else {
                            // まとめて動かす: 押した図形のスナップした動きを、ほかの図形にもそのまま使う
                            let dd = vmon_core::edit::snapped_delta(start, start_ev, *entity, d, step);
                            *last = move_entity(&mut r, start_ev, *entity, dd, None);
                            for &j in group.iter() {
                                let one = move_entity(&mut r, start_ev, j, dd, None);
                                // ほかの図形の項目は「id:項目」で持つ（知らせで図形ごとに分けるため）
                                let jid = start.entities.get(j).map(|e| e.id.as_str()).unwrap_or("?");
                                last.blocked.extend(one.blocked.into_iter().map(|k| format!("{jid}:{k}")));
                            }
                        }
                        Some(r)
                    }
                }
            };
            if let Some(r) = new_recipe {
                app.edit(Some("canvas-drag"), |cur| *cur = r);
            }
            if let Some((o, dir)) = guide {
                draw_guide(painter, view, rect, o, dir);
            }
            if let Some(t) = &snapped {
                draw_snap(painter, view, t);
            }
            if let Some((ok, m)) = param_msg {
                app.set_status(ok, m);
            }
        }
    } else if let Some(drag) = app.canvas.drag.take() {
        let (entity, last, moved) = match drag {
            Drag::Handle { handle, last, moved, .. } => (handle.entity, last, moved),
            Drag::Marquee { a, b, add } => {
                // 小さすぎる（クリックだけ）なら、押したときに選択を外したまま
                if view.to_screen(a).distance(view.to_screen(b)) > 3.0 {
                    let found = entities_in_rect(&app.ev, a, b, app.settings.show_construction);
                    let mut v = if add { app.selection() } else { Vec::new() };
                    for i in found {
                        if !v.contains(&i) {
                            v.push(i);
                        }
                    }
                    let primary = app.selected;
                    app.set_selection(&v, primary);
                    if v.len() > 1 {
                        app.set_status(true, format!("{} 個の図形を選びました（ドラッグでまとめて移動、Delete で削除、Ctrl+D で複製、Ctrl+C でコピー）", v.len()));
                    }
                }
                return;
            }
            Drag::Body { entity, last, moved, group, toggle, .. } => {
                if !moved {
                    if toggle {
                        app.toggle_selected(entity);
                    } else if !group.is_empty() {
                        // まとめて選んでいる中の 1 つをクリックだけしたら、それだけを選ぶ
                        app.set_selection(&[entity], None);
                    }
                } else if toggle && !app.selection().contains(&entity) {
                    app.selected = Some(entity);
                }
                (entity, last, moved)
            }
            Drag::Pen { .. } => return,
            Drag::Create { kind, a, b } => {
                let id = app.recipe.fresh_id(kind);
                match entity_from_drag(kind, id.clone(), a, b) {
                    Some(e) => {
                        app.edit(None, |r| r.entities.push(e));
                        app.selected = Some(app.recipe.entities.len() - 1);
                        app.canvas.tool = Tool::Select;
                        app.set_status(true, format!("図形「{id}」を追加しました（値は数値です。インスペクタで式に書き換えられます）"));
                    }
                    None => app.set_status(false, "小さすぎるため図形を作りませんでした（ドラッグして大きさを決めます）"),
                }
                return;
            }
        };
        if moved {
            let id = app.recipe.entities.get(entity).map(|e| e.id.clone()).unwrap_or_default();
            // 図形ごとに分ける（まとめて動かしたほかの図形の項目は「id:項目」）
            let mut by_id: Vec<(String, Vec<String>)> = Vec::new();
            for b in &last.blocked {
                let (eid, key) = match b.split_once(':') {
                    Some((e, k)) => (e.to_string(), k.to_string()),
                    None => (id.clone(), b.clone()),
                };
                match by_id.iter_mut().find(|(e, _)| *e == eid) {
                    Some((_, keys)) => {
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                    None => by_id.push((eid, vec![key])),
                }
            }
            let blocked_msg = (!by_id.is_empty()).then(|| {
                let parts: Vec<String> = by_id.iter().map(|(e, keys)| format!("「{e}」の {}", keys.join(", "))).collect();
                format!("{} は式で決まっているため動かしていません（インスペクタの「数値に固定」で外せます）", parts.join(" / "))
            });
            if let Some(m) = &blocked_msg {
                app.set_status(false, m.clone());
            }
            if app.settings.auto_solve && !app.recipe.constraints.is_empty() && !last.changed.is_empty() {
                let pinned: Vec<(usize, String)> = last.changed.iter().map(|k| (entity, k.clone())).collect();
                let unsatisfied = app
                    .ev
                    .constraints
                    .iter()
                    .any(|c| c.state == vmon_core::constraints::ConstraintState::Violated);
                if unsatisfied {
                    app.solve_now(&pinned);
                    // 両方の理由を残す
                    if let (Some(m), Some((ok, s, _))) = (blocked_msg, app.status.clone()) {
                        app.set_status(ok, format!("{s} / {m}"));
                    }
                }
            }
        }
    }

    if response.hovered() {
        let cursor = if app.canvas.drag.is_some() {
            CursorIcon::Grabbing
        } else if app.canvas.tool != Tool::Select || hovered_handle.is_some() {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        };
        ui.ctx().set_cursor_icon(cursor);
    }
}
