//! アイコンセット: 複数のレシピに共通のパラメータ（線幅・余白・角丸など）とキャンバスの大きさを与える。
//!
//! セットのファイルは各アイコンのレシピを相対パスで並べるだけで、レシピ自体は単体でも開ける（単体のときは
//! レシピに書かれた値を使う）。セットの中で評価するときは、同じ名前のパラメータをセットの値で上書きする。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::recipe::{Num, Params, Recipe};

pub const SET_FORMAT: &str = "vector-mon/set";

/// セットで揃えるキャンバスの大きさ（省略した項目はレシピのまま）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SetCanvas {
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "crate::recipe::ser_opt_f64")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "crate::recipe::ser_opt_f64")]
    pub height: Option<f64>,
}

/// 名前付きのバリエーション（細字・太字など）。共通パラメータと色の一部を別の値にしたもの。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Variant {
    /// 書き出しのファイル名に付く名前（`gear-thin.svg` の `thin`）。
    pub name: String,
    #[serde(default)]
    pub parameters: Params,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: crate::recipe::Extra,
}

/// バリエーションの名前に使えるか。書き出しの `-outline`・`-16`（PNG の大きさ）と紛れる名前は断る。
pub fn check_variant_name(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("バリエーションの名前「{name}」は英数字・-・_ だけにしてください"));
    }
    if name.eq_ignore_ascii_case("outline") || name.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("バリエーションの名前「{name}」は、輪郭 SVG や PNG の大きさのファイル名と紛れるので使えません"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconSet {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<SetCanvas>,
    /// 共通パラメータ。アイコンの同じ名前のパラメータを上書きする。
    #[serde(default)]
    pub parameters: Params,
    /// 共通の色（パレット）。アイコンの同じ名前の色を上書きする。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// 名前付きのバリエーション（書き出しで `name-thin.svg` のように並べる）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
    /// アイコンのレシピ（セットのファイルからの相対パス）。
    #[serde(default)]
    pub icons: Vec<String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: crate::recipe::Extra,
}

impl Default for IconSet {
    fn default() -> Self {
        Self {
            format: SET_FORMAT.into(),
            version: 1,
            name: String::new(),
            canvas: None,
            parameters: Params::default(),
            colors: BTreeMap::new(),
            variants: Vec::new(),
            icons: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl IconSet {
    pub fn from_json_str(s: &str) -> Result<Self, String> {
        let set: IconSet = serde_json::from_str(s.trim_start_matches('\u{feff}')).map_err(|e| format!("セットの JSON を読めません: {e}"))?;
        if set.format != SET_FORMAT {
            return Err(format!("format が「{SET_FORMAT}」ではありません（「{}」）", set.format));
        }
        if set.version > 1 {
            return Err(format!("version {} のセットには対応していません（1 まで）", set.version));
        }
        for (i, v) in set.variants.iter().enumerate() {
            check_variant_name(&v.name)?;
            if set.variants[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&v.name)) {
                return Err(format!("バリエーション「{}」が 2 つあります", v.name));
            }
        }
        Ok(set)
    }

    /// バリエーションの値を当てたセット（共通パラメータの範囲・刻み・見出しは元のまま）。
    pub fn with_variant(&self, v: &Variant) -> IconSet {
        let mut set = self.clone();
        for p in &v.parameters.0 {
            match set.parameters.get_mut(&p.name) {
                Some(shared) => shared.value = p.value.clone(),
                None => set.parameters.0.push(p.clone()),
            }
        }
        set.colors.extend(v.colors.clone());
        set
    }

    /// 書き出し・検査で回す組（ファイル名の後ろに付ける文字, 値を当てたセット）。先頭は元のセット。
    pub fn editions(&self, with_variants: bool) -> Vec<(String, IconSet)> {
        let mut v = vec![(String::new(), self.clone())];
        if with_variants {
            v.extend(self.variants.iter().map(|x| (format!("-{}", x.name), self.with_variant(x))));
        }
        v
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// セットのファイルの場所から、アイコンのレシピのパスを解決する。
    pub fn icon_path(&self, set_path: &Path, i: usize) -> Option<PathBuf> {
        let rel = self.icons.get(i)?;
        Some(set_path.parent().unwrap_or(Path::new(".")).join(rel))
    }

    /// 同じファイルを指すアイコンを 1 つにまとめる（先のものを残す）。まとめた数を返す。
    ///
    /// 2 つ並んだまま編集すると、保存のときに片方の変更がもう片方で消える。
    pub fn dedup_icons(&mut self, set_path: &Path) -> usize {
        let dir = set_path.parent().unwrap_or(Path::new("."));
        let mut seen = std::collections::HashSet::new();
        let n = self.icons.len();
        self.icons.retain(|rel| {
            let p = relative_path(dir, &dir.join(rel));
            seen.insert(if cfg!(windows) { p.to_lowercase() } else { p })
        });
        n - self.icons.len()
    }

    /// セットの中で評価するためのレシピ（共通パラメータとキャンバスの大きさを当てたもの）。
    pub fn apply(&self, recipe: &Recipe) -> Recipe {
        let mut r = recipe.clone();
        let mut text: Option<String> = None;
        for p in &self.parameters.0 {
            match r.parameters.get_mut(&p.name) {
                Some(local) => *local = p.clone(),
                // レシピに無い共通パラメータは、式で参照しているときだけ足す（使わないものは一覧を散らかさない）
                None => {
                    let t = text.get_or_insert_with(|| recipe.to_json_pretty());
                    if references(t, &p.name) {
                        r.parameters.0.push(p.clone());
                    }
                }
            }
        }
        for (k, v) in &self.colors {
            if r.colors.contains_key(k) || references(text.get_or_insert_with(|| recipe.to_json_pretty()), k) {
                r.colors.insert(k.clone(), v.clone());
            }
        }
        if let Some(c) = &self.canvas {
            if let Some(w) = c.width {
                r.canvas.width = Num::Lit(w);
            }
            if let Some(h) = c.height {
                r.canvas.height = Num::Lit(h);
            }
        }
        r
    }

    /// このアイコンでセットが上書きするパラメータ名（レシピにもあるもの）。
    pub fn overridden(&self, recipe: &Recipe) -> Vec<String> {
        self.parameters
            .0
            .iter()
            .filter(|p| recipe.parameters.get(&p.name).is_some())
            .map(|p| p.name.clone())
            .collect()
    }

    pub fn has_param(&self, name: &str) -> bool {
        self.parameters.get(name).is_some()
    }
}

/// セットの中の 1 アイコン。
#[derive(Debug, Clone)]
pub struct SetIcon {
    pub rel: String,
    pub path: PathBuf,
    pub recipe: Result<Recipe, String>,
}

impl SetIcon {
    /// 書き出しのファイル名に使う名前（レシピのファイル名から拡張子を除いたもの）。
    pub fn stem(&self) -> String {
        self.path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "icon".into())
    }
}

/// セットのファイルと、そこに並んだレシピを読む（読めないレシピはエラーとして持つ）。
pub fn load_set(path: &Path) -> Result<(IconSet, Vec<SetIcon>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{} を読めません: {e}", path.display()))?;
    let set = IconSet::from_json_str(&text)?;
    let icons = load_icons(&set, path);
    Ok((set, icons))
}

/// セットに並んだレシピを読む（読めないレシピはエラーとして持つ）。
pub fn load_icons(set: &IconSet, path: &Path) -> Vec<SetIcon> {
    (0..set.icons.len())
        .map(|i| {
            let p = set.icon_path(path, i).unwrap();
            let recipe = std::fs::read_to_string(&p)
                .map_err(|e| format!("{} を読めません: {e}", p.display()))
                .and_then(|t| Recipe::from_json_str(&t));
            SetIcon { rel: set.icons[i].clone(), path: p, recipe }
        })
        .collect()
}

/// 一括書き出しの結果（書いたファイルと、失敗したアイコン）。
#[derive(Debug, Default)]
pub struct ExportReport {
    pub written: Vec<PathBuf>,
    pub failed: Vec<(String, String)>,
    /// 拘束を満たしていない・エラーがあるアイコン（書き出しはする）。
    pub warnings: Vec<(String, String)>,
}

/// 書き出す形式。
#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub svg: bool,
    pub outline_svg: bool,
    /// PNG の大きさ（空なら書かない）。1 つなら `name.png`、2 つ以上なら `name-16.png` のように大きさを付ける。
    pub png_sizes: Vec<u32>,
    /// 全アイコンの `<symbol>` を集めた `sprite.svg`。
    pub sprite: bool,
    /// 一覧の確認用ページ `preview.html`（明・暗の背景、いくつかの大きさ）。
    pub sheet: bool,
    /// アイコン名の型 `icons.d.ts`（`sprite.svg` の id と同じ名前）。
    pub types: bool,
    /// セットのバリエーションも書き出す（`name-thin.svg` など）。
    pub variants: bool,
    pub foreground: [u8; 4],
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            svg: true,
            outline_svg: false,
            png_sizes: Vec::new(),
            sprite: false,
            sheet: false,
            types: false,
            variants: false,
            foreground: [17, 24, 39, 255],
        }
    }
}

