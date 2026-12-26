//! 切り抜き（subtract / intersect）の確認。
use vmon_core::eval::{Level, evaluate};
use vmon_core::recipe::{Modifier, Num, Recipe};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::samples::SAMPLES;
use vmon_core::svg::to_svg;

pub fn sample(name: &str) -> Recipe {
    let s = SAMPLES.iter().find(|s| s.0.starts_with(name)).unwrap();
    Recipe::from_json_str(s.1).unwrap()
}

/// 24x24 を 240px で描き、アイコン座標 (x, y) のアルファを返す。
pub fn alpha(r: &Recipe, x: f64, y: f64) -> u8 {
    let ev = evaluate(r);
    let pm = render_icon(&ev, 240, &RenderOptions { foreground: [0, 0, 0, 255], background: None }).unwrap();
    pm.pixel((x * 10.0) as u32, (y * 10.0) as u32).unwrap().alpha()
}

fn errors(r: &Recipe) -> Vec<String> {
    evaluate(r).diagnostics.into_iter().filter(|d| d.level == Level::Error).map(|d| d.message).collect()
}

/// 塗った矩形と、型にする円の最小レシピ。
pub fn rect_and_circle(kind: &str) -> Recipe {
    let json = format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "name": "t",
        "style": {{ "stroke": "none", "fill": "currentColor" }},
        "entities": [
          {{ "id": "box", "type": "rect", "x": 4, "y": 4, "w": 16, "h": 16 }},
          {{ "id": "hole", "type": "circle", "cx": 12, "cy": 12, "r": 4 }}
        ],
        "modifiers": [ {{ "type": "{kind}", "entities": ["box"], "cutters": ["hole"] }} ] }}"#
    );
    Recipe::from_json_str(&json).unwrap()
}

#[test]
fn subtract_cuts_a_hole_and_hides_the_cutter() {
    let r = rect_and_circle("subtract");
    assert!(errors(&r).is_empty());
    assert_eq!(alpha(&r, 12.0, 12.0), 0, "穴の中心は空く");
    assert_eq!(alpha(&r, 6.0, 6.0), 255, "穴の外は残る");
    let svg = to_svg(&evaluate(&r), "t");
    assert!(svg.contains("<mask id=\"vmon-cut-0\""));
    assert!(svg.contains(r#"<g mask="url(#vmon-cut-0)"><rect"#));
    // 型の円は描かれない（mask の中にだけある）
    assert_eq!(svg.matches("<circle").count(), 1);
}

#[test]
fn intersect_keeps_only_inside() {
    let r = rect_and_circle("intersect");
    assert_eq!(alpha(&r, 12.0, 12.0), 255);
    assert_eq!(alpha(&r, 6.0, 6.0), 0);
}

#[test]
fn gap_and_keep() {
    let mut r = rect_and_circle("subtract");
    r.modifiers[0].gap = Some(Num::Lit(2.0));
    r.modifiers[0].keep = Some(true);
    // 型の円は描かれ（keep）、その周り 2 は空く（gap）
    assert_eq!(alpha(&r, 12.0, 12.0), 255);
    assert_eq!(alpha(&r, 12.0, 17.2), 0, "r=4 から gap 2 の範囲は空く");
    assert_eq!(alpha(&r, 12.0, 18.6), 255, "gap の外は残る");
}

#[test]
fn folder_add_sample_has_gap_around_badge() {
    let r = sample("フォルダに追加");
    assert!(errors(&r).is_empty());
    // 本体の右辺 x=22: バッジ（中心 19,18・半径 4）の近く（y=13）は切れ、遠く（y=8）は残る
    assert_eq!(alpha(&r, 22.0, 13.0), 0);
    assert!(alpha(&r, 22.0, 8.0) > 200);
    // バッジの輪は描かれる
    assert!(alpha(&r, 23.0, 18.0) > 200);
    // パラメータを変えると切り抜きも追随する（gap 0・半径 3 なら y=13 も残る）
    let mut r0 = r.clone();
    r0.parameters.get_mut("gap").unwrap().value = Num::Lit(0.0);
    r0.parameters.get_mut("badge_r").unwrap().value = Num::Lit(3.0);
    assert!(alpha(&r0, 22.0, 13.0) > 200);
}

#[test]
fn mirror_after_subtract_mirrors_the_cut() {
    let json = r#"{ "format": "vector-mon/recipe", "version": 1, "name": "m",
        "style": { "stroke": "none", "fill": "currentColor" },
        "entities": [
          { "id": "bar", "type": "rect", "x": 2, "y": 10, "w": 8, "h": 4 },
          { "id": "notch", "type": "circle", "cx": 4, "cy": 12, "r": 1.5 }
        ],
        "modifiers": [
          { "type": "subtract", "entities": ["bar"], "cutters": ["notch"] },
          { "type": "mirror", "entities": ["bar"], "axis": "vertical" }
        ] }"#;
    let r = Recipe::from_json_str(json).unwrap();
    assert_eq!(alpha(&r, 4.0, 12.0), 0, "左の切り欠き");
    assert_eq!(alpha(&r, 20.0, 12.0), 0, "ミラー先にも切り欠き");
    assert_eq!(alpha(&r, 18.0, 12.0), 255);
    let svg = to_svg(&evaluate(&r), "m");
    assert_eq!(svg.matches("<mask ").count(), 2, "元と鏡像で 2 つの mask");
}

#[test]
fn bad_cut_modifiers_are_reported() {
    let mut r = rect_and_circle("subtract");
    r.modifiers[0].cutters = vec!["nope".into()];
    assert!(errors(&r).iter().any(|m| m.contains("nope")));
    let mut r = rect_and_circle("subtract");
    r.modifiers[0].cutters = vec!["box".into()];
    assert!(errors(&r).iter().any(|m| m.contains("両方")));
    let mut r = rect_and_circle("subtract");
    r.modifiers.push(Modifier { kind: "intersect".into(), entities: vec!["box".into()], ..Default::default() });
    assert!(errors(&r).iter().any(|m| m.contains("cutters")));
}

#[test]
fn rename_updates_cutters_and_roundtrips() {
    let mut r = sample("フォルダに追加");
    r.rename_entity("badge", "dot").unwrap();
    assert_eq!(r.modifiers[0].cutters, ["dot"]);
    assert!(errors(&r).is_empty());
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back, r);
}
