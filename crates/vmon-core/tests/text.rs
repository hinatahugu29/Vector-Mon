//! 文字をパスにする。フォントは Windows に入っているものを使う（なければ飛ばす）。
use vmon_core::eval::{Level, evaluate};
use vmon_core::geom::p;
use vmon_core::recipe::Recipe;
use vmon_core::text::text_to_path;

fn font(name: &str) -> Option<Vec<u8>> {
    let path = format!("C:/Windows/Fonts/{name}");
    match std::fs::read(&path) {
        Ok(d) => Some(d),
        Err(_) => {
            eprintln!("{path} がないので飛ばします");
            None
        }
    }
}

fn recipe_with(e: vmon_core::recipe::Entity) -> Recipe {
    let mut r = Recipe::from_json_str(r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 }, "entities": [] }"#).unwrap();
    r.entities.push(e);
    r
}

#[test]
fn latin_text_becomes_a_filled_path_with_holes() {
    let Some(data) = font("arial.ttf") else { return };
    let t = text_to_path(&data, "Ao", 2.0, 18.0, 16.0, true, "text1".into()).unwrap();
    assert!(t.missing.is_empty());
    let sps = t.entity.paths.as_ref().unwrap();
    assert_eq!(sps.len(), 4, "A と o はそれぞれ外周と穴");
    assert!(sps.iter().all(|s| s.closed));
    assert_eq!(t.entity.style.fill.as_deref(), Some("currentColor"));
    let r = recipe_with(t.entity);
    let ev = evaluate(&r);
    assert!(ev.diagnostics.iter().all(|d| d.level != Level::Error), "{:?}", ev.diagnostics);
    let g = &ev.entities[0].as_ref().unwrap().geom;
    // ベースライン 18 の上に乗る（y が下向きのキャンバスへ反転している）
    let ys: Vec<f64> = g.flatten(0.05).iter().flat_map(|(v, _)| v.iter().map(|q| q.y)).collect();
    let (top, bottom) = ys.iter().fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
    assert!((bottom - 18.0).abs() < 0.3 && top > 4.0 && top < 8.0, "{top} {bottom}");
    // o の穴は外、o の線は内（o は A の右）
    let xs: Vec<f64> = g.flatten(0.05)[2].0.iter().map(|q| q.x).collect();
    let (l, rr) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    let cx = (l + rr) / 2.0;
    assert!(!g.contains(p(cx, 14.0)), "o の穴");
    assert!(g.contains(p(l + 0.4, 14.0)), "o の左の線");
    // 空白だけ・字形がない文字
    assert!(text_to_path(&data, "  ", 0.0, 0.0, 12.0, true, "x".into()).is_err());
    assert!(text_to_path(b"not a font", "A", 0.0, 0.0, 12.0, true, "x".into()).is_err());
}

#[test]
fn japanese_text_and_line_breaks() {
    let Some(data) = font("YuGothM.ttc") else { return };
    let one = text_to_path(&data, "あ", 0.0, 20.0, 16.0, true, "t".into()).unwrap();
    let two = text_to_path(&data, "あ\nあ", 0.0, 20.0, 16.0, true, "t".into()).unwrap();
    let n = one.entity.paths.as_ref().unwrap().len();
    assert!(n >= 1);
    assert_eq!(two.entity.paths.as_ref().unwrap().len(), 2 * n, "2 行目にも同じ字形");
    assert!(two.line_height > 16.0);
    let r = recipe_with(two.entity);
    let svg = vmon_core::svg::to_svg(&evaluate(&r), "");
    assert!(svg.contains(" C"), "曲線のまま書き出す");
}

#[test]
fn kern_table_tightens_pairs() {
    let Some(data) = font("arial.ttf") else { return };
    let right_edge = |kerning: bool| {
        let t = text_to_path(&data, "AV", 0.0, 20.0, 20.0, kerning, "t".into()).unwrap();
        let r = recipe_with(t.entity.clone());
        let g = evaluate(&r).entities[0].as_ref().unwrap().geom.clone();
        let x = g.flatten(0.05).iter().flat_map(|(v, _)| v.iter().map(|q| q.x)).fold(f64::MIN, f64::max);
        (x, t)
    };
    let (loose, t0) = right_edge(false);
    let (tight, t1) = right_edge(true);
    assert!(t0.has_kern && t0.kerned == 0);
    assert_eq!(t1.kerned, 1);
    // Arial の AV は -152 / 2048 em。大きさ 20 なら約 1.48 詰まる
    assert!((loose - tight - 152.0 / 2048.0 * 20.0).abs() < 0.01, "{loose} {tight}");
    // kern 表のないフォント
    if let Some(yu) = font("YuGothM.ttc") {
        let t = text_to_path(&yu, "AV", 0.0, 20.0, 20.0, true, "t".into()).unwrap();
        assert!(!t.has_kern && t.kerned == 0);
    }
}
