//! Vector-Mon のコア（GUI 非依存）。
//!
//! レシピ（JSON）を正本とし、`Recipe → evaluate → Evaluation(scene)` で図形を生成する。
//! SVG / PNG 書き出し、拘束の判定と限定ソルバー、キャンバス編集の補助もここに置く。

pub mod ai;
pub mod align;
pub mod bake;
pub mod clip;
pub mod color;
pub mod constraints;
pub mod edit;
pub mod eval;
pub mod expr;
pub mod geom;
pub mod ranges;
pub mod recipe;
pub mod relate;
pub mod import;
pub mod merge;
pub mod outline;
pub mod looks;
pub mod pixel;
pub mod render;
pub mod samples;
pub mod set;
pub mod snap;
pub mod solve;
pub mod svg;
pub mod text;

pub use eval::{Evaluation, evaluate};
pub use recipe::Recipe;

/// 原子的にファイルへ書く（一時ファイルに書いてから置き換える。Grid-Mon と同じ方式）。
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("vector-mon");
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
