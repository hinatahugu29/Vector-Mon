//! 小さな UI 部品（数値・式の入力欄、フォント設定）。

use eframe::egui::{self, Color32, RichText};
use vmon_core::recipe::{Num, fmt_num};

pub const COLOR_OK: Color32 = Color32::from_rgb(134, 239, 172);
pub const COLOR_BAD: Color32 = Color32::from_rgb(248, 113, 113);
pub const COLOR_WARN: Color32 = Color32::from_rgb(250, 204, 21);
pub const COLOR_EXPR: Color32 = Color32::from_rgb(251, 146, 60);
pub const COLOR_DIM: Color32 = Color32::from_rgb(148, 163, 184);
pub const COLOR_SET: Color32 = Color32::from_rgb(96, 165, 250);

/// 数値または式を入力する欄。確定（Enter・フォーカスを外す）したときだけ新しい値を返す。
pub fn num_field(ui: &mut egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, current: &Num, width: f32) -> Option<Num> {
    let id = ui.make_persistent_id(id_salt);
    let mut text = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| current.to_text());
    let color = if current.is_expr() { COLOR_EXPR } else { ui.visuals().text_color() };
    let resp = ui.add_sized(
        [width, 20.0],
        egui::TextEdit::singleline(&mut text)
            .id(id.with("edit"))
            .desired_width(width)
            .text_color(color)
            .font(egui::TextStyle::Monospace),
    );
    if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        None
    } else {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        if resp.lost_focus() && text.trim() != current.to_text() && !text.trim().is_empty() {
            Some(Num::from_text(&text))
        } else {
            None
        }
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
