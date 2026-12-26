//! 名前付きの色・不透明度・コントラストの検査。
use vmon_core::color::{color_notes, contrast};
use vmon_core::eval::{Level, Paint, evaluate};
use vmon_core::recipe::{Num, Recipe};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::set::IconSet;
use vmon_core::svg::to_svg;

fn recipe(extra: &str, entities: &str) -> Recipe {
    Recipe::from_json_str(&format!(
        r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }}, {extra}
             "style": {{ "stroke": "currentColor", "fill": "none", "stroke_width": 2 }},
             "entities": [{entities}] }}"#
    ))
    .unwrap()
}

fn errors(r: &Recipe) -> Vec<String> {
    evaluate(r).diagnostics.iter().filter(|d| d.level == Level::Error).map(|d| format!("{}: {}", d.place, d.message)).collect()
}

#[test]
fn named_colors_resolve_and_bad_names_are_errors() {
    let r = recipe(
        r##""colors": { "accent": "#2563eb" },"##,
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 6, "style": { "fill": "$accent", "stroke": "none" } }"#,
    );
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let ev = evaluate(&r);
    assert_eq!(ev.scene[0].style.fill, Paint::Rgba([0x25, 0x63, 0xeb, 255]));
    assert!(to_svg(&ev, "").contains(r##"fill="#2563eb""##));
    // 未定義の名前・不正な値・名前の連鎖はエラー
    let mut bad = r.clone();
    bad.entities[0].style.fill = Some("$nope".into());
    assert!(errors(&bad).iter().any(|e| e.contains("$nope") && e.contains("accent")), "{:?}", errors(&bad));
    let mut bad = r.clone();
    bad.colors.insert("x".into(), "#zz".into());
    assert!(errors(&bad).iter().any(|e| e.starts_with("colors.x")));
    let mut bad = r.clone();
    bad.colors.insert("y".into(), "$accent".into());
    assert!(errors(&bad).iter().any(|e| e.starts_with("colors.y")));
    // JSON の往復（colors は省略時に書かない）
    let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
    assert_eq!(back, r);
    assert!(!Recipe::default().to_json_pretty().contains("colors"));
}

#[test]
fn opacity_applies_to_render_and_svg() {
    let r = recipe(
        "",
        r##"{ "id": "a", "type": "rect", "x": 4, "y": 4, "w": 16, "h": 16,
             "style": { "fill": "#000000", "stroke": "none", "opacity": "$o" } }"##,
    );
    let mut r = r;
    r.parameters.0.push(vmon_core::recipe::Param { name: "o".into(), value: Num::Lit(0.4), min: None, max: None, step: None, group: None });
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
    let ev = evaluate(&r);
    let svg = to_svg(&ev, "");
    assert!(svg.contains(r#"fill-opacity="0.4""#), "{svg}");
    let pm = render_icon(&ev, 24, &RenderOptions { foreground: [0, 0, 0, 255], background: None }).unwrap();
    let a = pm.pixel(12, 12).unwrap().alpha();
    assert!((100..=104).contains(&a), "alpha {a}");
    // 範囲外はエラー
    r.parameters.0.last_mut().unwrap().value = Num::Lit(1.5);
    assert!(errors(&r).iter().any(|e| e.contains("opacity")));
    // 輪郭 SVG は不透明度を含めない旨を出す
    r.parameters.0.last_mut().unwrap().value = Num::Lit(0.4);
    let o = vmon_core::outline::outline(&evaluate(&r), vmon_core::outline::DEFAULT_TOL);
    assert!(o.notes.iter().any(|n| n.contains("不透明度")));
}

#[test]
fn contrast_notes() {
    assert!((contrast([0, 0, 0, 255], 1.0, [255, 255, 255, 255]) - 21.0).abs() < 0.01);
    // 黄色は明るい背景で見えにくい。currentColor だけなら注意なし
    let r = recipe(
        r##""colors": { "warn": "#facc15" },"##,
        r#"{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 4, "style": { "stroke": "$warn" } },
           { "id": "ring", "type": "circle", "cx": 12, "cy": 12, "r": 8 }"#,
    );
    let notes = color_notes(&r, &evaluate(&r));
    assert!(notes.iter().any(|n| n.contains("#facc15") && n.contains("明るい背景") && n.contains("dot")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("currentColor と固定色")));
    assert!(!notes.iter().any(|n| n.contains("暗い背景")), "{notes:?}");
    // 背景色を持てば、その背景だけで調べる
    let mut r2 = r.clone();
    r2.canvas.background = Some("#111827".into());
    let notes = color_notes(&r2, &evaluate(&r2));
    assert!(notes.is_empty(), "{notes:?}");
    for (name, json) in vmon_core::samples::SAMPLES {
        let s = Recipe::from_json_str(json).unwrap();
        assert!(color_notes(&s, &evaluate(&s)).is_empty(), "{name}");
    }
}

#[test]
fn set_colors_override_and_split_back() {
    let set = IconSet::from_json_str(
        r##"{ "format": "vector-mon/set", "version": 1, "colors": { "accent": "#dc2626", "unused": "#000000" }, "icons": [] }"##,
    )
    .unwrap();
    let r = recipe(
        r##""colors": { "accent": "#2563eb" },"##,
        r#"{ "id": "a", "type": "circle", "cx": 12, "cy": 12, "r": 6, "style": { "stroke": "$accent" } }"#,
    );
    let applied = set.apply(&r);
    assert_eq!(applied.colors.get("accent").unwrap(), "#dc2626");
    assert!(!applied.colors.contains_key("unused"));
    let mut edited = applied.clone();
    edited.colors.insert("accent".into(), "#16a34a".into());
    let (raw, _, colors) = set.split(&edited, &r);
    assert_eq!(raw, r);
    assert_eq!(colors.get("accent").unwrap(), "#16a34a");
    assert_eq!(colors.get("unused").unwrap(), "#000000");
}
