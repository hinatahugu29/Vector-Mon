//! 小さな UI 部品（数値・式の入力欄、フォント設定）。

use eframe::egui::{self, Color32, RichText};
use vmon_core::recipe::{Num, fmt_num};

pub const COLOR_OK: Color32 = Color32::from_rgb(134, 239, 172);
pub const COLOR_BAD: Color32 = Color32::from_rgb(248, 113, 113);
pub const COLOR_WARN: Color32 = Color32::from_rgb(250, 204, 21);
pub const COLOR_EXPR: Color32 = Color32::from_rgb(251, 146, 60);
pub const COLOR_DIM: Color32 = Color32::from_rgb(148, 163, 184);
pub const COLOR_SET: Color32 = Color32::from_rgb(96, 165, 250);

/// 数値欄の変更。`gesture` はドラッグ・ホイールによる連続した変更（Undo を 1 回にまとめる）。
pub struct NumEdit {
    pub value: Num,
    pub gesture: bool,
}

/// 数値または式を入力する欄。
/// - クリック: 文字で編集（Enter・フォーカスを外すと確定、Esc で取り消し）
/// - 左右にドラッグ / ホイール: 数値を step ずつ変える（Shift で 1/10 の微調整）。式の欄は動かさない
pub struct NumField<'a> {
    id: egui::Id,
    current: &'a Num,
    width: f32,
    step: f64,
    range: (f64, f64),
    allow_empty: bool,
}

/// ホイールで値を変えた時刻（ホイールを止めるまで Undo のまとまりを続けるため）。
pub fn last_wheel_edit(ctx: &egui::Context) -> Option<std::time::Instant> {
    ctx.data(|d| d.get_temp::<std::time::Instant>(wheel_id()))
}

fn wheel_id() -> egui::Id {
    egui::Id::NULL.with("vmon-wheel-edit")
}

impl<'a> NumField<'a> {
    pub fn new(ui: &egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, current: &'a Num, width: f32) -> Self {
        Self {
            id: ui.make_persistent_id(id_salt),
            current,
            width,
            step: 0.5,
            range: (f64::NEG_INFINITY, f64::INFINITY),
            allow_empty: false,
        }
    }
    pub fn step(mut self, step: Option<f64>) -> Self {
        if let Some(s) = step.filter(|s| *s > 0.0) {
            self.step = s;
        }
        self
    }
    pub fn range(mut self, min: Option<f64>, max: Option<f64>) -> Self {
        let (lo, hi) = (min.unwrap_or(f64::NEG_INFINITY), max.unwrap_or(f64::INFINITY));
        // レシピに逆さの範囲（min > max）が書かれていても、丸め（clamp）が落ちないように並べ直す
        self.range = if lo <= hi { (lo, hi) } else { (hi, lo) };
        self
    }
    /// 空欄の確定も返す（省略できる項目用。値は空の式）。
    pub fn allow_empty(mut self) -> Self {
        self.allow_empty = true;
        self
    }

    /// 刻みの倍数に丸め、範囲に収める（浮動小数の端数を残さない）。
    fn snap(&self, v: f64, fine: bool) -> f64 {
        let unit = if fine { self.step / 10.0 } else { self.step };
        let v = (v / unit).round() * unit;
        ((v * 1e6).round() / 1e6).clamp(self.range.0, self.range.1)
    }

