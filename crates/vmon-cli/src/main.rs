//! Vector-Mon の最小 CLI。レシピの検査と SVG / PNG 書き出し（AI エージェント・スクリプト向け）。

mod mcp;

use std::path::PathBuf;
use std::process::ExitCode;

use vmon_core::constraints::ConstraintState;
use vmon_core::eval::{Level, parse_hex};
use vmon_core::recipe::Recipe;
use vmon_core::render::{RenderOptions, png_bytes};
use vmon_core::svg::to_svg;
use vmon_core::{evaluate, write_atomic};

const USAGE: &str = "\
Vector-Mon CLI（試作）

使い方:
  vector-mon-cli check <recipe.json | -> [--strict] [--json]
      レシピを評価し、エラー・拘束・画素・見た目・範囲の端・色の注意を表示する（エラーがあれば終了コード 1）
      --strict: 警告・満たしていない拘束・画素・見た目・範囲の端・色の注意でも終了コード 1（CI 用。曲線の端（目安）は数えない）
      --json: テキストの代わりに JSON を 1 つ出す（findings の kind・place・message・problem）
  vector-mon-cli render <recipe.json | -> [--svg <path>] [--outline-svg <path>] [--png <path>] [--size N] [--fg #rrggbb]
      --outline-svg: 線を輪郭にし切り抜きと合成した、1 本のパスだけの SVG
      SVG / PNG を書き出す（--size は PNG の長辺ピクセル数、既定 512。--fg は currentColor の色）
  vector-mon-cli set <set.json> [--out <dir>] [--no-svg] [--outline] [--png N[,N...]] [--sprite] [--sheet] [--types] [--variants] [--fg #rrggbb] [--strict] [--json]
      アイコンセットの各アイコンを共通パラメータで評価して表示する。--out を付けると一括で書き出す
      （name.svg、--outline で name-outline.svg、--png で name.png。--png 16,24,32 なら name-16.png など）
      --sprite: 全アイコンの <symbol> を集めた sprite.svg、--sheet: 確認用の一覧ページ preview.html
      --types: アイコン名の型 icons.d.ts（TypeScript。名前は sprite.svg の id と同じ）
      --variants: セットの variants（細字・太字など）も検査し、name-thin.svg のように書き出す
      --strict・--json: check と同じ（JSON は icons にアイコンごとの報告、export に書き出しの結果）
  vector-mon-cli fix-request <recipe.json | -> [依頼の文]
      エラー・満たしていない拘束・にじむ辺と今のレシピを、チャット AI への修正依頼文として表示する
  vector-mon-cli import-svg <file.svg | -> [--out <recipe.json>]
      SVG からレシピの下書きを作る（--out がなければ標準出力へ）。読めなかったものは標準エラーに出す
  vector-mon-cli guide
      チャット AI 向けのレシピ説明書を表示する
  vector-mon-cli mcp
      MCP サーバーとして動く（標準入出力）。ツール:
      recipe_guide / check_recipe / render_png / render_svg / render_sheet / fix_request /
      import_svg / solve_constraints / bake_constraint
      レシピは JSON の文字列で受け取り、ファイルは読み書きしない
";

const GUIDE: &str = include_str!("../../../docs/recipe-guide.md");

fn read_recipe(arg: &str) -> Result<Recipe, String> {
    let text = if arg == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?;
        s
    } else {
        std::fs::read_to_string(arg).map_err(|e| format!("{arg} を読めません: {e}"))?
    };
    Recipe::from_ai_text(&text)
}

/// 検査で見つかった 1 行。テキストの報告も JSON の報告も、これを並べて作る（食い違わないように）。
struct Finding {
    /// error / warning / constraint / pixel / pixel_note / curve / looks / range / color
    kind: &'static str,
    /// テキストの報告の 1 行（先頭の空白を除く）。
    line: String,
    /// どこの話か（図形 id・拘束の番号・パラメータなど。ないときは空）。
    place: String,
    message: String,
    /// --strict で失敗に数えるか（満たしている拘束・画素の補足・曲線の端（目安）は数えない）。
    problem: bool,
}

/// 検査の報告（CLI の check・set、MCP の check_recipe で同じもの）。
struct Report {
    name: String,
    width: f64,
    height: f64,
    entities: usize,
    scene: usize,
    errors: usize,
    findings: Vec<Finding>,
}

impl Report {
    fn new(recipe: &Recipe) -> Self {
        let ev = evaluate(recipe);
        let mut f = Vec::new();
        let mut add = |kind, line: String, place: String, message: String, problem| f.push(Finding { kind, line, place, message, problem });
        for d in &ev.diagnostics {
            let (kind, tag) = if d.level == Level::Error { ("error", "エラー") } else { ("warning", "警告") };
            add(kind, format!("[{tag}] {}: {}", d.place, d.message), d.place.clone(), d.message.clone(), true);
        }
        for st in &ev.constraints {
            let c = &recipe.constraints[st.index];
            let (state, ok) = match &st.state {
                ConstraintState::Satisfied => ("満たしている".to_string(), true),
                ConstraintState::Violated => (format!("満たしていない（残差 {:.4}）", st.residual), false),
                ConstraintState::Unevaluated(r) => (format!("未評価: {r}"), false),
            };
            let what = format!("{} {} {}", c.kind, c.a.as_deref().unwrap_or(""), c.b.as_deref().unwrap_or(""));
            add("constraint", format!("拘束[{}] {what}: {state}", st.index), format!("拘束[{}]", st.index), format!("{what}: {state}"), !ok);
        }
        let px = ev.width.max(ev.height).round().max(1.0) as u32;
        let rep = vmon_core::pixel::check_pixels(recipe, &ev, px);
        for n in &rep.notes {
            add("pixel_note", format!("[画素 {px}px] {n}"), String::new(), n.clone(), false);
        }
        for i in &rep.issues {
            add("pixel", format!("[画素 {px}px] {}: {}", i.id, i.message), i.id.clone(), i.message.clone(), true);
        }
        for i in &rep.curve_issues {
            add("curve", format!("[画素 {px}px・曲線の端（目安）] {}: {}", i.id, i.message), i.id.clone(), i.message.clone(), false);
        }
        let looks = vmon_core::looks::check_looks(recipe, &ev);
        if looks.pairs_skipped {
            add("looks_note", format!("[見た目] {}", vmon_core::looks::PAIRS_SKIPPED), String::new(), vmon_core::looks::PAIRS_SKIPPED.into(), false);
        }
        for i in looks.issues {
            let place = recipe.entities.get(i.entity).map(|e| e.id.clone()).unwrap_or_default();
            add("looks", format!("[見た目・{}] {}", i.kind.label(), i.message), place, i.message.clone(), true);
        }
        for i in vmon_core::ranges::check_ranges(recipe).issues {
            add("range", format!("[範囲の端] {}", i.text()), format!("${}", i.param), i.text(), true);
        }
        for n in vmon_core::color::color_notes(recipe, &ev) {
            add("color", format!("[色] {n}"), String::new(), n.clone(), true);
        }
        Self {
            name: recipe.name.clone(),
            width: ev.width,
            height: ev.height,
            entities: recipe.entities.len(),
            scene: ev.scene.len(),
            errors: ev.error_count(),
            findings: f,
        }
    }

    /// 失敗に数えるものの数。`strict` でなければエラーだけ。
    fn failures(&self, strict: bool) -> usize {
        if strict { self.findings.iter().filter(|f| f.problem).count() } else { self.errors }
    }

    fn text(&self) -> String {
        let mut out = format!(
            "{}: {}x{}、図形 {}、描画要素 {}\n",
            if self.name.is_empty() { "(無名)" } else { &self.name },
            self.width,
            self.height,
            self.entities,
            self.scene
        );
        for f in &self.findings {
            out += &format!("  {}\n", f.line);
        }
        out
    }

    fn json(&self, strict: bool) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "width": self.width,
            "height": self.height,
            "entities": self.entities,
            "scene_items": self.scene,
            "errors": self.errors,
            "problems": self.findings.iter().filter(|f| f.problem).count(),
            "ok": self.failures(strict) == 0,
            "findings": self.findings.iter().map(|f| serde_json::json!({
                "kind": f.kind, "place": f.place, "message": f.message, "problem": f.problem, "text": f.line
            })).collect::<Vec<_>>()
        })
    }
}

