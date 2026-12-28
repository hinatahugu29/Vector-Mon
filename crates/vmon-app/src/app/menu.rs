//! キーボードの操作とメニュー。

use super::*;

impl VectorMonApp {
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        // 入力欄の中では、文字の全選択のまま
        if !typing && self.canvas.drag.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            self.select_all();
        }
        let (undo, redo, save, open, del, esc) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
            (
                !typing && i.consume_key(cmd, egui::Key::Z),
                !typing
                    && (i.consume_key(cmd, egui::Key::Y) || i.consume_key(cmd_shift, egui::Key::Z)),
                i.consume_key(cmd, egui::Key::S),
                i.consume_key(cmd, egui::Key::O),
                !typing && i.key_pressed(egui::Key::Delete),
                !typing && i.key_pressed(egui::Key::Escape),
            )
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if save {
            self.save(false);
        }
        if open {
            self.open_dialog();
        }
        if del && let Some((i, s, n)) = self.node_selected() {
            // パスの節点を選んでいるときは、その節点だけを消す
            let mut res = Ok(());
            self.edit(None, |r| res = vmon_core::edit::delete_path_node(r, i, s, n));
            match res {
                Ok(()) => self.set_status(true, "節点を消しました"),
                Err(m) => self.set_status(false, m),
            }
            self.canvas.node_sel = None;
        } else if del {
            let sel = self.selection();
            if sel.len() > 1 {
                self.delete_entities(&sel);
            } else if let Some(i) = self.selected {
                self.delete_entity(i);
            }
        }
        // 図形のコピー・切り取り・貼り付け（文字の入力中は欄のほうに任せる）
        if !typing {
            let (copy, cut, paste) = ctx.input(|i| {
                let mut paste = None;
                let (mut copy, mut cut) = (false, false);
                for e in &i.events {
                    match e {
                        egui::Event::Copy => copy = true,
                        egui::Event::Cut => cut = true,
                        egui::Event::Paste(s) => paste = Some(s.clone()),
                        _ => {}
                    }
                }
                (copy, cut, paste)
            });
            if copy || cut {
                self.copy_selected(ctx, cut);
            }
            if let Some(text) = paste {
                self.paste_text(&text);
            }
        }
        // 作図ツール・複製・矢印キー移動
        if !typing {
            // 矢印キーはスナップの刻みずつ（スナップなしなら 0.5）、Shift で 2 倍
            let unit = if self.settings.snap > 0.0 { self.settings.snap } else { 0.5 };
            let (tool, dup, nudge) = ctx.input_mut(|i| {
                use crate::canvas::Tool;
                let none = egui::Modifiers::NONE;
                let tool = [(egui::Key::V, Tool::Select), (egui::Key::L, Tool::Line), (egui::Key::R, Tool::Rect), (egui::Key::C, Tool::Circle), (egui::Key::E, Tool::Ellipse), (egui::Key::G, Tool::Polygon), (egui::Key::S, Tool::Star), (egui::Key::P, Tool::Polyline), (egui::Key::A, Tool::Arc3), (egui::Key::B, Tool::Curve), (egui::Key::N, Tool::Pen)]
                    .into_iter()
                    .find(|(k, _)| i.consume_key(none, *k))
                    .map(|(_, t)| t);
                let dup = i.consume_key(egui::Modifiers::COMMAND, egui::Key::D);
                let step = if i.modifiers.shift { unit * 2.0 } else { unit };
                let mut d = (0.0, 0.0);
                for (k, dx, dy) in [
                    (egui::Key::ArrowLeft, -1.0, 0.0),
                    (egui::Key::ArrowRight, 1.0, 0.0),
                    (egui::Key::ArrowUp, 0.0, -1.0),
                    (egui::Key::ArrowDown, 0.0, 1.0),
                ] {
                    if i.key_pressed(k) {
                        d = (d.0 + dx * step, d.1 + dy * step);
                    }
                }
                (tool, dup, d)
            });
            if let Some(t) = tool {
                self.canvas.tool = t;
                self.canvas.cancel_drawing();
            }
            if matches!(self.canvas.tool, crate::canvas::Tool::Polyline | crate::canvas::Tool::Curve)
                && !self.canvas.clicks.is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                crate::canvas::finish_click_tool(self);
            }
            if self.canvas.tool == crate::canvas::Tool::Pen
                && !self.canvas.pen.is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                crate::canvas::finish_pen(self, false);
            }
            if dup {
                self.duplicate_selected();
            }
            if nudge != (0.0, 0.0) && self.selected.is_some() {
                let ev = self.ev.clone();
                let sel = self.selection();
                let mut res = vmon_core::edit::DragResult::default();
                self.edit(Some("nudge"), |r| {
                    for &i in &sel {
                        let one = vmon_core::edit::move_entity(r, &ev, i, vmon_core::geom::p(nudge.0, nudge.1), None);
                        res.blocked.extend(one.blocked);
                    }
                });
                res.blocked.dedup();
                if !res.blocked.is_empty() {
                    self.set_status(false, format!("式で決まる軸は動かしません: {}", res.blocked.join(", ")));
                }
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.keys_open = !self.keys_open;
        }
        if esc {
            self.canvas.tool = crate::canvas::Tool::Select;
            self.canvas.drag = None;
            self.selected = None;
            self.selected2 = None;
            self.canvas.cancel_drawing();
        }
    }

    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("ファイル", |ui| {
                ui.menu_button("サンプルを開く", |ui| {
                    for (i, (name, _)) in SAMPLES.iter().enumerate() {
                        if ui.button(*name).clicked() {
                            ui.close();
                            self.load_sample(i);
                        }
                    }
                });
                if ui.button("新規（空のレシピ）").clicked() {
                    ui.close();
                    self.go(files::Leave::New);
                }
                ui.separator();
                if ui.button("開く...  Ctrl+O").clicked() {
                    ui.close();
                    self.open_dialog();
                }
                ui.add_enabled_ui(!self.settings.recent.is_empty(), |ui| {
                    ui.menu_button("最近使ったファイル", |ui| {
                        for p in self.settings.recent.clone() {
                            let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            let dir = p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            if ui.button(format!("{name}（{dir}）")).on_hover_text(p.display().to_string()).clicked() {
                                ui.close();
                                self.open_recent(p);
                            }
                        }
                        ui.separator();
                        if ui.button("一覧を消す").on_hover_text("ファイルは消しません").clicked() {
                            ui.close();
                            self.settings.recent.clear();
                        }
                    });
                });
                if ui.button("SVG を読み込む...").on_hover_text("SVG の図形（線・矩形・円・楕円・折れ線・path）からレシピの下書きを作ります。寸法は数のまま入るので、変数や拘束はあとから付けます").clicked() {
                    ui.close();
                    self.import_svg_dialog();
                }
                if ui.button("保存  Ctrl+S").clicked() {
                    ui.close();
                    self.save(false);
                }
                if ui.button("名前を付けて保存...").clicked() {
                    ui.close();
                    self.save(true);
                }
                ui.separator();
                if ui
                    .add_enabled(self.set.is_none(), egui::Button::new("今のレシピからセットを作る..."))
                    .on_hover_text("開いているレシピを最初の 1 個にして、新しいアイコンセットのファイルを作ります。線幅や余白が共通の値になります")
                    .on_disabled_hover_text("セットを開いています。閉じてから作ってください")
                    .clicked()
                {
                    ui.close();
                    self.create_set_dialog();
                }
                if ui.button("セットを開く...").clicked() {
                    ui.close();
                    if let Some(p) = crate::dialog::file_dialog().add_filter("セット JSON", &["json"]).pick_file() {
                        self.open_set(p);
                    }
                }
                if ui.add_enabled(self.set.is_some(), egui::Button::new("セットを閉じる")).clicked() {
                    ui.close();
                    self.close_set();
                }
                ui.separator();
                if ui.button("SVG を書き出す...").clicked() {
                    ui.close();
                    self.export_svg();
                }
                if ui.button("PNG を書き出す...").clicked() {
                    ui.close();
                    self.export_png();
                }
                if ui.button("PNG をコピー").clicked() {
                    ui.close();
                    self.copy_png(ctx);
                }
            });
            ui.menu_button("編集", |ui| {
                if ui.add_enabled(self.history.can_undo(), egui::Button::new("元に戻す  Ctrl+Z")).clicked() {
                    ui.close();
                    self.undo();
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new("やり直す  Ctrl+Y")).clicked() {
                    ui.close();
                    self.redo();
                }
                if ui.button("全部選ぶ  Ctrl+A").clicked() {
                    ui.close();
                    self.select_all();
                }
                ui.separator();
                if ui.button("レシピ JSON を編集...").clicked() {
                    ui.close();
                    self.open_json_window();
                }
                if ui.button("レシピ JSON をコピー").clicked() {
                    ui.close();
                    self.copy_json(ctx);
                }
                if ui.button("クリップボードのレシピを貼り付け（違いを見て取り込む）").clicked() {
                    ui.close();
                    self.paste_recipe();
                }
                ui.separator();
                if ui.button("文字をパスにする...").on_hover_text("フォントを選んで、文字の形をパスの図形（塗り）として足します（あとから打ち直すことはできません）").clicked() {
                    ui.close();
                    self.text_window = Some(TextWindow { text: "Aa".into(), size: (self.ev.height * 0.5).max(1.0), x: self.ev.width * 0.1, y: self.ev.height * 0.7, kerning: true });
                }
                ui.separator();
                if ui.button("拘束を解く").clicked() {
                    ui.close();
                    self.solve_now(&[]);
                }
            });
            ui.menu_button("表示", |ui| {
                ui.checkbox(&mut self.settings.show_grid, "グリッド");
                ui.checkbox(&mut self.settings.show_keylines, "キーライン（円・正方形・縦長・横長の基準枠）")
                    .on_hover_text("余白の内側（描ける範囲）を基準に、円は内側いっぱい、正方形は 9 割、縦長・横長は短い辺が 8 割。表示だけで、レシピには入りません");
                ui.checkbox(&mut self.settings.show_construction, "作図補助線");
                ui.checkbox(&mut self.settings.show_outline, "合成後の輪郭（輪郭 SVG の形）");
                ui.checkbox(&mut self.settings.dark_canvas, "暗い背景で編集");
                if ui.button("表示をリセット").clicked() {
                    ui.close();
                    self.canvas.reset_view();
                }
            });
            ui.menu_button("AI", |ui| {
                if ui.button("チャット AI 向けの説明書をコピー").clicked() {
                    ui.close();
                    self.copy_guide(ctx);
                }
                if ui.button("修正依頼文を作る（問題＋レシピ）...").clicked() {
                    ui.close();
                    self.ai_window.0 = true;
                }
                if ui.button("今のレシピをコピー（修正依頼用）").clicked() {
                    ui.close();
                    self.copy_json(ctx);
                }
                if ui.button("AI の返答を貼り付けて取り込む...").on_hover_text("クリップボードの返答（説明文やコードブロックが混ざっていても可）を読み、今のレシピとの違いを見て選んで取り込みます").clicked() {
                    ui.close();
                    self.paste_recipe();
                }
            });
            ui.menu_button("ヘルプ", |ui| {
                if ui.button("使い方（ブラウザーで開く）").on_hover_text(MANUAL_URL).clicked() {
                    ui.close();
                    ctx.open_url(egui::OpenUrl::new_tab(MANUAL_URL));
                }
                if ui.button("キーとマウスの一覧  F1").clicked() {
                    ui.close();
                    self.keys_open = true;
                }
            });

            ui.separator();
            if ui.add_enabled(self.history.can_undo(), egui::Button::new("↶")).on_hover_text("元に戻す").clicked() {
                self.undo();
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new("↷")).on_hover_text("やり直す").clicked() {
                self.redo();
            }
            ui.separator();
            ui.label("スナップ");
            egui::ComboBox::from_id_salt("snap")
                .width(60.0)
                .selected_text(snap_label(self.settings.snap))
                .show_ui(ui, |ui| {
                    for s in SNAP_STEPS {
                        ui.selectable_value(&mut self.settings.snap, *s, snap_label(*s));
                    }
                });
            ui.checkbox(&mut self.settings.object_snap, "点に吸着")
                .on_hover_text("ドラッグ・作図で、ほかの図形の端・角・中心・頂点に吸い付きます（Alt を押している間は吸着もグリッドも切れます）");
            ui.add_enabled(self.settings.object_snap, egui::Checkbox::new(&mut self.settings.curve_snap, "線・交点にも"))
                .on_hover_text("点がないところでは、2 つの図形の交点（×）と、線の上のいちばん近い位置（◇）にも吸い付きます");
            ui.checkbox(&mut self.settings.auto_solve, "ドラッグ後に拘束を解く");
            ui.separator();
            if ui.button("JSON").on_hover_text("レシピ JSON を表示・編集").clicked() {
                self.open_json_window();
            }
            if ui.button("SVG をコピー").clicked() {
                self.copy_svg(ctx);
            }
        });
    }
}
