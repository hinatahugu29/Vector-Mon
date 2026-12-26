//! ブーリアン第 2 段階（輪郭化と合成）の確認。合成した形を塗った画像が、通常の描画と一致するかを見る。
use vmon_core::eval::evaluate;
use vmon_core::outline::{DEFAULT_TOL, outline, render_outline, to_outline_svg};
use vmon_core::recipe::{Num, Recipe};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::samples::SAMPLES;

/// (はっきり食い違う画素の数, どちらかで塗られている画素の数)
fn mismatch(r: &Recipe) -> (usize, usize) {
    let ev = evaluate(r);
    let a = render_icon(&ev, 240, &RenderOptions { foreground: [0, 0, 0, 255], background: None }).unwrap();
    let o = outline(&ev, DEFAULT_TOL);
    let b = render_outline(&o, &ev, 240, [0, 0, 0, 255]).unwrap();
    let mut bad = 0;
    let mut ink = 0;
    for (pa, pb) in a.pixels().iter().zip(b.pixels()) {
        let (x, y) = (pa.alpha() as i32, pb.alpha() as i32);
        if x > 0 || y > 0 {
            ink += 1;
        }
        if (x - y).abs() > 128 {
            bad += 1;
        }
    }
    (bad, ink)
}

fn assert_matches(r: &Recipe) {
    let (bad, ink) = mismatch(r);
    assert!(ink > 500, "{}: 何も描かれていない", r.name);
    assert!(
        (bad as f64) < ink as f64 * 0.005,
        "{}: 輪郭と描画が食い違う画素 {bad} / {ink}",
        r.name
    );
}

#[test]
fn outline_matches_rendering_for_all_samples() {
    for (_, json) in SAMPLES {
        let mut r = Recipe::from_json_str(json).unwrap();
        // 輪郭は形だけを扱い不透明度を含めない（注意を出す）ので、形の比較では不透明にする
        r.style.opacity = None;
        for e in &mut r.entities {
            e.style.opacity = None;
        }
        assert_matches(&r);
    }
}

#[test]
fn outline_follows_parameters() {
    let base = Recipe::from_json_str(SAMPLES.iter().find(|s| s.0.starts_with("フォルダに追加")).unwrap().1).unwrap();
    for (name, v) in [("gap", 0.0), ("gap", 3.0), ("badge_r", 6.0), ("stroke_width", 1.0), ("radius", 0.0)] {
        let mut r = base.clone();
        r.parameters.get_mut(name).unwrap().value = Num::Lit(v);
        assert_matches(&r);
    }
    let gear = Recipe::from_json_str(SAMPLES.iter().find(|s| s.0.starts_with("歯車")).unwrap().1).unwrap();
    for t in [5.0, 12.0] {
        let mut r = gear.clone();
        r.parameters.get_mut("teeth").unwrap().value = Num::Lit(t);
        assert_matches(&r);
    }
}

#[test]
fn outline_of_subtract_has_a_hole() {
    let json = r#"{ "format": "vector-mon/recipe", "version": 1, "name": "t",
        "style": { "stroke": "none", "fill": "currentColor" },
        "entities": [
          { "id": "box", "type": "rect", "x": 4, "y": 4, "w": 16, "h": 16 },
          { "id": "hole", "type": "circle", "cx": 12, "cy": 12, "r": 4 }
        ],
        "modifiers": [ { "type": "subtract", "entities": ["box"], "cutters": ["hole"] } ] }"#;
    let r = Recipe::from_json_str(json).unwrap();
    let o = outline(&evaluate(&r), DEFAULT_TOL);
    assert_eq!(o.shapes.len(), 1, "形は 1 つ");
    assert_eq!(o.shapes[0].len(), 2, "外周と穴");
    // 面積: 16*16 - π*4^2
    let area: f64 = o.shapes[0].iter().map(|c| signed_area(c)).sum::<f64>().abs();
    let expect = 256.0 - std::f64::consts::PI * 16.0;
    // 円を許容誤差 0.02 の折れ線にするため、面積は 約 2/3 × 0.02 × 周長（≒0.34）だけずれ得る
    assert!((area - expect).abs() < 0.5, "面積 {area} / 期待 {expect}");
    assert_matches(&r);
    // intersect は円だけ残る
    let r2 = Recipe::from_json_str(&json.replace("subtract", "intersect")).unwrap();
    let o2 = outline(&evaluate(&r2), DEFAULT_TOL);
    let a2: f64 = o2.shapes.iter().flatten().map(|c| signed_area(c)).sum::<f64>().abs();
    assert!((a2 - std::f64::consts::PI * 16.0).abs() < 0.5, "{a2}");
}

fn signed_area(c: &[[f64; 2]]) -> f64 {
    let n = c.len();
    (0..n).map(|i| {
        let (a, b) = (c[i], c[(i + 1) % n]);
        a[0] * b[1] - b[0] * a[1]
    }).sum::<f64>() / 2.0
}

#[test]
fn outline_svg_is_a_single_path() {
    let r = Recipe::from_json_str(SAMPLES[0].1).unwrap();
    let svg = to_outline_svg(&evaluate(&r), "フォルダ", DEFAULT_TOL);
    assert_eq!(svg.matches("<path ").count(), 1);
    assert!(!svg.contains("stroke"));
    assert!(svg.contains(r#"fill-rule="nonzero""#));
    assert!(svg.trim_end().ends_with("</svg>"));
    let d = svg.split("d=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(d.starts_with('M') && d.ends_with('Z'));
    assert!(d.len() < 20_000, "パスが大きすぎる: {}", d.len());
}

#[test]
fn multiple_colors_are_reported() {
    let json = r##"{ "format": "vector-mon/recipe", "version": 1, "name": "c",
        "entities": [
          { "id": "a", "type": "circle", "cx": 8, "cy": 12, "r": 4 },
          { "id": "b", "type": "circle", "cx": 16, "cy": 12, "r": 4, "style": { "stroke": "#ff0000" } }
        ] }"##;
    let o = outline(&evaluate(&Recipe::from_json_str(json).unwrap()), DEFAULT_TOL);
    assert!(o.notes.iter().any(|n| n.contains("1 色")));
}