/// テキストの報告と、エラーがないか（MCP 用）。
fn report_text(recipe: &Recipe) -> (String, bool) {
    let r = Report::new(recipe);
    (r.text(), r.errors == 0)
}

/// 報告を出す（テキストか、`json` なら何も出さずに返す）。失敗がないかを返す。
fn report(recipe: &Recipe, mode: &CheckMode) -> (bool, serde_json::Value) {
    let r = Report::new(recipe);
    if !mode.json {
        print!("{}", r.text());
    }
    (r.failures(mode.strict) == 0, r.json(mode.strict))
}

/// check・set の出力の形。
#[derive(Default)]
struct CheckMode {
    /// 警告・満たしていない拘束・画素・見た目・範囲の端・色の注意も失敗（終了コード 1）に数える。
    strict: bool,
    /// テキストの代わりに JSON を 1 つ標準出力へ出す。
    json: bool,
}

impl CheckMode {
    /// 引数から --strict・--json を取り除いて読む。
    fn take(args: &mut Vec<String>) -> Self {
        let mut m = Self::default();
        args.retain(|a| match a.as_str() {
            "--strict" => {
                m.strict = true;
                false
            }
            "--json" => {
                m.json = true;
                false
            }
            _ => true,
        });
        m
    }
}

fn run() -> Result<bool, String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mode = CheckMode::take(&mut args);
    match args.first().map(String::as_str) {
        Some("check") => {
            let r = read_recipe(args.get(1).ok_or(USAGE)?)?;
            let (ok, j) = report(&r, &mode);
            if mode.json {
                println!("{}", serde_json::to_string_pretty(&j).map_err(|e| e.to_string())?);
            }
            Ok(ok)
        }
        Some("render") => {
            let r = read_recipe(args.get(1).ok_or(USAGE)?)?;
            let mut svg: Option<PathBuf> = None;
            let mut outline_svg: Option<PathBuf> = None;
            let mut png: Option<PathBuf> = None;
            let mut size = 512u32;
            let mut fg = [17, 24, 39, 255];
            let mut it = args[2..].iter();
            while let Some(a) = it.next() {
                let mut val = || it.next().cloned().ok_or(format!("{a} の値がありません"));
                match a.as_str() {
                    "--svg" => svg = Some(val()?.into()),
                    "--outline-svg" => outline_svg = Some(val()?.into()),
                    "--png" => png = Some(val()?.into()),
                    "--size" => size = val()?.parse().map_err(|_| "--size は整数です")?,
                    "--fg" => fg = parse_hex(&val()?).ok_or("--fg は #rrggbb です")?,
                    _ => return Err(format!("不明なオプション {a}\n\n{USAGE}")),
                }
            }
            if svg.is_none() && png.is_none() && outline_svg.is_none() {
                return Err("--svg・--outline-svg・--png のどれかを指定してください".into());
            }
            let (ok, _) = report(&r, &CheckMode { strict: mode.strict, json: false });
            let ev = evaluate(&r);
            if let Some(p) = svg {
                write_atomic(&p, to_svg(&ev, &r.name).as_bytes()).map_err(|e| e.to_string())?;
                println!("SVG: {}", p.display());
            }
            if let Some(p) = outline_svg {
                let o = vmon_core::outline::outline(&ev, vmon_core::outline::DEFAULT_TOL);
                for n in &o.notes {
                    println!("  注意: {n}");
                }
                let s = vmon_core::outline::to_outline_svg(&ev, &r.name, vmon_core::outline::DEFAULT_TOL);
                write_atomic(&p, s.as_bytes()).map_err(|e| e.to_string())?;
                println!("輪郭 SVG: {}（形 {}・輪郭 {}・点 {}）", p.display(), o.shapes.len(), o.contour_count(), o.point_count());
            }
            if let Some(p) = png {
                let bytes = png_bytes(&ev, size, &RenderOptions::from_eval(&ev, fg))?;
                write_atomic(&p, &bytes).map_err(|e| e.to_string())?;
                println!("PNG: {}", p.display());
            }
            Ok(ok)
        }
        Some("set") => {
            let path = PathBuf::from(args.get(1).ok_or(USAGE)?);
            let (set, icons) = vmon_core::set::load_set(&path)?;
            let mut out: Option<PathBuf> = None;
            let mut opts = vmon_core::set::ExportOptions::default();
            let mut it = args[2..].iter();
            while let Some(a) = it.next() {
                let mut val = || it.next().cloned().ok_or(format!("{a} の値がありません"));
                match a.as_str() {
                    "--out" => out = Some(val()?.into()),
                    "--no-svg" => opts.svg = false,
                    "--outline" => opts.outline_svg = true,
                    "--png" => {
                        opts.png_sizes = val()?
                            .split(',')
                            .map(|s| s.trim().parse::<u32>().map_err(|_| "--png は整数（カンマ区切りで複数）です".to_string()))
                            .collect::<Result<_, _>>()?
                    }
                    "--sprite" => opts.sprite = true,
                    "--sheet" => opts.sheet = true,
                    "--types" => opts.types = true,
                    "--variants" => opts.variants = true,
                    "--fg" => opts.foreground = parse_hex(&val()?).ok_or("--fg は #rrggbb です")?,
                    _ => return Err(format!("不明なオプション {a}\n\n{USAGE}")),
                }
            }
            let common: Vec<String> = set.parameters.0.iter().map(|p| format!("${}={}", p.name, p.value.to_text())).collect();
            if !mode.json {
                println!("セット「{}」: アイコン {}、共通パラメータ {}", set.name, icons.len(), common.join(" "));
            }
            if opts.variants && set.variants.is_empty() {
                return Err("このセットに variants がありません（--variants を外すか、セットのファイルに書いてください）".into());
            }
            let editions = set.editions(opts.variants);
            let mut ok = true;
            let mut list = Vec::new();
            for icon in &icons {
                match &icon.recipe {
                    Ok(r) => {
                        for (suffix, set) in &editions {
                            let variant = suffix.strip_prefix('-');
                            if !mode.json {
                                println!("--- {}{}", icon.rel, variant.map(|v| format!("（{v}）")).unwrap_or_default());
                            }
                            let (good, mut j) = report(&set.apply(r), &mode);
                            ok &= good;
                            j["file"] = serde_json::json!(icon.rel);
                            if let Some(v) = variant {
                                j["variant"] = serde_json::json!(v);
                            }
                            list.push(j);
                        }
                    }
                    Err(e) => {
                        if !mode.json {
                            println!("--- {}: 読めません: {e}", icon.rel);
                        }
                        ok = false;
                        list.push(serde_json::json!({ "file": icon.rel, "ok": false, "read_error": e }));
                    }
                }
            }
            let mut export = serde_json::Value::Null;
            if let Some(dir) = out {
                let rep = vmon_core::set::export_set(&set, &icons, &dir, &opts);
                if !mode.json {
                    println!("書き出し: {} ファイル → {}", rep.written.len(), dir.display());
                    for (n, m) in &rep.warnings {
                        println!("  注意 {n}: {m}");
                    }
                    for (n, m) in &rep.failed {
                        println!("  失敗 {n}: {m}");
                    }
                }
                ok &= rep.failed.is_empty();
                let pairs = |v: &[(String, String)]| v.iter().map(|(n, m)| serde_json::json!({ "file": n, "message": m })).collect::<Vec<_>>();
                export = serde_json::json!({
                    "dir": dir.display().to_string(),
                    "written": rep.written.len(),
                    "warnings": pairs(&rep.warnings),
                    "failed": pairs(&rep.failed),
                });
            }
            if mode.json {
                let j = serde_json::json!({ "set": set.name, "common_parameters": common, "ok": ok, "strict": mode.strict, "icons": list, "export": export });
                println!("{}", serde_json::to_string_pretty(&j).map_err(|e| e.to_string())?);
            }
            Ok(ok)
        }
        Some("fix-request") => {
            let r = read_recipe(args.get(1).ok_or(USAGE)?)?;
            let req = args.get(2..).map(|a| a.join(" ")).unwrap_or_default();
            match vmon_core::ai::fix_request(&r, &evaluate(&r), &req) {
                Some(t) => print!("{t}"),
                None => println!("問題は見つかりませんでした（依頼の文を付けると依頼文を作ります）"),
            }
            Ok(true)
        }
        Some("import-svg") => {
            let arg = args.get(1).ok_or(USAGE)?;
            let text = if arg == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?;
                s
            } else {
                std::fs::read_to_string(arg).map_err(|e| format!("{arg} を読めません: {e}"))?
            };
            let name = std::path::Path::new(arg).file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| s != "-").unwrap_or_default();
            let im = vmon_core::import::from_svg(&text, &name)?;
            for n in &im.notes {
                eprintln!("注意: {n}");
            }
            let json = im.recipe.to_json_pretty();
            match args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)) {
                Some(out) => {
                    vmon_core::write_atomic(std::path::Path::new(out), json.as_bytes()).map_err(|e| format!("{out} に書けません: {e}"))?;
                    eprintln!("図形 {} 個 → {out}", im.recipe.entities.len());
                }
                None => print!("{json}"),
            }
            Ok(true)
        }
        Some("guide") => {
            print!("{GUIDE}");
            Ok(true)
        }
        Some("mcp") => {
            eprintln!("vector-mon MCP サーバー（標準入出力）。入力が閉じると終わります");
            mcp::serve()?;
            Ok(true)
        }
        Some("--version") => {
            println!("vector-mon-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        _ => {
            print!("{USAGE}");
            Ok(true)
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_counts_problems_and_text_matches_json() {
        let r = Recipe::from_ai_text(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "style": { "stroke": "currentColor", "fill": "none", "stroke_width": 2 },
                 "entities": [{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 0.8 },
                              { "id": "a", "type": "circle", "cx": 5, "cy": 5, "r": 2 }, { "id": "b", "type": "circle", "cx": 19, "cy": 5, "r": 2 }],
                 "constraints": [{ "type": "horizontal", "a": "a.center", "b": "b.center" }] }"#,
        )
        .unwrap();
        let rep = Report::new(&r);
        assert_eq!(rep.failures(false), 0, "エラーはない");
        assert!(rep.failures(true) >= 1, "団子は --strict で失敗");
        let j = rep.json(true);
        assert_eq!(j["ok"], false);
        assert_eq!(rep.json(false)["ok"], true);
        let f = j["findings"].as_array().unwrap();
        let c = f.iter().find(|f| f["kind"] == "constraint").unwrap();
        assert_eq!(c["problem"], false, "満たしている拘束は数えない");
        let l = f.iter().find(|f| f["kind"] == "looks").unwrap();
        assert_eq!(l["place"], "dot");
        // テキストの各行は JSON の text と同じ
        let text = rep.text();
        for f in f {
            assert!(text.contains(&format!("  {}\n", f["text"].as_str().unwrap())));
        }
    }

    #[test]
    fn check_mode_takes_flags_out_of_args() {
        let mut a: Vec<String> = ["check", "--json", "x.json", "--strict"].iter().map(|s| s.to_string()).collect();
        let m = CheckMode::take(&mut a);
        assert!(m.json && m.strict);
        assert_eq!(a, ["check", "x.json"]);
    }
}