/// セットのアイコンをまとめて書き出す。`name.svg` / `name-outline.svg` / `name.png`。
pub fn export_set(set: &IconSet, icons: &[SetIcon], dir: &Path, opts: &ExportOptions) -> ExportReport {
    use crate::constraints::ConstraintState;
    let mut rep = ExportReport::default();
    if let Err(e) = std::fs::create_dir_all(dir) {
        rep.failed.push((dir.display().to_string(), e.to_string()));
        return rep;
    }
    let mut symbols: Vec<(String, String, f64, f64)> = Vec::new();
    let editions = set.editions(opts.variants);
    // 「gear-thin」というアイコンと gear の thin のように、名前がぶつかったら上書きせずに知らせる
    let mut names = std::collections::HashSet::new();
    // gear の輪郭と「gear-outline」というアイコンのように、ファイル名だけがぶつかることもある
    let mut files = std::collections::HashSet::new();
    const SAME_FILE: &str = "ほかのアイコンのファイルと同じ名前になるので書き出しませんでした。アイコンの名前を変えてください";
    let mut ids: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (icon, (suffix, set)) in icons.iter().flat_map(|i| editions.iter().map(move |e| (i, e))) {
        let name = icon.stem() + suffix;
        let recipe = match &icon.recipe {
            Ok(r) => set.apply(r),
            Err(e) => {
                // 読めないアイコンは 1 回だけ知らせる
                if suffix.is_empty() {
                    rep.failed.push((name, e.clone()));
                }
                continue;
            }
        };
        if !names.insert(name.to_lowercase()) {
            rep.failed.push((name, "同じ名前のアイコン（かバリエーション）がもうあるので書き出しませんでした".into()));
            continue;
        }
        let ev = crate::evaluate(&recipe);
        let errs = ev.error_count();
        let bad = ev.constraints.iter().filter(|c| c.state != ConstraintState::Satisfied && recipe.constraints[c.index].enabled).count();
        if errs > 0 || bad > 0 {
            rep.warnings.push((name.clone(), format!("エラー {errs}・満たしていない拘束 {bad}")));
        }
        let mut write = |file: String, bytes: &[u8]| {
            if !files.insert(file.to_lowercase()) {
                rep.failed.push((name.clone(), format!("{file} は、{SAME_FILE}")));
                return;
            }
            let p = dir.join(file);
            match crate::write_atomic(&p, bytes) {
                Ok(()) => rep.written.push(p),
                Err(e) => rep.failed.push((name.clone(), format!("{}: {e}", p.display()))),
            }
        };
        if opts.svg {
            write(format!("{name}.svg"), crate::svg::to_svg(&ev, &recipe.name).as_bytes());
        }
        if opts.outline_svg {
            let s = crate::outline::to_outline_svg(&ev, &recipe.name, crate::outline::DEFAULT_TOL);
            write(format!("{name}-outline.svg"), s.as_bytes());
        }
        let mut write_err: Option<String> = None;
        for &size in &opts.png_sizes {
            let ro = crate::render::RenderOptions { foreground: opts.foreground, background: ev.background };
            let file = if opts.png_sizes.len() > 1 { format!("{name}-{size}.png") } else { format!("{name}.png") };
            match crate::render::png_bytes(&ev, size, &ro) {
                Ok(b) => write(file, &b),
                Err(e) => write_err = Some(e),
            }
        }
        if let Some(e) = write_err {
            rep.failed.push((name.clone(), e));
        }
        if opts.sprite || opts.sheet || opts.types {
            let id = symbol_id(&name);
            if let Some(other) = ids.get(&id) {
                rep.failed.push((name.clone(), format!("スプライトの中の名前「{id}」が {other} と同じになるので、スプライト・一覧ページ・型定義には入れませんでした。アイコンの名前を変えてください")));
                continue;
            }
            symbols.push((name.clone(), crate::svg::to_symbol(&ev, &recipe.name, &id), ev.width, ev.height));
            ids.insert(id, name);
        }
    }
    let mut write_file = |file: &str, bytes: &[u8]| {
        if !files.insert(file.to_string()) {
            rep.failed.push((file.to_string(), SAME_FILE.into()));
            return;
        }
        let p = dir.join(file);
        match crate::write_atomic(&p, bytes) {
            Ok(()) => rep.written.push(p),
            Err(e) => rep.failed.push((file.to_string(), e.to_string())),
        }
    };
    let sprite = crate::svg::sprite(&symbols.iter().map(|s| s.1.clone()).collect::<Vec<_>>());
    if opts.sprite {
        write_file("sprite.svg", sprite.as_bytes());
    }
    if opts.types {
        write_file("icons.d.ts", types_dts(symbols.iter().map(|s| symbol_id(&s.0))).as_bytes());
    }
    if opts.sheet {
        // ページ内のスプライトは display: none にしない（中の mask が描かれないブラウザがあるため）
        let inline = sprite.replacen("style=\"display: none\"", "width=\"0\" height=\"0\" style=\"position: absolute\"", 1);
        write_file("preview.html", preview_html(&set.name, &inline, &symbols).as_bytes());
    }
    rep
}

