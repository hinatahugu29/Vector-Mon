//! 色の検査: 固定色（currentColor でない色）が、明るい背景・暗い背景で見えにくくないかを調べる。
//!
//! コントラスト比は WCAG の相対輝度で計算する。アイコンなどの図形の目安は 3:1（WCAG 1.4.11）。
//! 背景色を持つレシピは、その背景に対してだけ調べる。

use crate::eval::{Evaluation, Paint};
use crate::recipe::Recipe;

/// 明るい背景・暗い背景の代表（アプリのプレビューと同じ）。
pub const LIGHT_BG: [u8; 4] = [255, 255, 255, 255];
pub const DARK_BG: [u8; 4] = [17, 24, 39, 255];
/// 図形の見分けに要るコントラスト比の目安。
pub const MIN_CONTRAST: f64 = 3.0;

fn channel(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// 相対輝度（0〜1）。
pub fn luminance(c: [u8; 4]) -> f64 {
    0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
}

/// 色 `fg`（不透明度 `alpha` を背景に重ねた色）と背景 `bg` のコントラスト比（1〜21）。
pub fn contrast(fg: [u8; 4], alpha: f64, bg: [u8; 4]) -> f64 {
    let a = (fg[3] as f64 / 255.0) * alpha.clamp(0.0, 1.0);
    let mix = |f: u8, b: u8| (f as f64 * a + b as f64 * (1.0 - a)).round() as u8;
    let shown = [mix(fg[0], bg[0]), mix(fg[1], bg[1]), mix(fg[2], bg[2]), 255];
    let (l1, l2) = (luminance(shown), luminance(bg));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn hex(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
    }
}

/// 色についての注意（見えにくい固定色、固定色と currentColor の混在）。
pub fn color_notes(recipe: &Recipe, ev: &Evaluation) -> Vec<String> {
    let mut used: Vec<([u8; 4], f64, Vec<String>)> = Vec::new();
    let mut current = false;
    for item in &ev.scene {
        if item.construction || item.cutter {
            continue;
        }
        let id = recipe.entities.get(item.entity).map(|e| e.id.clone()).unwrap_or_default();
        let stroked = item.style.width > 0.0;
        for (p, on) in [(item.style.fill, true), (item.style.stroke, stroked)] {
            if !on {
                continue;
            }
            match p {
                Paint::None => {}
                Paint::Current => current = true,
                Paint::Rgba(c) => match used.iter_mut().find(|(u, a, _)| *u == c && (*a - item.style.opacity).abs() < 1e-9) {
                    Some((_, _, ids)) => {
                        if !ids.contains(&id) {
                            ids.push(id.clone());
                        }
                    }
                    None => used.push((c, item.style.opacity, vec![id.clone()])),
                },
            }
        }
    }
    let mut notes = Vec::new();
    let backgrounds: Vec<(&str, [u8; 4])> = match ev.background {
        Some(bg) => vec![("背景色", bg)],
        None => vec![("明るい背景", LIGHT_BG), ("暗い背景", DARK_BG)],
    };
    for (c, alpha, ids) in &used {
        let weak: Vec<String> = backgrounds
            .iter()
            .filter_map(|(name, bg)| {
                let r = contrast(*c, *alpha, *bg);
                (r < MIN_CONTRAST).then(|| format!("{name}で {r:.1}:1"))
            })
            .collect();
        if !weak.is_empty() {
            let alpha_note = if *alpha < 1.0 { format!("（不透明度 {}）", crate::recipe::fmt_num(*alpha)) } else { String::new() };
            notes.push(format!(
                "{}{alpha_note}は見えにくい: {}（目安 {MIN_CONTRAST}:1 以上。図形: {}）",
                hex(*c),
                weak.join("、"),
                ids.join(", ")
            ));
        }
    }
    if current && !used.is_empty() && ev.background.is_none() {
        notes.push("currentColor と固定色が混ざっています。固定色は文字色（テーマ）に合わせて変わりません".into());
    }
    notes
}
