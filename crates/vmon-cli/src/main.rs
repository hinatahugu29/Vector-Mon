//! Vector-Mon の最小 CLI。レシピの検査と SVG / PNG 書き出し（AI エージェント・スクリプト向け）。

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
  vector-mon-cli guide
      チャット AI 向けのレシピ説明書を表示する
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

fn report(recipe: &Recipe) -> bool {
    let ev = evaluate(recipe);
    println!(
        "{}: {}x{}、図形 {}、描画要素 {}",
        if recipe.name.is_empty() { "(無名)" } else { &recipe.name },
        ev.width,
        ev.height,
        recipe.entities.len(),
        ev.scene.len()
    );
    for d in &ev.diagnostics {
        let tag = if d.level == Level::Error { "エラー" } else { "警告" };
        println!("  [{tag}] {}: {}", d.place, d.message);
    }
    for st in &ev.constraints {
        let c = &recipe.constraints[st.index];
        let state = match &st.state {
            ConstraintState::Satisfied => "満たしている".to_string(),
            ConstraintState::Violated => format!("満たしていない（残差 {:.4}）", st.residual),
            ConstraintState::Unevaluated(r) => format!("未評価: {r}"),
        };
        println!(
            "  拘束[{}] {} {} {}: {state}",
            st.index,
            c.kind,
            c.a.as_deref().unwrap_or(""),
            c.b.as_deref().unwrap_or("")
        );
    }
    ev.error_count() == 0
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
        Some("guide") => {
            print!("{GUIDE}");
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