/// アイコン名の型だけの宣言（フレームワークや実行時のコードには触れない）。
fn types_dts(ids: impl Iterator<Item = String>) -> String {
    let mut seen = std::collections::HashSet::new();
    let list: Vec<String> = ids.filter(|i| seen.insert(i.clone())).map(|i| format!("\n  | \"{i}\"")).collect();
    let union = if list.is_empty() { " never".to_string() } else { list.concat() };
    format!("// Vector-Mon が書き出したファイルです（手で直しても、次の書き出しで上書きされます）。\n// 名前は sprite.svg の id と同じです: <use href=\"sprite.svg#名前\"/>\nexport type IconName ={union};\n")
}

/// スプライトの id。英数字・`-`・`_` と日本語などの文字はそのまま、空白と記号は `-` にする。
pub fn symbol_id(name: &str) -> String {
    let wide = |c: char| !c.is_ascii() && !c.is_whitespace() && !c.is_control();
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || wide(c) { c } else { '-' }).collect();
    if s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || wide(c)) { s } else { format!("i-{s}") }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 一覧の確認用ページ。スプライトを中に入れ、明・暗の背景と 16・24・32・48 px で並べる。
fn preview_html(title: &str, sprite: &str, symbols: &[(String, String, f64, f64)]) -> String {
    let mut rows = String::new();
    for (name, _, w, h) in symbols {
        let id = symbol_id(name);
        let mut cells = String::new();
        for size in [16, 24, 32, 48] {
            let (sw, sh) = if w >= h { (size as f64, size as f64 * h / w) } else { (size as f64 * w / h, size as f64) };
            cells.push_str(&format!(r##"<svg width="{sw}" height="{sh}"><use href="#{id}"/></svg>"##));
        }
        rows.push_str(&format!(
            "<div class=\"icon\"><div class=\"light\">{cells}</div><div class=\"dark\">{cells}</div><div class=\"name\">{}</div></div>\n",
            html_escape(name)
        ));
    }
    let t = html_escape(if title.is_empty() { "アイコンセット" } else { title });
    format!(
        "<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>{t}</title>\n<style>\nbody {{ font-family: system-ui, sans-serif; margin: 24px; color: #111827; }}\n.grid {{ display: flex; flex-wrap: wrap; gap: 12px; }}\n.icon {{ border: 1px solid #e5e7eb; border-radius: 6px; overflow: hidden; }}\n.light, .dark {{ display: flex; align-items: center; gap: 12px; padding: 10px 12px; }}\n.light {{ background: #ffffff; color: #111827; }}\n.dark {{ background: #111827; color: #f9fafb; }}\n.name {{ font-size: 12px; padding: 6px 12px; background: #f3f4f6; }}\n</style>\n</head>\n<body>\n<h1>{t}</h1>\n<p>{} 個。currentColor は文字色（明: 濃い灰色 / 暗: 白）で表示しています。</p>\n{sprite}<div class=\"grid\">\n{rows}</div>\n</body>\n</html>\n",
        symbols.len()
    )
}

impl IconSet {
    /// `apply` の逆: セットの中で編集したレシピ `edited` を、レシピのファイルに書く形（`original` の
    /// 共通パラメータ・キャンバスの大きさを戻したもの）と、新しい共通パラメータに分ける。
    pub fn split(&self, edited: &Recipe, original: &Recipe) -> (Recipe, Params, BTreeMap<String, String>) {
        let mut raw = edited.clone();
        let mut shared = Params::default();
        let mut shared_colors = BTreeMap::new();
        for (k, v) in &self.colors {
            shared_colors.insert(k.clone(), edited.colors.get(k).cloned().unwrap_or_else(|| v.clone()));
            match original.colors.get(k) {
                Some(o) => {
                    raw.colors.insert(k.clone(), o.clone());
                }
                None => {
                    raw.colors.remove(k);
                }
            }
        }
        for sp in &self.parameters.0 {
            shared.0.push(edited.parameters.get(&sp.name).cloned().unwrap_or_else(|| sp.clone()));
            match original.parameters.get(&sp.name) {
                Some(orig) => {
                    if let Some(p) = raw.parameters.get_mut(&sp.name) {
                        *p = orig.clone();
                    }
                }
                None => raw.parameters.0.retain(|p| p.name != sp.name),
            }
        }
        if let Some(c) = &self.canvas {
            if c.width.is_some() {
                raw.canvas.width = original.canvas.width.clone();
            }
            if c.height.is_some() {
                raw.canvas.height = original.canvas.height.clone();
            }
        }
        (raw, shared, shared_colors)
    }
}

/// `base` のディレクトリから `target` への相対パス（`/` 区切り）。ドライブが違うなどで作れなければ絶対パス。
pub fn relative_path(base_dir: &Path, target: &Path) -> String {
    use std::path::Component;
    let abs = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let (b, t) = (abs(base_dir), abs(target));
    let bc: Vec<Component> = b.components().collect();
    let tc: Vec<Component> = t.components().collect();
    let same = |x: &Component, y: &Component| x.as_os_str().to_string_lossy().eq_ignore_ascii_case(&y.as_os_str().to_string_lossy());
    if bc.first().zip(tc.first()).is_none_or(|(x, y)| !same(x, y)) {
        return t.to_string_lossy().replace('\\', "/");
    }
    let common = bc.iter().zip(&tc).take_while(|(x, y)| same(x, y)).count();
    let mut parts: Vec<String> = vec!["..".into(); bc.len() - common];
    parts.extend(tc[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    parts.join("/")
}

/// JSON の文字列 `text` の中に `$name`（後ろに英数字・_ が続かない）があるか。
fn references(text: &str, name: &str) -> bool {
    let pat = format!("${name}");
    text.match_indices(&pat).any(|(i, _)| {
        text[i + pat.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}
