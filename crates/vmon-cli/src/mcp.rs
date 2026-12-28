//! MCP サーバー（標準入出力・1 行 1 つの JSON-RPC 2.0）。
//!
//! チャット AI のクライアントから、説明書の取得・レシピの検査・PNG / SVG での描画・修正依頼文を呼べるようにする。
//! レシピは JSON の文字列で受け取り、ファイルは読み書きしない（どのフォルダにも触れない）。
//! 標準出力は JSON-RPC の応答だけに使い、知らせは標準エラーに出す。

use std::io::{BufRead, Write};

use serde_json::{Value, json};
use vmon_core::evaluate;
use vmon_core::recipe::Recipe;
use vmon_core::render::{RenderOptions, png_bytes};

/// 応じられるプロトコルの版（新しい順）。クライアントが知らない版を求めたら、いちばん新しいものを返す。
const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const MAX_PNG: u64 = 1024;

fn tools() -> Value {
    let recipe = json!({ "type": "string", "description": "レシピ JSON（format: vector-mon/recipe）。```json の囲みがあってもよい" });
    let params = json!({
        "type": "object",
        "additionalProperties": { "type": "number" },
        "description": "パラメータの値をこの呼び出しだけ変える（例 {\"padding\": 3}）。範囲の端での見た目を確かめる用。レシピの min・max の外でもよい"
    });
    json!([
        {
            "name": "recipe_guide",
            "description": "Vector-Mon のレシピ JSON の説明書（図形・式・拘束・モディファイア・よくある失敗）を返す。レシピを書く前に一度読む",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "check_recipe",
            "description": "レシピを評価し、エラー・拘束の状態・画素の揃い・見た目の点検（線幅込みのはみ出し・くっつき・浮きなど）・パラメータの範囲の両端での崩れ・色の注意を返す",
            "inputSchema": { "type": "object", "properties": { "recipe": recipe, "parameters": params }, "required": ["recipe"] }
        },
        {
            "name": "render_png",
            "description": "レシピを PNG に描いて返す（見た目を目で確かめる用）。検査の結果も添える",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "recipe": recipe,
                    "parameters": params,
                    "size": { "type": "integer", "description": "長辺のピクセル数（既定 256、最大 1024）" },
                    "foreground": { "type": "string", "description": "currentColor の色 #rrggbb（既定 #111827）" }
                },
                "required": ["recipe"]
            }
        },
        {
            "name": "render_svg",
            "description": "レシピを SVG の文字列にして返す",
            "inputSchema": { "type": "object", "properties": { "recipe": recipe, "parameters": params }, "required": ["recipe"] }
        },
        {
            "name": "fix_request",
            "description": "アプリが見つけた問題と今のレシピをまとめた修正依頼文を返す。問題がなく依頼もなければ、その旨を返す",
            "inputSchema": {
                "type": "object",
                "properties": { "recipe": recipe, "request": { "type": "string", "description": "書き足す依頼（任意）" } },
                "required": ["recipe"]
            }
        },
        {
            "name": "render_sheet",
            "description": "確かめ用の一覧画像を返す。行はパラメータの値違い（既定では、既定値と、範囲のある数値のパラメータそれぞれの min・max）、列は実寸の大きさ違いを明るい背景と暗い背景で。各コマは実寸で描いて整数倍に拡大するので、小さいサイズのにじみも見える。行ごとの点検の要約も添える",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "recipe": recipe,
                    "variants": { "type": "array", "items": params.clone(), "description": "行ごとのパラメータの値（例 [{}, {\"stroke_width\": 1}, {\"stroke_width\": 2.5}]。{} は既定）。最大 12 行" },
                    "sizes": { "type": "array", "items": { "type": "integer" }, "description": "実寸の長辺ピクセル数（既定 [16, 24, 48]、1〜4 個、各 8〜256）" },
                    "cell": { "type": "integer", "description": "1 コマの大きさ（既定 96、最大 192）" }
                },
                "required": ["recipe"]
            }
        },
        {
            "name": "import_svg",
            "description": "SVG の文字列からレシピの下書きを作る。読めなかった要素は注意として返す。下書きは数値だけなので、パラメータ・式・拘束を足して意図を表すのはこのあと",
            "inputSchema": {
                "type": "object",
                "properties": { "svg": { "type": "string", "description": "SVG の文字列" }, "name": { "type": "string", "description": "レシピの名前（任意）" } },
                "required": ["svg"]
            }
        },
        {
            "name": "solve_constraints",
            "description": "レシピの拘束を満たすように、数値で書かれた座標・寸法を解いて動かす（式の項目は動かさない）。動かした項目と、解いたあとのレシピを返す",
            "inputSchema": { "type": "object", "properties": { "recipe": recipe }, "required": ["recipe"] }
        },
        {
            "name": "bake_constraint",
            "description": "拘束 1 つを式に変える（例: 水平の拘束を、片方の y をもう片方の y の式にする）。関係が式として構造で保たれ、拘束は確かめ用に残る。書き換えた項目と、変えたあとのレシピを返す",
            "inputSchema": {
                "type": "object",
                "properties": { "recipe": recipe, "index": { "type": "integer", "description": "拘束の番号（constraints の 0 から。check_recipe の 拘束[n] の n）" } },
                "required": ["recipe", "index"]
            }
        }
    ])
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= c.len() {
                s.push(T[(n >> shift & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn text(t: impl Into<String>) -> Value {
    json!({ "type": "text", "text": t.into() })
}

fn recipe_arg(args: &Value) -> Result<Recipe, String> {
    let s = args.get("recipe").and_then(Value::as_str).ok_or("引数 recipe（レシピ JSON の文字列）がありません")?;
    Recipe::from_ai_text(s)
}

/// recipe に、あれば parameters（名前 → 数値）を当てたもの。2 つ目は当てた値の説明（なければ空）。
fn recipe_with_params(args: &Value) -> Result<(Recipe, String), String> {
    let mut r = recipe_arg(args)?;
    let Some(ps) = args.get("parameters") else { return Ok((r, String::new())) };
    let done = apply_params(&mut r, ps)?;
    let note = if done.is_empty() { String::new() } else { format!("パラメータをこの呼び出しだけ変えて評価: {}\n", done.join("、")) };
    Ok((r, note))
}

/// `{"名前": 数値}` をレシピのパラメータに当てる。当てた値の説明（`$名前 = 値`、範囲の外なら注記）を返す。
fn apply_params(r: &mut Recipe, ps: &Value) -> Result<Vec<String>, String> {
    let ps = ps.as_object().ok_or("parameters は {\"名前\": 数値} の形です")?;
    let mut done = Vec::new();
    for (name, v) in ps {
        let v = v.as_f64().ok_or(format!("parameters の {name} は数値にしてください"))?;
        let names: Vec<String> = r.parameters.0.iter().map(|p| p.name.clone()).collect();
        let p = r.parameters.0.iter_mut().find(|p| p.name == *name).ok_or_else(|| {
            format!("パラメータ {name} はレシピにありません（あるもの: {}）", if names.is_empty() { "なし".to_string() } else { names.join(", ") })
        })?;
        let out = match (p.min, p.max) {
            (Some(lo), _) if v < lo => format!("（min {} より小さい）", vmon_core::recipe::fmt_num(lo)),
            (_, Some(hi)) if v > hi => format!("（max {} より大きい）", vmon_core::recipe::fmt_num(hi)),
            _ => String::new(),
        };
        p.value = vmon_core::recipe::Num::Lit(v);
        done.push(format!("${name} = {}{out}", vmon_core::recipe::fmt_num(v)));
    }
    Ok(done)
}

const MAX_SHEET_ROWS: usize = 12;

/// render_sheet の行（説明と、値を当てたレシピ）。`variants` がなければ、既定と、
/// 範囲（min・max）のある数値のパラメータそれぞれの両端。
/// 行の説明と、値を当てたレシピ。
type SheetRows = Vec<(String, Recipe)>;

fn sheet_rows(args: &Value) -> Result<(SheetRows, Option<String>), String> {
    let base = recipe_arg(args)?;
    let mut rows = Vec::new();
    match args.get("variants") {
        Some(v) => {
            let list = v.as_array().ok_or("variants は [{\"名前\": 数値}, …] の配列です")?;
            if list.is_empty() {
                return Err("variants が空です（省くと既定と範囲の両端を並べます）".into());
            }
            for ps in list {
                let mut r = base.clone();
                let done = apply_params(&mut r, ps)?;
                rows.push((if done.is_empty() { "既定".to_string() } else { done.join("、") }, r));
            }
        }
        None => {
            rows.push(("既定".to_string(), base.clone()));
            for p in &base.parameters.0 {
                if !matches!(p.value, vmon_core::recipe::Num::Lit(_)) {
                    continue;
                }
                for (end, v) in [("min", p.min), ("max", p.max)] {
                    if let Some(v) = v {
                        let mut r = base.clone();
                        apply_params(&mut r, &json!({ p.name.clone(): v }))?;
                        rows.push((format!("${} = {}（{end}）", p.name, vmon_core::recipe::fmt_num(v)), r));
                    }
                }
            }
        }
    }
    let cut = (rows.len() > MAX_SHEET_ROWS).then(|| format!("行が {} あるので、初めの {MAX_SHEET_ROWS} 行だけ並べました（variants で選べます）", rows.len()));
    rows.truncate(MAX_SHEET_ROWS);
    Ok((rows, cut))
}

fn sizes_arg(args: &Value) -> Result<Vec<u32>, String> {
    let Some(v) = args.get("sizes") else { return Ok(vec![16, 24, 48]) };
    let list = v.as_array().ok_or("sizes は [16, 24, 48] のような整数の配列です")?;
    let sizes: Vec<u32> = list.iter().map(|n| n.as_u64().filter(|n| (8..=256).contains(n)).map(|n| n as u32)).collect::<Option<_>>().ok_or("sizes は 8〜256 の整数です")?;
    if sizes.is_empty() || sizes.len() > 4 {
        return Err("sizes は 1〜4 個にしてください".into());
    }
    Ok(sizes)
}

/// 1 行ぶんの短い点検の要約。
fn row_summary(r: &Recipe, ev: &vmon_core::eval::Evaluation) -> String {
    let errors = ev.error_count();
    let looks = vmon_core::looks::check_looks(r, ev).issues;
    let unsat = ev.constraints.iter().filter(|c| !matches!(c.state, vmon_core::constraints::ConstraintState::Satisfied)).count();
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(format!("エラー {errors}"));
    }
    if unsat > 0 {
        parts.push(format!("満たしていない拘束 {unsat}"));
    }
    for i in looks.iter().take(3) {
        parts.push(format!("[見た目・{}] {}", i.kind.label(), i.message));
    }
    if looks.len() > 3 {
        parts.push(format!("ほか見た目 {}", looks.len() - 3));
    }
    if parts.is_empty() { "問題なし".to_string() } else { parts.join(" / ") }
}

/// ツールを 1 つ呼ぶ。Ok は結果の content、Err は isError の文。
fn call_tool(name: &str, args: &Value) -> Result<Vec<Value>, String> {
    match name {
        "recipe_guide" => Ok(vec![text(crate::GUIDE)]),
        "check_recipe" => {
            let (r, note) = recipe_with_params(args)?;
            Ok(vec![text(note + &crate::report_text(&r).0)])
        }
        "render_png" => {
            let (r, note) = recipe_with_params(args)?;
            let size = args.get("size").and_then(Value::as_u64).unwrap_or(256).clamp(16, MAX_PNG) as u32;
            let fg = match args.get("foreground").and_then(Value::as_str) {
                Some(h) => vmon_core::eval::parse_hex(h).ok_or("foreground は #rrggbb です")?,
                None => [17, 24, 39, 255],
            };
            let ev = evaluate(&r);
            let bytes = png_bytes(&ev, size, &RenderOptions::from_eval(&ev, fg))?;
            Ok(vec![json!({ "type": "image", "data": base64(&bytes), "mimeType": "image/png" }), text(note + &crate::report_text(&r).0)])
        }
        "render_svg" => {
            let (r, _) = recipe_with_params(args)?;
            Ok(vec![text(vmon_core::svg::to_svg(&evaluate(&r), &r.name))])
        }
        "fix_request" => {
            let r = recipe_arg(args)?;
            let req = args.get("request").and_then(Value::as_str).unwrap_or("");
            Ok(vec![text(
                vmon_core::ai::fix_request(&r, &evaluate(&r), req).unwrap_or_else(|| "問題は見つかりませんでした（依頼の文を付けると依頼文を作ります）".into()),
            )])
        }
        "render_sheet" => {
            let (rows, cut) = sheet_rows(args)?;
            let sizes = sizes_arg(args)?;
            let cell = args.get("cell").and_then(Value::as_u64).unwrap_or(96).clamp(32, 192) as u32;
            let evs: Vec<vmon_core::eval::Evaluation> = rows.iter().map(|(_, r)| evaluate(r)).collect();
            let refs: Vec<&vmon_core::eval::Evaluation> = evs.iter().collect();
            let png = vmon_core::render::sheet_png(&refs, &sizes, cell)?;
            let size_list = sizes.iter().map(|s| format!("{s}px")).collect::<Vec<_>>().join("・");
            let mut t = format!("列: 明るい背景で {size_list}、続けて暗い背景で {size_list}（各コマは実寸を整数倍に拡大）\n行:\n");
            for (i, ((label, r), ev)) in rows.iter().zip(&evs).enumerate() {
                t += &format!("{}. {label}: {}\n", i + 1, row_summary(r, ev));
            }
            if let Some(c) = cut {
                t += &format!("{c}\n");
            }
            Ok(vec![json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }), text(t)])
        }
        "import_svg" => {
            let svg = args.get("svg").and_then(Value::as_str).ok_or("引数 svg（SVG の文字列）がありません")?;
            let name = args.get("name").and_then(Value::as_str).unwrap_or("");
            let im = vmon_core::import::from_svg(svg, name)?;
            let mut t = format!("図形 {} 個の下書きです。\n", im.recipe.entities.len());
            for n in &im.notes {
                t += &format!("注意: {n}\n");
            }
            Ok(vec![text(t), text(im.recipe.to_json_pretty())])
        }
        "solve_constraints" => {
            let mut r = recipe_arg(args)?;
            let rep = vmon_core::solve::solve(&mut r, &[]);
            let mut t = format!("{}\n", rep.message);
            for (i, k, old, new) in &rep.changed {
                t += &format!("- {}.{k}: {} → {}\n", r.entities[*i].id, vmon_core::recipe::fmt_num(*old), vmon_core::recipe::fmt_num(*new));
            }
            if rep.changed.is_empty() {
                return Ok(vec![text(t)]);
            }
            Ok(vec![text(t), text(r.to_json_pretty())])
        }
        "bake_constraint" => {
            let mut r = recipe_arg(args)?;
            let i = args.get("index").and_then(Value::as_u64).ok_or("引数 index（拘束の番号）がありません")? as usize;
            if i >= r.constraints.len() {
                return Err(format!("拘束 {i} はありません（拘束は {} 個、番号は 0 から）", r.constraints.len()));
            }
            let msg = vmon_core::bake::bake_constraint(&mut r, i)?;
            Ok(vec![text(format!("{msg}\n")), text(r.to_json_pretty())])
        }
        _ => Err(format!("知らないツールです: {name}")),
    }
}

/// 1 つの要求に答える。通知（id のないもの）には None。
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = PROTOCOLS.iter().find(|v| **v == asked).copied().unwrap_or(PROTOCOLS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "vector-mon", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Vector-Mon のアイコンのレシピ JSON を扱います。書く前に recipe_guide を読み、書いたら check_recipe と render_png で確かめて直してください。"
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // 思わぬ入力で落ちても、つながりは切らずにエラーとして返す
            let answer = std::panic::catch_unwind(|| call_tool(name, &args))
                .unwrap_or_else(|_| Err("内部の不具合で処理できませんでした（サーバーは動き続けています）。極端に大きい値や、多すぎる図形がないか確かめてください".into()));
            Ok(match answer {
                Ok(content) => json!({ "content": content, "isError": false }),
                Err(e) => json!({ "content": [text(e)], "isError": true }),
            })
        }
        _ => Err(json!({ "code": -32601, "message": format!("知らないメソッドです: {method}") })),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

/// 標準入力から 1 行ずつ読み、標準出力へ 1 行ずつ答える。入力が閉じたら終わる。
pub fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("JSON を読めません: {e}") } })),
        };
        if let Some(r) = reply {
            writeln!(out, "{r}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Value) -> Value {
        handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap()["result"].clone()
    }

    const RECIPE: &str = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
        "style": { "stroke": "currentColor", "fill": "none", "stroke_width": 2 },
        "entities": [{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 0.8 }] }"#;

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn initialize_and_list() {
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(r["result"]["serverInfo"]["name"], "vector-mon");
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], PROTOCOLS[0]);
        // 通知には答えない
        assert!(handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["recipe_guide", "check_recipe", "render_png", "render_svg", "fix_request", "render_sheet", "import_svg", "solve_constraints", "bake_constraint"]);
        let r = handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" })).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn tools_answer() {
        let r = call("check_recipe", json!({ "recipe": RECIPE }));
        assert_eq!(r["isError"], false);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("[見た目・団子] dot"));
        let r = call("render_png", json!({ "recipe": RECIPE, "size": 64 }));
        assert_eq!(r["content"][0]["mimeType"], "image/png");
        assert!(r["content"][0]["data"].as_str().unwrap().starts_with("iVBORw0KGgo"), "PNG の先頭");
        let r = call("render_svg", json!({ "recipe": RECIPE }));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("<circle"));
        let r = call("fix_request", json!({ "recipe": RECIPE }));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("## 今のレシピ"));
        assert!(call("recipe_guide", json!({}))["content"][0]["text"].as_str().unwrap().contains("よくある失敗"));
        // 壊れた入力は isError で返す（落ちない）
        let r = call("check_recipe", json!({ "recipe": "{ not json" }));
        assert_eq!(r["isError"], true);
        assert_eq!(call("check_recipe", json!({}))["isError"], true);
        assert_eq!(call("nope", json!({}))["isError"], true);
    }

    #[test]
    fn parameters_change_only_that_call() {
        let rec = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
            "parameters": { "r": { "value": 6, "min": 3, "max": 9 } },
            "entities": [{ "id": "c", "type": "circle", "cx": 12, "cy": 12, "r": "$r" }] }"#;
        let svg = |args: Value| call("render_svg", args)["content"][0]["text"].as_str().unwrap().to_string();
        assert!(svg(json!({ "recipe": rec })).contains(r#"r="6""#));
        assert!(svg(json!({ "recipe": rec, "parameters": { "r": 9 } })).contains(r#"r="9""#));
        let r = call("check_recipe", json!({ "recipe": rec, "parameters": { "r": 11 } }));
        let t = r["content"][0]["text"].as_str().unwrap();
        assert!(t.starts_with("パラメータをこの呼び出しだけ変えて評価: $r = 11（max 9 より大きい）"), "{t}");
        let r = call("render_png", json!({ "recipe": rec, "parameters": { "rr": 1 } }));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains("あるもの: r"));
        assert_eq!(call("render_svg", json!({ "recipe": rec, "parameters": { "r": "big" } }))["isError"], true);
    }

    fn png_size(b64: &str) -> (u32, u32) {
        // 先頭 24 バイト（IHDR の幅・高さ）だけ戻す
        let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = Vec::new();
        for c in b64.bytes().take(32) {
            let v = t.iter().position(|x| *x == c).unwrap() as u32;
            bits.extend((0..6).rev().map(|i| (v >> i) & 1));
        }
        let bytes: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, b| (a << 1) | *b as u8)).collect();
        (u32::from_be_bytes(bytes[16..20].try_into().unwrap()), u32::from_be_bytes(bytes[20..24].try_into().unwrap()))
    }

    #[test]
    fn render_sheet_rows_and_columns() {
        let rec = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
            "parameters": { "r": { "value": 6, "min": 1, "max": 9 }, "k": { "value": "$r * 2" } },
            "style": { "stroke": "currentColor", "fill": "none", "stroke_width": 2 },
            "entities": [{ "id": "c", "type": "circle", "cx": 12, "cy": 12, "r": "$r" }] }"#;
        // 既定: 既定値と r の min・max（式の k は入らない）、列は 3 サイズ × 明暗
        let r = call("render_sheet", json!({ "recipe": rec }));
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(png_size(r["content"][0]["data"].as_str().unwrap()), (4 + 6 * 100, 4 + 3 * 100));
        let t = r["content"][1]["text"].as_str().unwrap();
        assert!(t.contains("1. 既定: 問題なし"), "{t}");
        assert!(t.contains("2. $r = 1（min）: [見た目・団子]"), "{t}");
        assert!(t.contains("3. $r = 9（max）"), "{t}");
        // 行と列を選ぶ
        let r = call("render_sheet", json!({ "recipe": rec, "variants": [{}, { "r": 3 }], "sizes": [24], "cell": 48 }));
        assert_eq!(png_size(r["content"][0]["data"].as_str().unwrap()), (4 + 2 * 52, 4 + 2 * 52));
        assert!(r["content"][1]["text"].as_str().unwrap().contains("2. $r = 3: 問題なし"));
        assert_eq!(call("render_sheet", json!({ "recipe": rec, "sizes": [2] }))["isError"], true);
        assert_eq!(call("render_sheet", json!({ "recipe": rec, "variants": [] }))["isError"], true);
    }

    #[test]
    fn import_solve_and_bake() {
        let r = call("import_svg", json!({ "svg": r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="5"/><blink/></svg>"#, "name": "dot" }));
        assert_eq!(r["isError"], false, "{r}");
        assert!(r["content"][0]["text"].as_str().unwrap().starts_with("図形 1 個の下書きです。"));
        let draft = r["content"][1]["text"].as_str().unwrap();
        assert!(Recipe::from_ai_text(draft).is_ok(), "下書きはそのままレシピとして読める");
        assert_eq!(call("import_svg", json!({ "svg": "not svg" }))["isError"], true);

        let rec = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
            "entities": [{ "id": "a", "type": "line", "x1": 4, "y1": 10, "x2": 20, "y2": 13 }],
            "constraints": [{ "type": "horizontal", "a": "a.p1", "b": "a.p2" }] }"#;
        let r = call("solve_constraints", json!({ "recipe": rec }));
        assert_eq!(r["isError"], false, "{r}");
        let solved = Recipe::from_ai_text(r["content"][1]["text"].as_str().unwrap()).unwrap();
        let ev = evaluate(&solved);
        assert!(ev.constraints.iter().all(|c| matches!(c.state, vmon_core::constraints::ConstraintState::Satisfied)));
        // 同じ図形どうしは式にできない（理由を返す）
        assert_eq!(call("bake_constraint", json!({ "recipe": rec, "index": 0 }))["isError"], true);
        let rec = r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
            "entities": [{ "id": "a", "type": "circle", "cx": 8, "cy": 10, "r": 2 }, { "id": "b", "type": "circle", "cx": 16, "cy": 13, "r": 2 }],
            "constraints": [{ "type": "horizontal", "a": "a.center", "b": "b.center" }] }"#;
        let r = call("bake_constraint", json!({ "recipe": rec, "index": 0 }));
        assert_eq!(r["isError"], false, "{r}");
        let baked = Recipe::from_ai_text(r["content"][1]["text"].as_str().unwrap()).unwrap();
        assert_eq!(baked.constraints.len(), 1, "拘束は確かめ用に残る");
        let exprs = baked.entities.iter().filter(|e| matches!(e.field("cy"), Some(vmon_core::recipe::Num::Expr(_)))).count();
        assert_eq!(exprs, 1, "片方の cy がもう片方の式になる");
        assert_eq!(call("bake_constraint", json!({ "recipe": rec, "index": 5 }))["isError"], true);
    }
}
