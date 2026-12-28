//! SVG の限定的な読み込み。
use vmon_core::eval::{Level, evaluate};
use vmon_core::import::from_svg;
use vmon_core::recipe::{Num, Recipe};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::samples::SAMPLES;
use vmon_core::svg::to_svg;

fn lit(n: &Option<Num>) -> f64 {
    match n {
        Some(Num::Lit(v)) => *v,
        other => panic!("数ではありません: {other:?}"),
    }
}

#[test]
fn stroke_icon_with_basic_shapes() {
    let svg = r##"<?xml version="1.0"?>
<!-- 線のアイコン -->
<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
  <title>テスト</title>
  <circle cx="11" cy="11" r="8"/>
  <line id="handle" x1="21" y1="21" x2="16.65" y2="16.65"/>
  <rect x="3" y="3" width="6" height="4" rx="1"/>
  <polyline points="4 17 8 13 12 17"/>
  <polygon points="2,2 6,2 4,5" fill="#F00"/>
  <path d="M5 12h14"/>
  <path d="M12 5v14" style="stroke-width: 3; stroke: #112233"/>
</svg>"##;
    let im = from_svg(svg, "t").unwrap();
    let r = &im.recipe;
    assert!(im.notes.is_empty(), "{:?}", im.notes);
    assert_eq!(lit(&Some(r.canvas.width.clone())), 24.0);
    assert_eq!(r.style.stroke.as_deref(), Some("currentColor"));
    assert_eq!(r.style.fill.as_deref(), Some("none"));
    assert_eq!(r.style.cap.as_deref(), Some("round"));
    let kinds: Vec<(&str, &str)> = r.entities.iter().map(|e| (e.id.as_str(), e.kind.as_str())).collect();
    assert_eq!(
        kinds,
        [("circle1", "circle"), ("handle", "line"), ("rect1", "rect"), ("polyline1", "polyline"), ("polyline2", "polyline"), ("line1", "line"), ("line2", "line")]
    );
    assert_eq!(lit(&r.entities[2].r), 1.0);
    assert!(r.entities[4].closed);
    assert_eq!(r.entities[4].style.fill.as_deref(), Some("#ff0000"));
    // H/V の相対・絶対
    assert_eq!((lit(&r.entities[5].x2), lit(&r.entities[5].y2)), (19.0, 12.0));
    assert_eq!(r.entities[6].style.stroke.as_deref(), Some("#112233"));
    assert_eq!(lit(&r.entities[6].style.stroke_width), 3.0);
    // 既定と同じスタイルは書かない
    assert!(r.entities[0].style.is_empty());
    let ev = evaluate(r);
    assert_eq!(ev.error_count(), 0, "{:?}", ev.diagnostics.iter().filter(|d| d.level == Level::Error).collect::<Vec<_>>());
}

#[test]
fn transforms_viewbox_and_groups() {
    let svg = r##"<svg viewBox="10 10 48 48">
  <g transform="translate(10 10) scale(2)" stroke="#000" stroke-width="1" fill="none">
    <circle cx="5" cy="5" r="2"/>
    <circle cx="5" cy="5" r="2" transform="scale(1, 2)"/>
    <g transform="rotate(45)"><line x1="0" y1="0" x2="1" y2="1"/></g>
  </g>
  <text x="0" y="10">A</text>
  <defs><linearGradient id="g"/></defs>
</svg>"##;
    let im = from_svg(svg, "t").unwrap();
    let r = &im.recipe;
    assert_eq!(lit(&Some(r.canvas.width.clone())), 48.0);
    // viewBox の原点 (10,10) を引き、translate(10,10) scale(2) を掛ける
    let c = &r.entities[0];
    assert_eq!((c.kind.as_str(), lit(&c.cx), lit(&c.cy), lit(&c.r)), ("circle", 10.0, 10.0, 4.0));
    assert_eq!(lit(&c.style.stroke_width), 2.0, "線幅にも拡大が掛かる");
    let e = &r.entities[1];
    assert_eq!((e.kind.as_str(), lit(&e.rx), lit(&e.ry)), ("ellipse", 4.0, 8.0));
    // 回転も読む: (0,0)-(1,1) を 45° 回すと (0,0)-(0,√2)、2 倍して原点を戻す
    let l = &r.entities[2];
    assert_eq!(l.kind, "line");
    assert_eq!((lit(&l.x1), lit(&l.y1), lit(&l.x2), lit(&l.y2)), (0.0, 0.0, 0.0, 2.8284));
    assert_eq!(r.entities.len(), 3, "文字は飛ばす");
    let notes = im.notes.join("\n");
    assert!(notes.contains("<text>"), "{notes}");
    // SVG の既定: 塗りは黒
    assert_eq!(r.style.fill.as_deref(), Some("#000000"));
}

