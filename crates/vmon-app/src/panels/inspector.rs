//! インスペクタ（選んだ図形の項目・関係を付ける）。

use super::*;

pub(super) fn inspector(app: &mut VectorMonApp, ui: &mut egui::Ui, i: usize) {
    let Some(e) = app.recipe.entities.get(i).cloned() else { return };
    let ee = app.ev.entities.get(i).cloned();
    ui.horizontal(|ui| {
        ui.label("id");
        if let Some(s) = text_field(ui, ("ent_id", i), &e.id, 140.0, "")
            && !s.trim().is_empty()
        {
            let s = s.trim().to_string();
            let valid = s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let old = e.id.clone();
            if !valid {
                app.set_status(false, "id は英数字と _ だけにしてください");
            } else if app.recipe.entity_index(&s).is_some() {
                app.set_status(false, format!("id「{s}」はすでに使われています"));
            } else {
                let mut n = 0;
                app.edit(None, |r| n = r.rename_entity(&old, &s).unwrap_or(0));
                app.set_status(true, format!("id を「{old}」から「{s}」に変え、参照 {n} か所を書き換えました"));
            }
        }
        ui.label(RichText::new(kind_label(&e.kind)).color(COLOR_DIM));
    });
    if let Some(Err(m)) = &ee {
        ui.colored_label(COLOR_BAD, m);
    }
    ui.label(RichText::new("数値か式（例: $padding、12 - $padding、@lens.cx）。橙は式で、ドラッグでは動きません。").color(COLOR_DIM).small());
    let mut freeze: Option<String> = None;
    let mut promote: Option<(String, f64)> = None;
    let mut drop_opt: Option<String> = None;
    let optional = Entity::optional_schema(&e.kind);
    egui::Grid::new(("fields", i)).num_columns(4).striped(true).show(ui, |ui| {
        for key in e.field_keys() {
            let cur = e.field(&key).cloned().unwrap_or(Num::Expr(String::new()));
            ui.label(RichText::new(&key).monospace());
            let (step, lo, hi) = field_step(&key, app.settings.snap);
            let v = ee.as_ref().and_then(|r| r.as_ref().ok()).and_then(|x| x.value(&key));
            if let Some(NumEdit { value: n, gesture }) = NumField::new(ui, ("field", i, &key), &cur, 150.0).step(Some(step)).range(lo, hi).show(ui) {
                let key2 = key.clone();
                let group = format!("field-num-{i}-{key}");
                // 未定義の $名前 を打ったら、今の値でパラメータを作る
                let now = v.unwrap_or(0.0);
                let mut created = None;
                app.edit(gesture.then_some(group.as_str()), |r| {
                    created = vmon_core::edit::create_missing_param(r, &n, now, step);
                    r.entities[i].set_field(&key2, n);
                });
                if let Some(name) = created {
                    app.set_status(true, format!("パラメータ ${name} を今の値 {} で作りました", fmt_num(now)));
                }
            }
            value_label(ui, v);
            ui.horizontal(|ui| {
                if e.field(&key).is_none() {
                    // 書かれていない（既定値）項目にはボタンを出さない
                } else if cur.is_expr() {
                    if ui.small_button("数値に固定").on_hover_text("式を今の値に置き換えます（ドラッグで動かせるようになります）").clicked() {
                        freeze = Some(key.clone());
                    }
                } else if ui.small_button("変数に").on_hover_text("今の値でパラメータを作り、この項目をそのパラメータで書きます（ほかの図形からも $名前 で使えます）").clicked() {
                    promote = Some((key.clone(), step));
                }
                if optional.iter().any(|(k, _, _)| *k == key) && ui.small_button("×").on_hover_text("この追加の寸法を外す").clicked() {
                    drop_opt = Some(key.clone());
                }
            });
            ui.end_row();
        }
    });
    if let Some(k) = freeze {
        let ev = app.ev.clone();
        app.edit(None, |r| {
            freeze_field(r, &ev, i, &k);
        });
    }
    if let Some((k, step)) = promote {
        let mut name = None;
        app.edit(None, |r| name = vmon_core::edit::promote_to_param(r, i, &k, step));
        if let Some(name) = name {
            app.set_status(true, format!("パラメータ ${name} を作り、{k} を ${name} にしました（名前はパラメータ欄で変えられます）"));
        }
    }
    if let Some(k) = drop_opt {
        app.edit(None, |r| r.entities[i].clear_optional(&k));
    }
    let missing: Vec<_> = optional.iter().filter(|(k, _, _)| e.field(k).is_none()).collect();
    let has_close = e.kind == "arc" || (e.kind == "ellipse" && (e.start.is_some() || e.end.is_some()));
    if !missing.is_empty() || has_close {
        ui.horizontal_wrapped(|ui| {
            if has_close {
                ui.label("閉じ方");
                let cur = e.close.clone().unwrap_or_else(|| "open".into());
                let label = |k: &str| match k {
                    "chord" => "弓形（180° で半円）",
                    "pie" => "扇形",
                    _ => "開いた線",
                };
                egui::ComboBox::from_id_salt(("arc_close", i)).selected_text(label(&cur)).show_ui(ui, |ui| {
                    for k in vmon_core::recipe::ARC_CLOSE_KINDS {
                        if ui.selectable_label(cur == *k, label(k)).clicked() {
                            let v = (*k != "open").then(|| k.to_string());
                            app.edit(None, |r| r.entities[i].close = v);
                        }
                    }
                });
            }
            for (k, def, desc) in missing {
                if ui.small_button(format!("＋{desc}")).clicked() {
                    app.edit(None, |r| {
                        r.entities[i].set_field(k, Num::lit(*def));
                    });
                }
            }
        });
    }
    if e.kind == "polyline" {
        ui.horizontal(|ui| {
            let mut closed = e.closed;
            if ui.checkbox(&mut closed, "閉じる").changed() {
                app.edit(None, |r| r.entities[i].closed = closed);
            }
            if ui.small_button("点を追加").clicked() {
                app.edit(None, |r| {
                    if let Some(pts) = r.entities[i].points.as_mut() {
                        let last = pts.last().cloned().unwrap_or([Num::Lit(12.0), Num::Lit(12.0)]);
                        pts.push(last);
                    }
                });
            }
            if ui.small_button("最後の点を削除").clicked() {
                app.edit(None, |r| {
                    if let Some(pts) = r.entities[i].points.as_mut()
                        && pts.len() > 2
                    {
                        pts.pop();
                        let n = pts.len();
                        if let Some(rs) = r.entities[i].rounds.as_mut() {
                            rs.truncate(n);
                        }
                    }
                });
            }
            if e.rounds.is_none() {
                if ui.small_button("角ごとの角丸").on_hover_text("角ごとに半径を変えられるようにします（rounds.0, rounds.1, … が角の番号。両端は角ではありません）").clicked() {
                    let n = e.points.as_ref().map_or(0, Vec::len);
                    let r0 = e.round.clone().unwrap_or(Num::Lit(1.0));
                    app.edit(None, |r| r.entities[i].rounds = Some(vec![r0; n]));
                }
            } else if ui.small_button("角ごとをやめる").on_hover_text("rounds を外し、round（全部の角が同じ）に戻します").clicked() {
                app.edit(None, |r| r.entities[i].rounds = None);
            }
        });
    }
    if e.kind == "path" {
        let n = e.paths.as_ref().map_or(0, Vec::len);
        for s in 0..n {
            ui.horizontal(|ui| {
                if n > 1 {
                    ui.label(format!("部分 {s}"));
                }
                let sp = &e.paths.as_ref().unwrap()[s];
                let mut closed = sp.closed;
                if ui.checkbox(&mut closed, "閉じる").changed() {
                    app.edit(None, |r| r.entities[i].paths.as_mut().unwrap()[s].closed = closed);
                }
                if ui.small_button("節点を追加").on_hover_text("最後の節点の少し先に節点を足します（取っ手なし）").clicked() {
                    let ev = app.ev.clone();
                    app.edit(None, |r| {
                        let k = r.entities[i].paths.as_ref().unwrap()[s].nodes.len();
                        let v = |f: &str| ev.entities.get(i).and_then(|e| e.as_ref().ok()).and_then(|e| e.value(&format!("paths.{s}.{}.{f}", k - 1))).unwrap_or(12.0);
                        r.entities[i].paths.as_mut().unwrap()[s].nodes.push(vmon_core::recipe::Node::new(v("x") + 2.0, v("y")));
                    });
                }
                if sp.nodes.len() > 2 && ui.small_button("最後の節点を削除").clicked() {
                    app.edit(None, |r| {
                        r.entities[i].paths.as_mut().unwrap()[s].nodes.pop();
                    });
                }
            });
        }
        if let Some((_, s, n)) = app.node_selected().filter(|(j, _, _)| *j == i) {
            // 選んでいる節点（キャンバスで節点か取っ手を押すと選ばれる）
            let k: usize = e.paths.as_ref().unwrap().iter().take(s).map(|sp| sp.nodes.len()).sum::<usize>() + n;
            let node = &e.paths.as_ref().unwrap()[s].nodes[n];
            let smooth = node.ix.is_some() || node.ox.is_some();
            ui.horizontal(|ui| {
                ui.label(format!("節点 p{k}"));
                if ui.small_button(if smooth { "角にする" } else { "なめらかにする" }).on_hover_text("取っ手を外して角に／前後の節点に合わせた取っ手を付けてなめらかに").clicked() {
                    let ev = app.ev.clone();
                    app.edit(None, |r| {
                        vmon_core::edit::toggle_node_smooth(r, &ev, i, s, n);
                    });
                }
                if ui.small_button("後ろに節点を足す").on_hover_text("次の節点との間の真ん中に節点を足します（曲線は形を変えずに 2 つに分けます）").clicked() {
                    let ev = app.ev.clone();
                    let mut added = None;
                    app.edit(None, |r| added = vmon_core::edit::insert_path_node(r, &ev, i, s, n));
                    match added {
                        Some(m) => app.canvas.node_sel = Some((i, s, m)),
                        None => app.set_status(false, "開いた線の最後の節点の後ろには足せません（「節点を追加」を使います）"),
                    }
                }
                if ui.small_button("この節点を消す").on_hover_text("Delete キーでも消せます").clicked() {
                    let mut res = Ok(());
                    app.edit(None, |r| res = vmon_core::edit::delete_path_node(r, i, s, n));
                    if let Err(m) = res {
                        app.set_status(false, m);
                    }
                    app.canvas.node_sel = None;
                }
            });
        } else {
            ui.label(RichText::new("節点（四角）を押すと、その節点だけを角・なめらかに切り替えたり、足したり消したりできます。取っ手を Alt+ドラッグすると反対側と切り離して動かせます").color(COLOR_DIM).small());
        }
        ui.horizontal(|ui| {
            if ui.small_button("全体をなめらかに").on_hover_text("節点を通るなめらかな曲線になるよう、取っ手を付け直します（式の取っ手は残します）").clicked() {
                let ev = app.ev.clone();
                app.edit(None, |r| {
                    vmon_core::edit::smooth_path(r, &ev, i);
                });
            }
            if ui.small_button("全体を直線に").on_hover_text("取っ手をすべて外し、節点を直線でつなぎます").clicked() {
                app.edit(None, |r| vmon_core::edit::straighten_path(r, i));
            }
        });
    }
    ui.horizontal(|ui| {
        let mut c = e.construction;
        if ui.checkbox(&mut c, "作図補助線").changed() {
            app.edit(None, |r| r.entities[i].construction = c);
        }
        let mut h = e.hidden;
        if ui.checkbox(&mut h, "非表示").changed() {
            app.edit(None, |r| r.entities[i].hidden = h);
        }
    });
    align_section(app, ui, i);
    relate_section(app, ui, i);
    ui.label(RichText::new("スタイル（既定 = レシピ全体の既定に従う）").small());
    crate::style_ui::style_grid(app, ui, crate::style_ui::StyleTarget::Entity(i));
}