    pub fn show(self, ui: &mut egui::Ui) -> Option<NumEdit> {
        let id = self.id;
        let k_edit = id.with("editing");
        let k_asked = id.with("focus_asked");
        let k_drag = id.with("drag");
        let color = if self.current.is_expr() { COLOR_EXPR } else { ui.visuals().text_color() };
        if ui.data(|d| d.get_temp::<bool>(k_edit)).unwrap_or(false) {
            let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| self.current.to_text());
            let resp = ui.add_sized(
                [self.width, 20.0],
                egui::TextEdit::singleline(&mut text)
                    .id(id.with("edit"))
                    .desired_width(self.width)
                    .text_color(color)
                    .font(egui::TextStyle::Monospace),
            );
            // 編集に入った最初のフレームでフォーカスを取る
            if ui.data(|d| d.get_temp::<bool>(k_asked)).is_none() {
                resp.request_focus();
                ui.data_mut(|d| {
                    d.insert_temp(k_asked, true);
                    d.insert_temp(id, text);
                });
                return None;
            }
            if resp.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text));
                return None;
            }
            ui.data_mut(|d| {
                d.remove::<String>(id);
                d.remove::<bool>(k_edit);
                d.remove::<bool>(k_asked);
            });
            let t = text.trim();
            let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if !cancelled && t != self.current.to_text() && (!t.is_empty() || self.allow_empty) {
                return Some(NumEdit { value: Num::from_text(t), gesture: false });
            }
            return None;
        }

        // 表示モード: 押して離せば文字の編集、ドラッグ・ホイールで値を変える
        let lit = match self.current {
            Num::Lit(v) => Some(*v),
            Num::Expr(_) => None,
        };
        let text = self.current.to_text();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(self.width, 20.0), egui::Sense::click_and_drag());
        let stroke = ui.style().interact(&resp).bg_stroke;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
        painter.text(
            rect.left_center() + egui::vec2(4.0, 0.0),
            egui::Align2::LEFT_CENTER,
            if text.is_empty() { "—" } else { text.as_str() },
            egui::TextStyle::Monospace.resolve(ui.style()),
            if text.is_empty() { COLOR_DIM } else { color },
        );
        if lit.is_some() && (resp.hovered() || resp.dragged()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let resp = resp.on_hover_text(if lit.is_some() {
            format!(
                "クリックで入力 / 左右ドラッグ・ホイールで {} ずつ（Shift で {}）",
                fmt_num(self.step),
                fmt_num(self.step / 10.0)
            )
        } else {
            "式の欄です。クリックで入力（ドラッグ・ホイールでは動きません）".to_string()
        });
        if resp.clicked() {
            ui.data_mut(|d| d.insert_temp(k_edit, true));
            ui.ctx().request_repaint();
            return None;
        }
        let v = lit?;
        let fine = ui.input(|i| i.modifiers.shift);
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(k_drag, (v, 0.0f64)));
        }
        if resp.dragged() {
            let dx = resp.drag_delta().x as f64;
            let (start, acc) = ui.data(|d| d.get_temp::<(f64, f64)>(k_drag)).unwrap_or((v, 0.0));
            // 4 px で 1 刻み（Shift の間は 1/10 刻み）。途中で Shift を押し替えても続きから動く
            let unit = if fine { self.step / 10.0 } else { self.step };
            let acc = acc + dx / 4.0 * unit;
            ui.data_mut(|d| d.insert_temp(k_drag, (start, acc)));
            let nv = self.snap(start + acc, fine);
            return ((nv - v).abs() > 1e-9).then(|| NumEdit { value: Num::lit(nv), gesture: true });
        }
        if resp.hovered() {
            // ホイールの刻み（マウスは 1 ノッチ = 1、タッチパッドは 40 pt ごとに 1）。
            // Shift+ホイールは横向きで届くことがあるので、縦横の大きい方を使う
            let mut ticks = 0.0f32;
            let mut points = 0.0f32;
            let mut wheel_shift = false;
            ui.input(|i| {
                for e in &i.raw.events {
                    if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = e {
                        wheel_shift |= modifiers.shift;
                        let a = if delta.y.abs() >= delta.x.abs() { delta.y } else { delta.x };
                        match unit {
                            egui::MouseWheelUnit::Point => points += a,
                            _ => ticks += if a.abs() < 1.0 { a.signum() } else { a.round() },
                        }
                    }
                }
            });
            if points != 0.0 {
                let k_acc = id.with("wheel_acc");
                let acc = ui.data(|d| d.get_temp::<f32>(k_acc)).unwrap_or(0.0) + points;
                let n = (acc / 40.0).trunc();
                ticks += n;
                ui.data_mut(|d| d.insert_temp(k_acc, acc - n * 40.0));
            }
            // 欄の上のホイールはパネルのスクロールに使わない
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            let amount = ticks;
            if amount != 0.0 {
                ui.ctx().data_mut(|dd| dd.insert_temp(wheel_id(), std::time::Instant::now()));
                let fine = fine || wheel_shift;
                let unit = if fine { self.step / 10.0 } else { self.step };
                let nv = self.snap(v + amount as f64 * unit, fine);
                return ((nv - v).abs() > 1e-9).then(|| NumEdit { value: Num::lit(nv), gesture: true });
            }
        }
        None
    }
}

/// 任意の文字列を入力する欄（確定時だけ返す）。
pub fn text_field(ui: &mut egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, current: &str, width: f32, hint: &str) -> Option<String> {
    let id = ui.make_persistent_id(id_salt);
    let mut text = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| current.to_string());
    let resp = ui.add_sized(
        [width, 20.0],
        egui::TextEdit::singleline(&mut text)
            .id(id.with("edit"))
            .desired_width(width)
            .hint_text(hint),
    );
    if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        None
    } else {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        (resp.lost_focus() && text != current).then_some(text)
    }
}

