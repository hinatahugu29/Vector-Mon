//! 安全なパラメータ式。四則演算・括弧・単項マイナス・変数参照（`$name`）・図形参照（`@id.prop`）・
//! 少数の数学関数だけを受け付ける。任意コードは実行しない。

use std::fmt;

/// 式の構文木。
#[derive(Debug, Clone, PartialEq)]
pub enum Ast {
    Num(f64),
    /// `$name`
    Var(String),
    /// `@id.prop`（prop は `p1.x` のように点の成分でもよい）
    Ref { id: String, prop: String },
    Neg(Box<Ast>),
    Bin(Op, Box<Ast>, Box<Ast>),
    Call(String, Vec<Ast>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

/// 使える関数（名前, 引数の数）。角度は度。
pub const FUNCTIONS: &[(&str, usize)] = &[
    ("min", 2),
    ("max", 2),
    ("abs", 1),
    ("sqrt", 1),
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("atan2", 2),
    ("round", 1),
    ("floor", 1),
    ("ceil", 1),
];

/// 式の長さの上限（暴走した入力を弾く）。
const MAX_LEN: usize = 512;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct ExprError(pub String);

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn parse(src: &str) -> Result<Ast, ExprError> {
    if src.len() > MAX_LEN {
        return Err(ExprError(format!("式が長すぎます（{MAX_LEN} 文字まで）")));
    }
    let mut p = Parser {
        s: src.as_bytes(),
        i: 0,
        depth: 0,
    };
    p.skip_ws();
    if p.i >= p.s.len() {
        return Err(ExprError("式が空です".into()));
    }
    let ast = p.expr()?;
    p.skip_ws();
    if p.i < p.s.len() {
        return Err(ExprError(format!(
            "{} 文字目の「{}」を読めません",
            p.i + 1,
            src[p.i..].chars().next().unwrap_or(' ')
        )));
    }
    Ok(ast)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.s.get(self.i).copied()
    }
    fn expr(&mut self) -> Result<Ast, ExprError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(ExprError("式の入れ子が深すぎます".into()));
        }
        let mut lhs = self.term()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let rhs = self.term()?;
            let op = if c == b'+' { Op::Add } else { Op::Sub };
            lhs = Ast::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }
    fn term(&mut self) -> Result<Ast, ExprError> {
        let mut lhs = self.unary()?;
        while let Some(c @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let rhs = self.unary()?;
            let op = if c == b'*' { Op::Mul } else { Op::Div };
            lhs = Ast::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn unary(&mut self) -> Result<Ast, ExprError> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err(ExprError("式の入れ子が深すぎます".into()));
                }
                let v = self.unary()?;
                self.depth -= 1;
                Ok(Ast::Neg(Box::new(v)))
            }
            Some(b'+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.atom(),
        }
    }
    fn ident(&mut self) -> String {
        let start = self.i;
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
    }
    fn atom(&mut self) -> Result<Ast, ExprError> {
        match self.peek() {
            None => Err(ExprError("式が途中で終わっています".into())),
            Some(b'(') => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(b')') {
                    return Err(ExprError("「)」が足りません".into()));
                }
                self.i += 1;
                Ok(v)
            }
            Some(b'$') => {
                self.i += 1;
                let name = self.ident();
                if name.is_empty() {
                    return Err(ExprError("「$」の後に名前がありません".into()));
                }
                Ok(Ast::Var(name))
            }
            Some(b'@') => {
                self.i += 1;
                let id = self.ident();
                if id.is_empty() {
                    return Err(ExprError("「@」の後に図形の id がありません".into()));
                }
                let mut parts = Vec::new();
                while self.s.get(self.i) == Some(&b'.') {
                    self.i += 1;
                    let p = self.ident();
                    if p.is_empty() {
                        return Err(ExprError(format!("「@{id}.」の後に属性名がありません")));
                    }
                    parts.push(p);
                }
                if parts.is_empty() {
                    return Err(ExprError(format!(
                        "「@{id}」には属性が必要です（例: @{id}.x）"
                    )));
                }
                Ok(Ast::Ref {
                    id,
                    prop: parts.join("."),
                })
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.')
                {
                    self.i += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                text.parse::<f64>()
                    .map(Ast::Num)
                    .map_err(|_| ExprError(format!("数値「{text}」を読めません")))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let name = self.ident();
                if self.peek() != Some(b'(') {
                    return Err(ExprError(format!(
                        "「{name}」は使えません。パラメータは「${name}」、図形は「@id.属性」と書きます"
                    )));
                }
                let Some(&(_, arity)) = FUNCTIONS.iter().find(|(n, _)| *n == name) else {
                    let names: Vec<&str> = FUNCTIONS.iter().map(|(n, _)| *n).collect();
                    return Err(ExprError(format!(
                        "関数「{name}」はありません（使える関数: {}）",
                        names.join(", ")
                    )));
                };
                self.i += 1;
                let mut args = Vec::new();
                if self.peek() != Some(b')') {
                    loop {
                        args.push(self.expr()?);
                        match self.peek() {
                            Some(b',') => self.i += 1,
                            Some(b')') => break,
                            _ => return Err(ExprError(format!("{name}( の引数が閉じていません"))),
                        }
                    }
                }
                self.i += 1;
                if args.len() != arity {
                    return Err(ExprError(format!(
                        "{name} の引数は {arity} 個です（{} 個あります）",
                        args.len()
                    )));
                }
                Ok(Ast::Call(name, args))
            }
            Some(c) => Err(ExprError(format!(
                "{} 文字目の「{}」は式に使えません",
                self.i + 1,
                c as char
            ))),
        }
    }
}

