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
  vector-mon-cli check <recipe.json | ->
      レシピを評価し、エラーと拘束の状態を表示する（エラーがあれば終了コード 1）
  vector-mon-cli render <recipe.json | -> [--svg <path>] [--outline-svg <path>] [--png <path>] [--size N] [--fg #rrggbb]
      --outline-svg: 線を輪郭にし切り抜きと合成した、1 本のパスだけの SVG
      SVG / PNG を書き出す（--size は PNG の長辺ピクセル数、既定 512。--fg は currentColor の色）
  vector-mon-cli set <set.json> [--out <dir>] [--no-svg] [--outline] [--png N[,N...]] [--sprite] [--sheet] [--fg #rrggbb]
      アイコンセットの各アイコンを共通パラメータで評価して表示する。--out を付けると一括で書き出す
      （name.svg、--outline で name-outline.svg、--png で name.png。--png 16,24,32 なら name-16.png など）
      --sprite: 全アイコンの <symbol> を集めた sprite.svg、--sheet: 確認用の一覧ページ preview.html
  vector-mon-cli fix-request <recipe.json | -> [依頼の文]
      エラー・満たしていない拘束・にじむ辺と今のレシピを、チャット AI への修正依頼文として表示する
  vector-mon-cli import-svg <file.svg | -> [--out <recipe.json>]
      SVG からレシピの下書きを作る（--out がなければ標準出力へ）。読めなかったものは標準エラーに出す
  vector-mon-cli guide
      チャット AI 向けのレシピ説明書を表示する
  vector-mon-cli mcp
      MCP サーバーとして動く（標準入出力）。ツール: recipe_guide / check_recipe / render_png / render_svg / fix_request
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

/// 検査の報告（CLI の check、MCP の check で同じもの）。2 つ目はエラーがないか。
fn report_text(recipe: &Recipe) -> (String, bool) {
    use std::fmt::Write as _;
    let mut out = String::new();
    macro_rules! p {
        ($($t:tt)*) => {
            let _ = writeln!(out, $($t)*);
        };
    }
    let ev = evaluate(recipe);
    p!(
        "{}: {}x{}、図形 {}、描画要素 {}",
        if recipe.name.is_empty() { "(無名)" } else { &recipe.name },
        ev.width,
        ev.height,
        recipe.entities.len(),
        ev.scene.len()
    );
    for d in &ev.diagnostics {
        let tag = if d.level == Level::Error { "エラー" } else { "警告" };
        p!("  [{tag}] {}: {}", d.place, d.message);
    }
    for st in &ev.constraints {
        let c = &recipe.constraints[st.index];
        let state = match &st.state {
            ConstraintState::Satisfied => "満たしている".to_string(),
            ConstraintState::Violated => format!("満たしていない（残差 {:.4}）", st.residual),
            ConstraintState::Unevaluated(r) => format!("未評価: {r}"),
        };
        p!(
            "  拘束[{}] {} {} {}: {state}",
            st.index,
            c.kind,
            c.a.as_deref().unwrap_or(""),
            c.b.as_deref().unwrap_or("")
        );
    }
    let px = ev.width.max(ev.height).round().max(1.0) as u32;
    let rep = vmon_core::pixel::check_pixels(recipe, &ev, px);
    for n in &rep.notes {
        p!("  [画素 {px}px] {n}");
    }
    for i in &rep.issues {
        p!("  [画素 {px}px] {}: {}", i.id, i.message);
    }
    for i in &rep.curve_issues {
        p!("  [画素 {px}px・曲線の端（目安）] {}: {}", i.id, i.message);
    }
    for i in vmon_core::looks::check_looks(recipe, &ev).issues {
        p!("  [見た目・{}] {}", i.kind.label(), i.message);
    }
    for i in vmon_core::ranges::check_ranges(recipe).issues {
        p!("  [範囲の端] {}", i.text());
    }
    for n in vmon_core::color::color_notes(recipe, &ev) {
        p!("  [色] {n}");
    }
    let ok = ev.error_count() == 0;
    (out, ok)
}

fn report(recipe: &Recipe) -> bool {
    let (t, ok) = report_text(recipe);
    print!("{t}");
    ok
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => {
            let r = read_recipe(args.get(1).ok_or(USAGE)?)?;
            Ok(report(&r))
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
            let ok = report(&r);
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
            let mut opts = vmon_core::set::ExportOptions { svg: true, outline_svg: false, png_sizes: Vec::new(), sprite: false, sheet: false, foreground: [17, 24, 39, 255] };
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
                    "--fg" => opts.foreground = parse_hex(&val()?).ok_or("--fg は #rrggbb です")?,
                    _ => return Err(format!("不明なオプション {a}\n\n{USAGE}")),
                }
            }
            println!("セット「{}」: アイコン {}、共通パラメータ {}", set.name, icons.len(), set.parameters.0.iter().map(|p| format!("${}={}", p.name, p.value.to_text())).collect::<Vec<_>>().join(" "));
            let mut ok = true;
            for icon in &icons {
                match &icon.recipe {
                    Ok(r) => {
                        println!("--- {}", icon.rel);
                        ok &= report(&set.apply(r));
                    }
                    Err(e) => {
                        println!("--- {}: 読めません: {e}", icon.rel);
                        ok = false;
                    }
                }
            }
            if let Some(dir) = out {
                let rep = vmon_core::set::export_set(&set, &icons, &dir, &opts);
                println!("書き出し: {} ファイル → {}", rep.written.len(), dir.display());
                for (n, m) in &rep.warnings {
                    println!("  注意 {n}: {m}");
                }
                for (n, m) in &rep.failed {
                    println!("  失敗 {n}: {m}");
                    ok = false;
                }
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
