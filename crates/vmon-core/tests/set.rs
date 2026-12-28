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
    let opts = ExportOptions { outline_svg: true, png_sizes: vec![32], ..Default::default() };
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
    let opts = ExportOptions { svg: false, png_sizes: vec![16, 24], sprite: true, sheet: true, ..Default::default() };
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

const VARIANTS: &str = r##"[
    { "name": "thin", "parameters": { "stroke_width": 1.5 } },
    { "name": "bold", "parameters": { "stroke_width": 2.5, "nobody_uses_this": 1 }, "colors": { "accent": "#ff0000" } } ]"##;

#[test]
fn variants_override_only_their_values() {
    let (mut set, icons) = load_set(&set_path()).unwrap();
    set.variants = serde_json::from_str(VARIANTS).unwrap();
    assert_eq!(IconSet::from_json_str(&set.to_json_pretty()).unwrap(), set, "往復");
    let ed = set.editions(true);
    assert_eq!(ed.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["", "-thin", "-bold"]);
    assert_eq!(set.editions(false).len(), 1);
    // 値だけが変わり、範囲と刻みは共通パラメータのまま
    let (base, thin) = (set.parameters.get("stroke_width").unwrap(), ed[1].1.parameters.get("stroke_width").unwrap());
    assert_eq!(thin.value, Num::Lit(1.5));
    assert_eq!((thin.min, thin.max, thin.step), (base.min, base.max, base.step));
    assert_eq!(ed[1].1.parameters.get("padding"), set.parameters.get("padding"));
    let r = ed[2].1.apply(icons[0].recipe.as_ref().unwrap());
    assert_eq!(evaluate(&r).default_style.width, 2.5);
    assert!(r.parameters.get("nobody_uses_this").is_none(), "使っていないパラメータは足さない");
    // バリエーションのないセットには書き足さない
    assert!(!IconSet::default().to_json_pretty().contains("variants"));

    let with = |v: &str| IconSet::from_json_str(&format!(r#"{{ "format": "vector-mon/set", "version": 1, "variants": [{v}] }}"#));
    for bad in [r#"{ "name": "" }"#, r#"{ "name": "a/b" }"#, r#"{ "name": "16" }"#, r#"{ "name": "Outline" }"#, r#"{ "name": "a" }, { "name": "A" }"#] {
        assert!(with(bad).is_err(), "{bad}");
    }
    assert!(with(r#"{ "name": "extra-bold_2" }"#).is_ok());
}

#[test]
fn export_variants_and_types() {
    let (mut set, mut icons) = load_set(&set_path()).unwrap();
    set.variants = serde_json::from_str(VARIANTS).unwrap();
    icons.truncate(4); // folder, folder_add, magnifier, gear
    let dir = std::env::temp_dir().join(format!("vmon-set-variants-{}", std::process::id()));
    let opts = ExportOptions { sprite: true, types: true, variants: true, ..Default::default() };
    let rep = export_set(&set, &icons, &dir, &opts);
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(rep.written.len(), 4 * 3 + 2);
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    assert_ne!(read("gear.svg"), read("gear-thin.svg"));
    assert!(read("magnifier-thin.svg").contains("1.5") && read("magnifier-bold.svg").contains("2.5"));
    // 型の名前とスプライトの id は、並びまで同じ
    let quoted = |s: &str, key: &str| s.match_indices(key).map(|(i, _)| s[i + key.len()..].split('"').next().unwrap().to_string()).collect::<Vec<_>>();
    let ids = quoted(&read("sprite.svg"), "<symbol id=\"");
    let dts = read("icons.d.ts");
    assert_eq!(quoted(&dts, "\n  | \""), ids);
    assert_eq!(ids.len(), 12);
    assert!(dts.contains("export type IconName =\n  | \"folder\"\n  | \"folder-thin\"") && dts.ends_with("\"gear-bold\";\n"), "{dts}");

    // 名前がぶつかったら上書きしない（gear の thin と、gear-thin というアイコン）
    let thin = read("gear-thin.svg");
    let mut clash = icons[0].clone();
    clash.path = PathBuf::from("gear-thin.json");
    icons.push(clash);
    let rep = export_set(&set, &icons, &dir, &opts);
    assert_eq!(rep.failed.len(), 1, "{:?}", rep.failed);
    assert_eq!(rep.failed[0].0, "gear-thin");
    assert_eq!(read("gear-thin.svg"), thin);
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

#[test]
fn export_never_overwrites_its_own_files_and_keeps_names_apart() {
    let dir = std::env::temp_dir().join(format!("vmon-set-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let names = ["家", "鍵", "gear", "gear-outline", "a b", "a-b", "sprite"];
    let json = |r: f64| {
        format!(r#"{{ "format": "vector-mon/recipe", "version": 1, "entities": [{{ "id": "c", "type": "circle", "cx": 12, "cy": 12, "r": {r} }}] }}"#)
    };
    for (i, n) in names.iter().enumerate() {
        // メモ帳などが付ける BOM があっても読める
        std::fs::write(dir.join(format!("{n}.json")), format!("\u{feff}{}", json(i as f64 + 2.0))).unwrap();
    }
    let list = names.map(|n| format!("\"{n}.json\"")).join(",");
    std::fs::write(dir.join("set.json"), format!("\u{feff}{{ \"format\": \"vector-mon/set\", \"version\": 1, \"icons\": [{list}] }}")).unwrap();
    let (set, icons) = load_set(&dir.join("set.json")).unwrap();
    assert!(icons.iter().all(|i| i.recipe.is_ok()));
    let out = dir.join("out");
    let opts = ExportOptions { outline_svg: true, sprite: true, types: true, ..Default::default() };
    let rep = export_set(&set, &icons, &out, &opts);
    let failed: Vec<&str> = rep.failed.iter().map(|f| f.0.as_str()).collect();
    // gear の輪郭と gear-outline、「a b」と a-b（スプライトの名前）、sprite というアイコンとスプライト
    assert_eq!(failed, ["gear-outline", "a-b", "sprite.svg"], "{:?}", rep.failed);
    assert_eq!(rep.written.len(), std::fs::read_dir(&out).unwrap().count(), "数と実際のファイルが合う");
    assert!(std::fs::read_to_string(out.join("gear-outline.svg")).unwrap().contains("<path"), "gear の輪郭が残る");
    let types = std::fs::read_to_string(out.join("icons.d.ts")).unwrap();
    assert!(types.contains("| \"家\"") && types.contains("| \"鍵\"") && types.contains("| \"a-b\""), "{types}");
    std::fs::remove_dir_all(&dir).unwrap();
    use vmon_core::set::symbol_id;
    assert_eq!([symbol_id("gear"), symbol_id("16x"), symbol_id("a&\"b"), symbol_id("家 2")], ["gear", "i-16x", "a--b", "家-2"]);
}
