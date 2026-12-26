//! アイコンセット（共通パラメータ・一括書き出し）の確認。
use std::path::PathBuf;

use vmon_core::constraints::ConstraintState;
use vmon_core::eval::{Level, evaluate};
use vmon_core::recipe::{Num, Recipe};
use vmon_core::set::{ExportOptions, IconSet, export_set, load_set};

fn set_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/sets/basic.json")
}

fn clean(r: &Recipe) -> bool {
    let ev = evaluate(r);
    ev.diagnostics.iter().all(|d| d.level != Level::Error)
        && ev.constraints.iter().all(|c| c.state == ConstraintState::Satisfied)
}

#[test]
fn basic_set_loads_and_every_icon_is_clean() {
    let (set, icons) = load_set(&set_path()).unwrap();
    assert_eq!(icons.len(), 12);
    for icon in &icons {
        let r = icon.recipe.as_ref().unwrap_or_else(|e| panic!("{}: {e}", icon.rel));
        assert!(clean(&set.apply(r)), "{}", icon.rel);
    }
}

#[test]
fn shared_parameters_override_and_follow() {
    let (mut set, icons) = load_set(&set_path()).unwrap();
    // 共通の線幅を変えると全アイコンの線幅が変わり、拘束は満たしたまま
    set.parameters.get_mut("stroke_width").unwrap().value = Num::Lit(1.5);
    set.parameters.get_mut("padding").unwrap().value = Num::Lit(3.0);
    for icon in &icons {
        let r = set.apply(icon.recipe.as_ref().unwrap());
        let ev = evaluate(&r);
        assert_eq!(ev.default_style.width, 1.5, "{}", icon.rel);
        assert_eq!(ev.padding, 3.0, "{}", icon.rel);
        assert!(clean(&r), "{}", icon.rel);
    }
    // レシピ自体は変わらない（単体で開けば元の値）
    let folder = icons[0].recipe.as_ref().unwrap();
    assert_eq!(folder.parameters.get("stroke_width").unwrap().value, Num::Lit(2.0));
    assert_eq!(set.overridden(folder), ["padding", "stroke_width", "radius"]);
}

