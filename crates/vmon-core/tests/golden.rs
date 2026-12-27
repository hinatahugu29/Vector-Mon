//! 回帰の確認: いまの版で保存したレシピ（tests/golden/*.json）が、のちの版でも同じ SVG・輪郭 SVG になり、
//! 保存し直しても同じ内容になることを固定する。
//!
//! 形を意図して変えたときだけ、`VMON_UPDATE_GOLDEN=1 cargo test -p vmon-core --test golden` で書き直す。
//! レシピの JSON は一度作ったら書き直さない（古い版のレシピとして残す）。
use std::path::{Path, PathBuf};
use vmon_core::eval::{Level, evaluate};
use vmon_core::outline::to_outline_svg;
use vmon_core::recipe::Recipe;
use vmon_core::samples::SAMPLES;
use vmon_core::svg::to_svg;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn slug(i: usize) -> String {
    format!("sample{i:02}")
}

/// 改行の違い（CRLF）を無視して比べる。
fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

#[test]
fn saved_recipes_keep_their_shapes() {
    let update = std::env::var("VMON_UPDATE_GOLDEN").is_ok();
    let d = dir();
    // まだ固定していないサンプルは、いまの内容でレシピを作る
    for (i, (_, json)) in SAMPLES.iter().enumerate() {
        let path = d.join(format!("{}.json", slug(i)));
        if !path.exists() {
            let r = Recipe::from_json_str(json).unwrap();
            std::fs::write(&path, r.to_json_pretty()).unwrap();
        }
    }
    let mut names: Vec<PathBuf> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let mut failures = Vec::new();
    for path in names {
        let json = std::fs::read_to_string(&path).unwrap();
        let r = Recipe::from_json_str(&json).unwrap_or_else(|e| panic!("{}: 読めません: {e}", path.display()));
        let ev = evaluate(&r);
        let errs: Vec<_> = ev.diagnostics.iter().filter(|d| d.level == Level::Error).collect();
        assert!(errs.is_empty(), "{}: {errs:?}", path.display());
        // 保存し直して読んでも同じ（手で書いたレシピもあるので、書式ではなく中身で比べる）
        let again = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
        assert_eq!(again, r, "{}: 保存し直すと内容が変わる", path.display());
        let raw: serde_json::Value = serde_json::from_str(&json).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&r.to_json_pretty()).unwrap();
        assert_eq!(saved, raw, "{}: 保存すると項目が変わる（知らない項目が落ちるなど）", path.display());
        for (ext, out) in [("svg", to_svg(&ev, &r.name)), ("outline.svg", to_outline_svg(&ev, &r.name, 0.02))] {
            let gp = path.with_extension(ext);
            if update || !gp.exists() {
                std::fs::write(&gp, &out).unwrap();
                continue;
            }
            let want = std::fs::read_to_string(&gp).unwrap();
            if norm(&want) != norm(&out) {
                failures.push(gp.display().to_string());
            }
        }
    }
    assert!(failures.is_empty(), "形が変わりました（意図した変更なら VMON_UPDATE_GOLDEN=1 で書き直す）: {failures:?}");
}

#[test]
fn unknown_fields_inside_style_canvas_and_paths_are_kept() {
    let json = r#"{ "format": "vector-mon/recipe", "version": 1,
        "canvas": { "width": 24, "height": 24, "grid": 4 },
        "style": { "stroke": "currentColor", "dash": [2, 1] },
        "entities": [ { "id": "p", "type": "path", "style": { "blend": "multiply" },
          "paths": [ { "nodes": [ { "x": 1, "y": 1, "tag": "a" }, { "x": 4, "y": 4 } ], "name": "s" } ] } ] }"#;
    let r = Recipe::from_json_str(json).unwrap();
    let mut u = r.unknown_fields();
    u.sort();
    assert_eq!(u, ["canvas.grid", "p.paths.0.0.tag", "p.paths.0.name", "p.style.blend", "style.dash"]);
    let saved: serde_json::Value = serde_json::from_str(&r.to_json_pretty()).unwrap();
    assert_eq!(saved["style"]["dash"], serde_json::json!([2, 1]));
    assert_eq!(saved["entities"][0]["paths"][0]["nodes"][0]["tag"], "a");
    assert_eq!(saved["canvas"]["grid"], 4);
}