/// 名前解決のための環境。
pub trait Env {
    fn var(&mut self, name: &str) -> Result<f64, ExprError>;
    fn reference(&mut self, id: &str, prop: &str) -> Result<f64, ExprError>;
}

pub fn eval(ast: &Ast, env: &mut dyn Env) -> Result<f64, ExprError> {
    let v = match ast {
        Ast::Num(v) => *v,
        Ast::Var(n) => env.var(n)?,
        Ast::Ref { id, prop } => env.reference(id, prop)?,
        Ast::Neg(a) => -eval(a, env)?,
        Ast::Bin(op, a, b) => {
            let a = eval(a, env)?;
            let b = eval(b, env)?;
            match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div => {
                    if b == 0.0 {
                        return Err(ExprError("0 で割っています".into()));
                    }
                    a / b
                }
            }
        }
        Ast::Call(name, args) => {
            let mut v = Vec::with_capacity(args.len());
            for a in args {
                v.push(eval(a, env)?);
            }
            match name.as_str() {
                "min" => v[0].min(v[1]),
                "max" => v[0].max(v[1]),
                "abs" => v[0].abs(),
                "sqrt" => {
                    if v[0] < 0.0 {
                        return Err(ExprError("sqrt に負の数を渡しています".into()));
                    }
                    v[0].sqrt()
                }
                "sin" => v[0].to_radians().sin(),
                "cos" => v[0].to_radians().cos(),
                "tan" => v[0].to_radians().tan(),
                "atan2" => v[0].atan2(v[1]).to_degrees(),
                "round" => v[0].round(),
                "floor" => v[0].floor(),
                "ceil" => v[0].ceil(),
                _ => return Err(ExprError(format!("関数「{name}」はありません"))),
            }
        }
    };
    if !v.is_finite() {
        return Err(ExprError("計算結果が有限の数になりません".into()));
    }
    Ok(v)
}

/// 式の中で参照している `$name` と `@id` を集める。
pub fn collect_refs(ast: &Ast, vars: &mut Vec<String>, ids: &mut Vec<String>) {
    match ast {
        Ast::Num(_) => {}
        Ast::Var(n) => vars.push(n.clone()),
        Ast::Ref { id, .. } => ids.push(id.clone()),
        Ast::Neg(a) => collect_refs(a, vars, ids),
        Ast::Bin(_, a, b) => {
            collect_refs(a, vars, ids);
            collect_refs(b, vars, ids);
        }
        Ast::Call(_, args) => {
            for a in args {
                collect_refs(a, vars, ids);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct E;
    impl Env for E {
        fn var(&mut self, name: &str) -> Result<f64, ExprError> {
            match name {
                "padding" => Ok(2.0),
                _ => Err(ExprError(format!("unknown {name}"))),
            }
        }
        fn reference(&mut self, id: &str, prop: &str) -> Result<f64, ExprError> {
            if id == "lens" && prop == "r" {
                Ok(5.0)
            } else {
                Err(ExprError("no".into()))
            }
        }
    }

    fn ev(s: &str) -> Result<f64, ExprError> {
        eval(&parse(s)?, &mut E)
    }

    #[test]
    fn arithmetic() {
        assert_eq!(ev("12 - $padding").unwrap(), 10.0);
        assert_eq!(ev("-(1 + 2) * 3").unwrap(), -9.0);
        assert_eq!(ev("24/2/2").unwrap(), 6.0);
        assert_eq!(ev("2 * @lens.r + 1").unwrap(), 11.0);
        assert!((ev("cos(60)").unwrap() - 0.5).abs() < 1e-12);
        assert_eq!(ev("max($padding, 3)").unwrap(), 3.0);
    }

    #[test]
    fn rejects_unsafe_or_bad() {
        assert!(parse("system(1)").is_err());
        assert!(parse("padding").is_err());
        assert!(parse("1 +").is_err());
        assert!(parse("(1").is_err());
        assert!(parse("1; 2").is_err());
        assert!(parse("min(1)").is_err());
        assert!(ev("1/0").is_err());
        assert!(ev("$nope").is_err());
        assert!(parse(&"(".repeat(200)).is_err());
    }
}