#[test]
fn set_canvas_and_new_params() {
    let set = IconSet::from_json_str(
        r#"{ "format": "vector-mon/set", "version": 1, "canvas": { "width": 32, "height": 32 },
             "parameters": { "extra": 5 }, "icons": [] }"#,
    )
    .unwrap();
    let r = set.apply(&Recipe::default());
    let ev = evaluate(&r);
    assert_eq!((ev.width, ev.height), (32.0, 32.0));
    // 参照していない共通パラメータは足さない。参照していれば足す
    assert_eq!(ev.param("extra"), None);
    let mut uses = Recipe::default();
    uses.canvas.padding = Num::Expr("$extra".into());
    assert_eq!(evaluate(&set.apply(&uses)).param("extra"), Some(5.0));
    uses.canvas.padding = Num::Expr("$extra_wide".into());
    assert_eq!(evaluate(&set.apply(&uses)).param("extra"), None);
    assert!(IconSet::from_json_str(r#"{ "format": "x", "version": 1 }"#).is_err());
    assert!(IconSet::from_json_str(r#"{ "format": "vector-mon/set", "version": 9 }"#).is_err());
    // 往復
    let back = IconSet::from_json_str(&set.to_json_pretty()).unwrap();
    assert_eq!(back, set);
    // キャンバスの整数は 24.0 ではなく 24 と書く
    let mut s24 = set.clone();
    s24.canvas = Some(vmon_core::set::SetCanvas { width: Some(24.0), height: None });
    assert!(s24.to_json_pretty().contains("\"width\": 24\n") || s24.to_json_pretty().contains("\"width\": 24,"), "{}", s24.to_json_pretty());
}

#[test]
fn export_writes_all_files_and_reports_missing() {
    let (mut set, mut icons) = load_set(&set_path()).unwrap();
    set.icons.push("nope.json".into());
    icons.push(vmon_core::set::SetIcon {
        rel: "nope.json".into(),
        path: PathBuf::from("nope.json"),
        recipe: Err("読めません".into()),
    });
    let dir = std::env::temp_dir().join(format!("vmon-set-test-{}", std::process::id()));
    let opts = ExportOptions { svg: true, outline_svg: true, png_sizes: vec![32], sprite: false, sheet: false, foreground: [0, 0, 0, 255] };
    let rep = export_set(&set, &icons, &dir, &opts);
    assert_eq!(rep.written.len(), 36);
    assert_eq!(rep.failed.len(), 1);
    assert!(dir.join("gear-outline.svg").exists());
    assert!(std::fs::read_to_string(dir.join("plus.svg")).unwrap().contains("<line"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_png_sizes_sprite_and_sheet() {
    let (set, icons) = load_set(&set_path()).unwrap();
    let dir = std::env::temp_dir().join(format!("vmon-set-sprite-{}", std::process::id()));
    let opts = ExportOptions { svg: false, outline_svg: false, png_sizes: vec![16, 24], sprite: true, sheet: true, foreground: [0, 0, 0, 255] };
    let rep = export_set(&set, &icons, &dir, &opts);
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    // PNG 2 サイズ × 12 + sprite.svg + preview.html
    assert_eq!(rep.written.len(), icons.len() * 2 + 2);
    assert!(dir.join("gear-16.png").exists() && dir.join("gear-24.png").exists());
    let sprite = std::fs::read_to_string(dir.join("sprite.svg")).unwrap();
    assert_eq!(sprite.matches("<symbol id=").count(), icons.len());
    assert!(sprite.contains(r#"<symbol id="gear" viewBox="0 0 24 24""#), "{}", &sprite[..400.min(sprite.len())]);
    assert!(!sprite.contains(" width=\"24\""), "symbol に width は付けない");
    // 切り抜きの mask の id はアイコンごとに別
    assert!(!sprite.contains("vmon-cut-"));
    let masks: Vec<&str> = sprite.match_indices("<mask id=\"").map(|(i, _)| &sprite[i + 10..i + 40]).collect();
    assert!(!masks.is_empty());
    let mut uniq = masks.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), masks.len(), "{masks:?}");
    let html = std::fs::read_to_string(dir.join("preview.html")).unwrap();
    assert!(html.contains("<use href=\"#gear\"/>") && html.contains("class=\"dark\""));
    assert!(!html.contains("display: none"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_is_the_inverse_of_apply() {
    let (set, icons) = load_set(&set_path()).unwrap();
    for icon in &icons {
        let orig = icon.recipe.as_ref().unwrap();
        let (raw, shared, _) = set.split(&set.apply(orig), orig);
        assert_eq!(&raw, orig, "{}", icon.rel);
        assert_eq!(shared, set.parameters);
    }
    // 共通パラメータを編集 → セット側だけ変わる。図形の編集 → レシピ側だけ変わる
    let orig = icons[5].recipe.as_ref().unwrap(); // plus（radius を持たない）
    let mut edited = set.apply(orig);
    edited.parameters.get_mut("stroke_width").unwrap().value = Num::Lit(2.5);
    edited.parameters.get_mut("inset").unwrap().value = Num::Lit(4.0);
    let (raw, shared, _) = set.split(&edited, orig);
    assert_eq!(shared.get("stroke_width").unwrap().value, Num::Lit(2.5));
    assert_eq!(raw.parameters.get("stroke_width").unwrap().value, Num::Lit(2.0));
    assert_eq!(raw.parameters.get("inset").unwrap().value, Num::Lit(4.0));
    assert!(raw.parameters.get("radius").is_none());
}

#[test]
fn relative_paths() {
    use std::path::Path;
    use vmon_core::set::relative_path;
    assert_eq!(relative_path(Path::new("C:/a/sets"), Path::new("C:/a/recipes/x.json")), "../recipes/x.json");
    assert_eq!(relative_path(Path::new("C:/a"), Path::new("C:/a/x.json")), "x.json");
    assert_eq!(relative_path(Path::new("C:/a"), Path::new("D:/b/x.json")), "D:/b/x.json");
}
