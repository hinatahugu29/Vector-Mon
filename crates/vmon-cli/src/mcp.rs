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
    let note = if done.is_empty() { String::new() } else { format!("パラメータをこの呼び出しだけ変えて評価: {}\n", done.join("、")) };
    Ok((r, note))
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
            Ok(match call_tool(name, &args) {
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
        assert_eq!(names, ["recipe_guide", "check_recipe", "render_png", "render_svg", "fix_request"]);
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
}