#[test]
fn path_arcs_and_curves() {
    let svg = r##"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor">
  <path d="M 2 12 A 10 10 0 0 1 22 12"/>
  <path d="M22 12a10 10 0 0 0-20 0"/>
  <path d="M4 4 C 4 10, 10 10, 10 4 Z"/>
  <path d="M2 20 L8 20 A 3 3 0 0 1 14 20"/>
  <path d="M2 2 A 4 2 0 0 1 10 2"/>
  <path d="M2 8 A 4 2 30 0 1 10 8"/>
  <g transform="translate(1 1) scale(2 1)"><path d="M2 2 A 4 2 0 0 1 10 2"/></g>
</svg>"##;
    let im = from_svg(svg, "t").unwrap();
    let r = &im.recipe;
    // 時計回りの上半円: 中心 (12,12)、180° → 360°
    let a = &r.entities[0];
    assert_eq!(a.kind, "arc");
    assert_eq!((lit(&a.cx), lit(&a.cy), lit(&a.r)), (12.0, 12.0, 10.0));
    assert_eq!((lit(&a.start), lit(&a.end)), (180.0, 360.0));
    // 反時計回りで同じ半円（開始と終了を入れ替えて時計回りにする）
    let b = &r.entities[1];
    assert_eq!(b.kind, "arc");
    assert_eq!((lit(&b.start), lit(&b.end)), (180.0, 360.0));
    // 曲線と、直線につながった円弧はパス（3 次ベジェ曲線）、傾いた楕円の円弧は折れ線
    let c = &r.entities[2];
    assert_eq!(c.kind, "path");
    let sp = &c.paths.as_ref().unwrap()[0];
    assert!(sp.closed);
    assert_eq!(sp.nodes.len(), 2, "閉じた曲線: 始まりと終わりの節点を 1 つにまとめる");
    assert_eq!((lit(&sp.nodes[0].ox), lit(&sp.nodes[0].oy), lit(&sp.nodes[1].ix), lit(&sp.nodes[1].iy)), (4.0, 10.0, 10.0, 10.0));
    assert_eq!(r.entities[3].kind, "path");
    // 楕円の円弧 1 本（軸が縦横）は楕円の円弧: 中心 (6,2)、上半分（180° → 360°）
    let e = &r.entities[4];
    assert_eq!(e.kind, "ellipse");
    assert_eq!((lit(&e.cx), lit(&e.cy), lit(&e.rx), lit(&e.ry)), (6.0, 2.0, 4.0, 2.0));
    assert_eq!((lit(&e.start), lit(&e.end)), (180.0, 360.0));
    // 形も同じ: 端の点 (2,2)・(10,2) と、てっぺん (6,0) を通る
    let ev = evaluate(r);
    let Ok(ee) = &ev.entities[4] else { panic!() };
    let path = vmon_core::render::geom_path(&ee.geom).expect("path");
    let pts: Vec<(f32, f32)> = path.points().iter().map(|q| (q.x, q.y)).collect();
    for (x, y) in [(2.0f32, 2.0f32), (10.0, 2.0), (6.0, 0.0)] {
        assert!(pts.iter().any(|q| (q.0 - x).abs() < 1e-3 && (q.1 - y).abs() < 1e-3), "({x},{y}) {pts:?}");
    }
    assert_eq!(r.entities[5].kind, "polyline");
    // 縦横の拡大の付いた楕円の円弧も楕円の円弧のまま（中心 (13,3)、半径 8 と 2）
    let g = &r.entities[6];
    assert_eq!(g.kind, "ellipse");
    assert_eq!((lit(&g.cx), lit(&g.cy), lit(&g.rx), lit(&g.ry)), (13.0, 3.0, 8.0, 2.0));
    assert_eq!((lit(&g.start), lit(&g.end)), (180.0, 360.0));
    let notes = im.notes.join("\n");
    assert!(notes.contains("曲線"), "{notes}");
    assert!(notes.contains("楕円の円弧"), "{notes}");
    assert!(notes.contains("円弧は、パスの曲線"), "{notes}");
    // 直線につながった円弧: 曲線に直した形が、元の円弧の上にある（時計回りなので上側）
    let ev = evaluate(r);
    let Ok(ee) = &ev.entities[3] else { panic!() };
    let flat = ee.geom.flatten(0.005);
    let pts = &flat[0].0;
    assert!(pts.iter().any(|q| (q.x - 11.0).abs() < 1e-3 && (q.y - 17.0).abs() < 1e-2), "てっぺん (11,17) を通る");
    for q in pts.iter().filter(|q| q.x > 8.0) {
        assert!(((q.dist(vmon_core::geom::p(11.0, 20.0))) - 3.0).abs() < 0.01, "({},{})", q.x, q.y);
        assert!(q.y <= 20.0 + 1e-9);
    }
}