/// 評価値の表示（`= 12.5`）。
pub fn value_label(ui: &mut egui::Ui, v: Option<f64>) {
    match v {
        Some(v) => ui.label(RichText::new(format!("= {}", fmt_num(v))).color(COLOR_DIM).monospace()),
        None => ui.label(RichText::new("= ?").color(COLOR_BAD).monospace()),
    };
}

pub fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(24, 27, 34);
    visuals.panel_fill = Color32::from_rgb(28, 31, 39);
    ctx.set_visuals(visuals);

    #[cfg(target_os = "windows")]
    let candidates = [
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\YuGothR.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
    ];
    #[cfg(target_os = "macos")]
    let candidates = ["/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("jp".to_owned(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "jp".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("jp".to_owned());
            ctx.set_fonts(fonts);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 数値欄の上でホイールを 1 刻み回したときの値（Shift の有無で）。実機の操作ツールでは Shift が届かないので、入力を直接作って確かめる。
    fn wheel_once(shift: bool) -> Option<f64> {
        let ctx = egui::Context::default();
        let num = Num::lit(9.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let mut rect = egui::Rect::NOTHING;
        let mut result = None;
        let mods = egui::Modifiers { shift, ..Default::default() };
        // 1 回目: 配置を知る。2 回目: マウスを欄の上へ。3 回目: ホイール
        for frame in 0..3 {
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            input.events.push(egui::Event::ModifiersChanged(mods));
            if frame >= 1 {
                input.events.push(egui::Event::PointerMoved(rect.center()));
            }
            if frame == 2 {
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: mods,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            let mut out = ctx.run_ui(input, |ui| {
                let field = NumField::new(ui, "t", &num, 80.0).step(Some(0.5));
                let edit = field.show(ui);
                rect = ui.min_rect();
                if frame == 2 {
                    result = edit.and_then(|e| match e.value {
                        Num::Lit(v) => Some(v),
                        _ => None,
                    });
                }
            });
            out.textures_delta.clear();
        }
        result
    }

    /// 数値欄を右へ 40 px ドラッグしたときの最後の値。
    fn drag_right(shift: bool) -> Option<f64> {
        let ctx = egui::Context::default();
        let num = Num::lit(9.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let mut rect = egui::Rect::NOTHING;
        let mut last = None;
        let mods = egui::Modifiers { shift, ..Default::default() };
        for frame in 0..14 {
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            input.events.push(egui::Event::ModifiersChanged(mods));
            let c = rect.center();
            match frame {
                0 => {}
                1 => input.events.push(egui::Event::PointerMoved(c)),
                2 => input.events.push(egui::Event::PointerButton { pos: c, button: egui::PointerButton::Primary, pressed: true, modifiers: mods }),
                3..=12 => input.events.push(egui::Event::PointerMoved(c + egui::vec2(4.0 * (frame - 2) as f32, 0.0))),
                _ => input.events.push(egui::Event::PointerButton { pos: c + egui::vec2(40.0, 0.0), button: egui::PointerButton::Primary, pressed: false, modifiers: mods }),
            }
            let mut out = ctx.run_ui(input, |ui| {
                let edit = NumField::new(ui, "d", &num, 80.0).step(Some(0.5)).show(ui);
                if frame == 0 {
                    rect = ui.min_rect();
                }
                if let Some(NumEdit { value: Num::Lit(v), .. }) = edit {
                    last = Some(v);
                }
            });
            out.textures_delta.clear();
        }
        last
    }

    #[test]
    fn shift_drag_is_fine_adjustment() {
        let (coarse, fine) = (drag_right(false).expect("ドラッグで変わる"), drag_right(true).expect("Shift ドラッグで変わる"));
        let (dc, df) = (coarse - 9.0, fine - 9.0);
        assert!(dc > 0.0 && df > 0.0, "{coarse} {fine}");
        // 同じ距離で 1/10（刻みに丸めるので少しずれてよい）
        assert!((df * 10.0 - dc).abs() <= 0.5 + 1e-9, "{dc} {df}");
    }

    #[test]
    fn shift_wheel_is_fine_adjustment() {
        assert_eq!(wheel_once(false), Some(9.5));
        assert_eq!(wheel_once(true), Some(9.05));
    }
}