/// 図形の項目ごとの刻みと範囲（数値欄のドラッグ・ホイール用）。
pub(super) fn field_step(key: &str, snap: f64) -> (f64, Option<f64>, Option<f64>) {
    match key {
        "sides" => (1.0, Some(3.0), Some(64.0)),
        "trim_start" | "trim_end" => (0.05, Some(0.0), Some(1.0)),
        "start" | "end" | "rotation" => (if snap > 0.0 { 15.0 } else { 1.0 }, None, None),
        "r" | "rx" | "ry" | "inner" | "round" => (if snap > 0.0 { snap } else { 0.1 }, Some(0.0), None),
        _ => (if snap > 0.0 { snap } else { 0.1 }, None, None),
    }
}

/// 揃える・等間隔（図形を 2 つ以上選んでいるときだけ。Ctrl+クリックの 2 つ目も数える）と、キャンバスの中央へ動かす。
pub(super) fn align_section(app: &mut VectorMonApp, ui: &mut egui::Ui, i: usize) {
    use vmon_core::align::Edge;
    let mut shapes = app.selection();
    if let Some(j) = app.selected2.filter(|j| *j < app.recipe.entities.len() && !shapes.contains(j)) {
        shapes.push(j);
    }
    ui.add_space(4.0);
    if shapes.len() < 2 {
        ui.label(RichText::new("キャンバスの中央へ").strong());
        center_buttons(app, ui, &shapes);
        ui.checkbox(&mut app.align_as_expr, "位置を式にする").on_hover_text("位置を $cx・$cy の式にして、キャンバスの大きさを変えても中央に残るようにします（ドラッグでは動かせなくなります。「数値に固定」で戻せます）");
        return;
    }
    ui.label(RichText::new(format!("揃える（{} 個、{} が基準）", shapes.len(), app.recipe.entities[i].id)).strong());
    let mut edge = None;
    let mut spread = None;
    ui.horizontal_wrapped(|ui| {
        for e in Edge::ALL {
            if ui.small_button(e.label()).on_hover_text(format!("位置だけを動かして揃え、拘束 equal（{}）を付けます。線の太さは数えません", e.prop())).clicked() {
                edge = Some(e);
            }
        }
    });
    ui.checkbox(&mut app.align_as_expr, "位置を式にする").on_hover_text("基準の図形を動かしても揃ったままになります（ドラッグでは動かせなくなります。「数値に固定」で戻せます）");
    if shapes.len() > 2 {
        ui.horizontal_wrapped(|ui| {
            for (horizontal, label) in [(true, "横に等間隔"), (false, "縦に等間隔")] {
                if ui.small_button(label).on_hover_text("間隔を新しいパラメータにして、手前の図形から順に「前の図形の端 + 間隔」の式で並べます").clicked() {
                    spread = Some(horizontal);
                }
            }
        });
    }
    ui.label("キャンバスの中央へ（ひとかたまりで）");
    center_buttons(app, ui, &shapes);
    if let Some(e) = edge {
        app.align_shapes(&shapes, e);
    }
    if let Some(h) = spread {
        app.distribute_shapes(&shapes, h);
    }
}