#[test]
fn errors_and_empty() {
    assert!(from_svg("<html></html>", "t").is_err());
    assert!(from_svg("<svg", "t").is_err());
    let im = from_svg(r#"<svg viewBox="0 0 24 24"><text>x</text></svg>"#, "t").unwrap();
    assert!(im.recipe.entities.is_empty());
    assert!(im.notes.iter().any(|n| n.contains("図形がありません")));
}

/// サンプルのレシピ → SVG → 読み込みで、描いた画像がほとんど変わらない（切り抜きのあるものは除く）。
#[test]
fn round_trip_samples_render_the_same() {
    let ro = RenderOptions { foreground: [0, 0, 0, 255], background: None };
    let mut checked = Vec::new();
    for (name, json) in SAMPLES {
        let recipe = Recipe::from_json_str(json).unwrap();
        let ev = evaluate(&recipe);
        let svg = to_svg(&ev, "");
        if svg.contains("<mask") {
            continue;
        }
        let im = from_svg(&svg, "t").unwrap();
        let ev2 = evaluate(&im.recipe);
        assert_eq!(ev2.error_count(), 0, "{name}");
        let (a, b) = (render_icon(&ev, 96, &ro).unwrap(), render_icon(&ev2, 96, &ro).unwrap());
        // アルファが 64 以上違う画素の割合
        let diff = a.data().chunks(4).zip(b.data().chunks(4)).filter(|(p, q)| (p[3] as i32 - q[3] as i32).abs() >= 64).count();
        let total = (96 * 96) as f64;
        assert!((diff as f64) / total < 0.004, "{name}: {diff} 画素違う\n{svg}\n{}", im.recipe.to_json_pretty());
        checked.push(*name);
    }
    assert!(checked.len() >= 6, "{checked:?}");
}

#[test]
fn opacity_is_read_once() {
    let of = |attrs: &str, group: &str| {
        let im = from_svg(&format!(r#"<svg viewBox="0 0 24 24" fill="none" stroke="black"><g {group}><circle cx="12" cy="12" r="5" {attrs}/></g></svg>"#), "t").unwrap();
        let ev = evaluate(&im.recipe);
        (ev.scene[0].style.opacity, im.notes.len())
    };
    assert_eq!(of(r#"fill-opacity="0.25" stroke-opacity="0.25""#, ""), (0.25, 0));
    // 塗りだけの図形は fill-opacity だけ、線だけの図形は stroke-opacity だけが効く
    assert_eq!(of(r#"fill="red" stroke="none" fill-opacity="0.5" stroke-opacity="0.1""#, ""), (0.5, 0));
    assert_eq!(of(r#"fill-opacity="0.1""#, ""), (1.0, 0));
    // opacity は掛け合わさり、stroke-opacity は置き換わる
    assert_eq!(of(r#"opacity="0.5" stroke-opacity="0.5""#, r#"opacity="0.5" stroke-opacity="0.1""#), (0.125, 0));
    // 同じ要素の属性と style は、style だけが効く
    assert_eq!(of(r#"opacity="0.5" style="opacity: 50%""#, ""), (0.5, 0));
    // 線と塗りで違うときは知らせる
    assert_eq!(of(r#"fill="red" fill-opacity="0.2" stroke-opacity="0.8""#, ""), (0.8, 1));
}

#[test]
fn exported_samples_keep_their_opacity() {
    for (name, json) in SAMPLES {
        let ev = evaluate(&Recipe::from_json_str(json).unwrap());
        let back = evaluate(&from_svg(&to_svg(&ev, name), name).unwrap().recipe);
        let ops = |ev: &vmon_core::Evaluation| {
            let mut v: Vec<i64> = ev.scene.iter().filter(|i| !i.construction && !i.cutter).map(|i| (i.style.opacity * 100.0).round() as i64).collect();
            v.sort();
            v.dedup();
            v
        };
        assert_eq!(ops(&ev), ops(&back), "{name}");
    }
}

/// 24×24 の SVG を読んで 1 倍で描き、点 (x, y) が塗られているかと、注意を返す。
fn painted(body: &str, points: &[(u32, u32)]) -> (Vec<bool>, Vec<String>) {
    let im = from_svg(&format!(r#"<svg viewBox="0 0 24 24">{body}</svg>"#), "t").unwrap();
    let ev = evaluate(&im.recipe);
    assert_eq!(ev.error_count(), 0, "{:?}", ev.diagnostics);
    let px = render_icon(&ev, 24, &RenderOptions::from_eval(&ev, [0, 0, 0, 255])).unwrap();
    (points.iter().map(|(x, y)| px.pixel(*x, *y).unwrap().alpha() > 128).collect(), im.notes)
}

#[test]
fn compact_arc_flags() {
    // 旗の後ろに空白のない書き方（SVGO など）は、空白のある書き方と同じ形になる
    let read = |d: &str| from_svg(&format!(r#"<svg viewBox="0 0 24 24"><path d="{d}"/></svg>"#), "t").unwrap().recipe.entities;
    assert_eq!(read("M12 22a10 10 0 100-20 10 10 0 000 20z"), read("M12 22a10 10 0 1 0 0 -20 10 10 0 0 0 0 20z"));
    assert_eq!(read("M4 12A8 8 0 0120 12"), read("M4 12A8 8 0 0 1 20 12"));
    assert_eq!(read("M4 12a8 8 0 01.5-3l2 2"), read("M4 12a8 8 0 0 1 .5 -3l2 2"));
}

#[test]
fn filled_holes_stay_holes() {
    let at = [(4, 4), (12, 12)];
    let ring = |d: &str, a: &str| painted(&format!(r#"<path {a} d="{d}"/>"#), &at);
    // 逆回りの内側は穴、同じ向きなら塗られる（nonzero）
    assert_eq!(ring("M2 2h20v20H2zM6 6v12h12V6z", "").0, [true, false]);
    assert_eq!(ring("M2 2h20v20H2zM6 6h12v12H6z", "").0, [true, true]);
    // evenodd は、向きに関わらず穴。内側の内側はまた塗る
    assert_eq!(ring("M2 2h20v20H2zM6 6h12v12H6z", r#"fill-rule="evenodd""#), (vec![true, false], vec![]));
    assert_eq!(ring("M2 2h20v20H2zM6 6h12v12H6zM10 10h4v4h-4z", r#"fill-rule="evenodd""#).0, [true, true]);
    // 円弧だけの穴
    assert_eq!(ring("M2 2h20v20H2zM18 12a6 6 0 1 0-12 0 6 6 0 1 0 12 0", "").0, [true, false]);
    // 輪郭が交わる evenodd は、同じにできないかもしれないと知らせる
    assert_eq!(ring("M2 2h12v12H2zM8 8h12v12H8z", r#"fill-rule="evenodd""#).1.len(), 1);
    // 離れた形は、今までどおり別々の図形
    let im = from_svg(r#"<svg viewBox="0 0 24 24"><path d="M2 2h4v4H2zM10 2h4v4h-4z"/></svg>"#, "t").unwrap();
    assert_eq!(im.recipe.entities.len(), 2);
}

#[test]
fn hidden_percent_dash_and_big_radius() {
    let line = |a: &str| painted(&format!(r#"<g stroke="black" stroke-width="4"><path d="M2 12h20" {a}/></g>"#), &[(12, 12)]);
    assert_eq!(line("").0, [true]);
    for a in [r#"display="none""#, r#"visibility="hidden""#, r#"style="display: none""#] {
        let (px, notes) = line(a);
        assert!(px == [false] && notes[0].contains("非表示"), "{a}: {notes:?}");
    }
    // visibility は子で戻せるが、display は戻せない
    let child = |g: &str, c: &str| painted(&format!(r#"<g {g}><rect width="24" height="24" {c}/></g>"#), &[(12, 12)]).0[0];
    assert!(child(r#"visibility="hidden""#, r#"visibility="visible""#));
    assert!(!child(r#"display="none""#, r#"display="inline""#));
    assert!(line(r#"stroke-dasharray="4 3""#).1[0].contains("破線"));
    assert!(line(r#"stroke-dasharray="none""#).1.is_empty());
    // 割合は viewBox に対して
    assert_eq!(painted(r#"<circle cx="50%" cy="25%" r="10%"/>"#, &[(12, 6), (12, 12)]).0, [true, false]);
    // 大きすぎる rx は幅の半分・高さの半分まで（横と縦が違えば楕円の角）
    let im = from_svg(r#"<svg viewBox="0 0 24 24"><rect x="4" y="4" width="8" height="8" rx="99"/></svg>"#, "t").unwrap();
    assert_eq!(lit(&im.recipe.entities[0].r), 4.0);
    assert_eq!(painted(r#"<rect x="2" y="8" width="20" height="8" rx="99"/>"#, &[(12, 12), (3, 9)]).0, [true, false]);
}