fn center_buttons(app: &mut VectorMonApp, ui: &mut egui::Ui, shapes: &[usize]) {
    ui.horizontal_wrapped(|ui| {
        for (horizontal, label) in [(true, "左右の中央へ"), (false, "上下の中央へ")] {
            if ui.small_button(label).on_hover_text("選んだ図形を、並びを変えずにキャンバスの中央へ動かします。線の太さは数えません").clicked() {
                app.center_shapes(shapes, horizontal);
            }
        }
    });
}

/// 関係を付ける: 選んだ図形（と Ctrl+クリックした 2 つ目）に付けられる拘束を挙げ、押すと付けて解く。
pub(super) fn relate_section(app: &mut VectorMonApp, ui: &mut egui::Ui, i: usize) {
    let other = app.selected2.filter(|j| *j != i && *j < app.recipe.entities.len());
    let list = match other {
        Some(j) => vmon_core::relate::suggest_pair(&app.recipe, &app.ev, i, j),
        None => vmon_core::relate::suggest_single(&app.recipe, &app.ev, i),
    };
    ui.add_space(4.0);
    match other {
        Some(j) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("関係を付ける: {} と {}", app.recipe.entities[i].id, app.recipe.entities[j].id)).strong());
                if ui.small_button("×").on_hover_text("2 つ目の選択を外す").clicked() {
                    app.selected2 = None;
                }
            });
            ui.label(RichText::new(format!("{} を基準にして、{} の数値の寸法を動かします", app.recipe.entities[i].id, app.recipe.entities[j].id)).color(COLOR_DIM).small());
        }
        None => {
            ui.label(RichText::new("関係を付ける").strong());
            ui.label(RichText::new("Ctrl+クリックでもう 1 つ図形を選ぶと、平行・接する・点を重ねる などを付けられます").color(COLOR_DIM).small());
        }
    }
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        for s in &list {
            if ui.small_button(&s.label).on_hover_text(constraint_text(&s.constraint)).clicked() {
                chosen = Some(s.constraint.clone());
            }
        }
    });
    if let Some(c) = chosen {
        let text = constraint_text(&c);
        app.edit(None, |r| r.constraints.push(c));
        // 基準の図形は動かさない
        let pinned: Vec<(usize, String)> = app.recipe.entities[i].field_keys().into_iter().map(|k| (i, k)).collect();
        let last = app.recipe.constraints.len() - 1;
        let violated = app.ev.constraints.iter().any(|c| c.index == last && c.state != ConstraintState::Satisfied);
        if violated {
            app.solve_now(&pinned);
        } else {
            app.set_status(true, format!("拘束 {text} を付けました（すでに満たしています）"));
        }
    }
}

pub(super) fn constraint_text(c: &vmon_core::recipe::Constraint) -> String {
    let mut s = format!("{} {}", c.kind, c.a.as_deref().unwrap_or(""));
    if let Some(b) = &c.b {
        s.push_str(&format!(" · {b}"));
    }
    s
}

