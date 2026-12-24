//! Reading BeamNG's file formats: the relaxed JSON of `.jbeam`, `.pc` and `.materials.json` files, and the
//! `"$=..."` expressions and `$variables` that jbeam values may hold.
//!
//! JBeam is JSON as people type it: `//` and `/* */` comments, commas that may be missing between values
//! and members or left trailing, and keys that may repeat (the last one wins). This reader accepts all of
//! that and returns ordinary `serde_json` values, so the rest of the importer works on plain JSON.

use serde_json::{Map, Number, Value};
use std::collections::HashMap;

/// Parse relaxed JSON (jbeam, pc, materials). Errors say where (line and column).
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = P { s: text.as_bytes(), i: 0, depth: 0 };
    // a byte order mark is not content
    if p.s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        p.i = 3;
    }
    p.ws();
    let v = p.value()?;
    p.ws();
    // some files hold more than one top-level object, or stray closing braces after the end: keep the first
    Ok(v)
}

/// How deep values and expressions may nest (real mods stay under 20): the readers call themselves.
const MAX_DEPTH: u32 = 128;

struct P<'a> {
    s: &'a [u8],
    i: usize,
    depth: u32,
}

impl P<'_> {
    fn err(&self, what: &str) -> String {
        let upto = &self.s[..self.i.min(self.s.len())];
        let line = upto.iter().filter(|&&c| c == b'\n').count() + 1;
        let col = upto.iter().rev().take_while(|&&c| c != b'\n').count() + 1;
        format!("{what} at line {line}, column {col}")
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    /// Skip whitespace, comments and commas (commas are optional separators in jbeam).
    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\r' | b'\n' | b',' => self.i += 1,
                b'/' if self.s.get(self.i + 1) == Some(&b'/') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                b'/' if self.s.get(self.i + 1) == Some(&b'*') => {
                    self.i += 2;
                    while self.i < self.s.len() && !(self.s[self.i] == b'*' && self.s.get(self.i + 1) == Some(&b'/')) {
                        self.i += 1;
                    }
                    self.i = (self.i + 2).min(self.s.len());
                }
                _ => break,
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err("nested too deeply"));
        }
        self.depth += 1;
        let v = self.value_inner();
        self.depth -= 1;
        v
    }

    fn value_inner(&mut self) -> Result<Value, String> {
        match self.peek() {
            None => Err(self.err("unexpected end of file")),
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(c) if c == b'-' || c == b'+' || c == b'.' || c.is_ascii_digit() => self.number(),
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.i;
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'#' {
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                let w = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                Ok(match w {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" | "nil" => Value::Null,
                    // bare words (FLT_MAX, inf...) are kept as strings: `num` reads them
                    _ => Value::String(w.to_string()),
                })
            }
            Some(c) => Err(self.err(&format!("unexpected '{}'", c as char))),
        }
    }

    fn object(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut m = Map::new();
        loop {
            self.ws();
            match self.peek() {
                None => return Err(self.err("unclosed object")),
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Object(m));
                }
                Some(b'"') => {
                    let k = self.string()?;
                    self.ws();
                    if self.peek() == Some(b':') {
                        self.i += 1;
                    } else {
                        return Err(self.err(&format!("expected ':' after key \"{k}\"")));
                    }
                    self.ws();
                    let v = self.value()?;
                    m.insert(k, v);
                }
                // a stray closing bracket inside an object (seen in mods): skip it
                Some(b']') => self.i += 1,
                Some(c) => return Err(self.err(&format!("expected a key, found '{}'", c as char))),
            }
        }
    }

    fn array(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut a = vec![];
        loop {
            self.ws();
            match self.peek() {
                None => return Err(self.err("unclosed array")),
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Array(a));
                }
                Some(b'}') => self.i += 1,
                _ => a.push(self.value()?),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = vec![];
        loop {
            match self.peek() {
                None => return Err(self.err("unclosed string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = self.peek().ok_or_else(|| self.err("unclosed string"))?;
                    self.i += 1;
                    match c {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4).unwrap_or(b"0000")).unwrap_or("0000");
                            let cp = u32::from_str_radix(hex, 16).unwrap_or(0x3f);
                            self.i += 4;
                            let ch = char::from_u32(cp).unwrap_or('?');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        c => out.push(c),
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        if matches!(self.peek(), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == b'.' || c == b'e' || c == b'E' || ((c == b'-' || c == b'+') && matches!(self.s[self.i - 1], b'e' | b'E')) {
                self.i += 1;
            } else {
                break;
            }
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        let t = t.trim_start_matches('+');
        // "1.#INF" and similar
        if self.peek() == Some(b'#') {
            while let Some(c) = self.peek() {
                if c.is_ascii_alphanumeric() || c == b'#' {
                    self.i += 1;
                } else {
                    break;
                }
            }
            return Ok(Value::String("FLT_MAX".into()));
        }
        let f: f64 = t.parse().or_else(|_| if t == "-" || t == "." { Ok(0.0) } else { Err(()) }).map_err(|_| self.err(&format!("bad number '{t}'")))?;
        Ok(Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null))
    }
}

/// A number from a jbeam value: numbers, numeric strings, `FLT_MAX`, booleans (1/0).
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => {
            let t = s.trim();
            match t {
                "FLT_MAX" | "inf" | "INF" | "math.huge" => Some(f64::MAX),
                "-FLT_MAX" | "-inf" => Some(-f64::MAX),
                _ => t.parse().ok(),
            }
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ expressions

/// Values of `$variables`, by name with the `$`.
pub type Vars = HashMap<String, f64>;

/// Resolve variables and expressions in a value, recursively: `"$name"` becomes the variable's value and
/// `"$=expr"` is evaluated. Unknown variables become 0 and are reported once in `missing`.
pub fn resolve(v: &mut Value, vars: &Vars, missing: &mut Vec<String>) {
    match v {
        Value::String(s) if s.starts_with("$=") => {
            match eval(&s[2..], vars) {
                Ok(x) => *v = Number::from_f64(x).map(Value::Number).unwrap_or(Value::Null),
                // nil is how a part says "leave this at its default": no fault of the file
                Err(e) if e.ends_with("gives nil") => *v = Value::Null,
                Err(e) => {
                    if !missing.contains(&e) {
                        missing.push(e);
                    }
                }
            }
        }
        Value::String(s) if s.starts_with('$') && s.len() > 1 && s[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
            match vars.get(s.as_str()) {
                Some(x) => *v = Number::from_f64(*x).map(Value::Number).unwrap_or(Value::Null),
                None => {
                    let e = format!("unknown variable {s}");
                    if !missing.contains(&e) {
                        missing.push(e);
                    }
                    *v = Value::from(0.0);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| resolve(x, vars, missing)),
        Value::Object(m) => m.values_mut().for_each(|x| resolve(x, vars, missing)),
        _ => {}
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Var(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = vec![];
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b'e' || b[i] == b'E' || ((b[i] == b'-' || b[i] == b'+') && matches!(b[i - 1], b'e' | b'E'))) {
                i += 1;
            }
            out.push(Tok::Num(s[st..i].parse().map_err(|_| format!("bad number in '{s}'"))?));
            continue;
        }
        if c == b'\'' {
            // a quoted string ('' in "case(..., '')"): only nil-like use is supported
            i += 1;
            while i < b.len() && b[i] != b'\'' {
                i += 1;
            }
            i += 1;
            out.push(Tok::Ident("nil".into()));
            continue;
        }
        if c == b'$' || c.is_ascii_alphabetic() || c == b'_' {
            let st = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                i += 1;
            }
            let w = &s[st..i];
            out.push(if c == b'$' { Tok::Var(w.to_string()) } else { Tok::Ident(w.to_string()) });
            continue;
        }
        let two = s.get(i..i + 2).unwrap_or("");
        let op2 = ["==", "~=", "!=", "<=", ">=", "&&", "||"].iter().find(|o| **o == two);
        if let Some(o) = op2 {
            out.push(Tok::Op(o));
            i += 2;
            continue;
        }
        out.push(match c {
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b',' => Tok::Comma,
            b'+' => Tok::Op("+"),
            b'-' => Tok::Op("-"),
            b'*' => Tok::Op("*"),
            b'/' => Tok::Op("/"),
            b'%' => Tok::Op("%"),
            b'^' => Tok::Op("^"),
            b'<' => Tok::Op("<"),
            b'>' => Tok::Op(">"),
            b'!' => Tok::Op("not"),
            b'?' => Tok::Op("?"),
            b':' => Tok::Op(":"),
            _ => return Err(format!("unexpected '{}' in expression '{s}'", c as char)),
        });
        i += 1;
    }
    Ok(out)
}

/// Evaluate a jbeam expression (the part after `$=`): arithmetic, comparisons, `and`/`or`/`not`, `nil`, and
/// the functions `case`, `min`, `max`, `abs`, `clamp`, `floor`, `ceil`, `round`, `sqrt`, `sin`, `cos`, `tan`,
/// `pow`, `exp`, `log`, `sign`, `lerp`. Missing variables are `nil` (so `$x == nil` tests for them).
pub fn eval(src: &str, vars: &Vars) -> Result<f64, String> {
    let toks = lex(src)?;
    let mut e = Ev { t: &toks, i: 0, vars, src, depth: 0 };
    let v = e.ternary()?;
    if e.i < toks.len() {
        return Err(format!("could not read all of expression '{src}'"));
    }
    v.ok_or_else(|| format!("expression '{src}' gives nil"))
}

struct Ev<'a> {
    t: &'a [Tok],
    i: usize,
    vars: &'a Vars,
    src: &'a str,
    depth: u32,
}

type R = Result<Option<f64>, String>;

fn truthy(v: Option<f64>) -> bool {
    // Lua: only nil and false are false; jbeam expressions use 0/1 for booleans from comparisons
    matches!(v, Some(x) if x != 0.0)
}

impl Ev<'_> {
    fn next_is(&self, o: &str) -> bool {
        match self.t.get(self.i) {
            Some(Tok::Op(x)) => *x == o,
            Some(Tok::Ident(x)) => x == o,
            _ => false,
        }
    }

    fn ternary(&mut self) -> R {
        let c = self.or()?;
        if self.next_is("?") {
            self.i += 1;
            let a = self.ternary()?;
            if !self.next_is(":") {
                return Err(format!("expected ':' in '{}'", self.src));
            }
            self.i += 1;
            if self.depth >= MAX_DEPTH {
                return Err("expression has too many choices".into());
            }
            self.depth += 1;
            let b = self.ternary();
            self.depth -= 1;
            return Ok(if truthy(c) { a } else { b? });
        }
        Ok(c)
    }

    fn or(&mut self) -> R {
        let mut a = self.and()?;
        while self.next_is("or") || self.next_is("||") {
            self.i += 1;
            let b = self.and()?;
            a = if truthy(a) { a } else { b };
        }
        Ok(a)
    }

    fn and(&mut self) -> R {
        let mut a = self.cmp()?;
        while self.next_is("and") || self.next_is("&&") {
            self.i += 1;
            let b = self.cmp()?;
            a = if truthy(a) { b } else { a };
        }
        Ok(a)
    }

    fn cmp(&mut self) -> R {
        let a = self.add()?;
        for o in ["==", "~=", "!=", "<=", ">=", "<", ">"] {
            if self.next_is(o) {
                self.i += 1;
                let b = self.add()?;
                let r = match o {
                    "==" => a == b,
                    "~=" | "!=" => a != b,
                    _ => {
                        let (x, y) = (a.unwrap_or(0.0), b.unwrap_or(0.0));
                        match o {
                            "<=" => x <= y,
                            ">=" => x >= y,
                            "<" => x < y,
                            _ => x > y,
                        }
                    }
                };
                return Ok(Some(if r { 1.0 } else { 0.0 }));
            }
        }
        Ok(a)
    }

    fn add(&mut self) -> R {
        let mut a = self.mul()?;
        loop {
            if self.next_is("+") || self.next_is("-") {
                let minus = self.next_is("-");
                self.i += 1;
                let b = self.mul()?;
                let (x, y) = (a.unwrap_or(0.0), b.unwrap_or(0.0));
                a = Some(if minus { x - y } else { x + y });
            } else {
                return Ok(a);
            }
        }
    }

    fn mul(&mut self) -> R {
        let mut a = self.unary()?;
        loop {
            let o = if self.next_is("*") {
                "*"
            } else if self.next_is("/") {
                "/"
            } else if self.next_is("%") {
                "%"
            } else {
                return Ok(a);
            };
            self.i += 1;
            let b = self.unary()?;
            let (x, y) = (a.unwrap_or(0.0), b.unwrap_or(0.0));
            a = Some(match o {
                "*" => x * y,
                "/" => {
                    if y == 0.0 {
                        0.0
                    } else {
                        x / y
                    }
                }
                _ => {
                    if y == 0.0 {
                        0.0
                    } else {
                        x - (x / y).floor() * y
                    }
                }
            });
        }
    }

    fn unary(&mut self) -> R {
        // (every way an expression nests comes through here)
        if self.depth >= MAX_DEPTH {
            return Err(format!("expression '{}' is nested too deeply", self.src.chars().take(60).collect::<String>()));
        }
        self.depth += 1;
        let v = self.unary_inner();
        self.depth -= 1;
        v
    }

    fn unary_inner(&mut self) -> R {
        if self.next_is("-") {
            self.i += 1;
            return Ok(self.unary()?.map(|x| -x));
        }
        if self.next_is("+") {
            self.i += 1;
            return self.unary();
        }
        if self.next_is("not") {
            self.i += 1;
            let v = self.unary()?;
            return Ok(Some(if truthy(v) { 0.0 } else { 1.0 }));
        }
        let b = self.pow()?;
        Ok(b)
    }

    fn pow(&mut self) -> R {
        let a = self.atom()?;
        if self.next_is("^") {
            self.i += 1;
            let b = self.unary()?;
            return Ok(Some(a.unwrap_or(0.0).powf(b.unwrap_or(0.0))));
        }
        Ok(a)
    }

    fn atom(&mut self) -> R {
        let t = self.t.get(self.i).cloned().ok_or_else(|| format!("expression '{}' ends early", self.src))?;
        self.i += 1;
        match t {
            Tok::Num(x) => Ok(Some(x)),
            Tok::Var(v) => Ok(self.vars.get(&v).copied()),
            Tok::LParen => {
                let v = self.ternary()?;
                if self.t.get(self.i) != Some(&Tok::RParen) {
                    return Err(format!("missing ')' in '{}'", self.src));
                }
                self.i += 1;
                Ok(v)
            }
            Tok::Ident(name) => match name.as_str() {
                "nil" => Ok(None),
                "true" => Ok(Some(1.0)),
                "false" => Ok(Some(0.0)),
                "pi" | "math.pi" => Ok(Some(std::f64::consts::PI)),
                "huge" | "math.huge" | "FLT_MAX" => Ok(Some(f64::MAX)),
                f => {
                    if self.t.get(self.i) != Some(&Tok::LParen) {
                        return Err(format!("unknown name '{f}' in '{}'", self.src));
                    }
                    self.i += 1;
                    let mut args = vec![];
                    if self.t.get(self.i) == Some(&Tok::RParen) {
                        self.i += 1;
                    } else {
                        loop {
                            args.push(self.ternary()?);
                            match self.t.get(self.i) {
                                Some(Tok::Comma) => self.i += 1,
                                Some(Tok::RParen) => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err(format!("expected ',' or ')' in '{}'", self.src)),
                            }
                        }
                    }
                    let a = |k: usize| args.get(k).copied().flatten().unwrap_or(0.0);
                    let f = f.trim_start_matches("math.");
                    Ok(Some(match f {
                        "case" => {
                            // case(cond1, value1, cond2, value2, ..., default)
                            let mut k = 0;
                            while k + 1 < args.len() {
                                if truthy(args[k]) {
                                    return Ok(args[k + 1]);
                                }
                                k += 2;
                            }
                            return Ok(if k < args.len() { args[k] } else { None });
                        }
                        "min" => args.iter().flatten().cloned().fold(f64::INFINITY, f64::min),
                        "max" => args.iter().flatten().cloned().fold(f64::NEG_INFINITY, f64::max),
                        "abs" => a(0).abs(),
                        "clamp" => a(0).clamp(a(1).min(a(2)), a(2).max(a(1))),
                        "floor" => a(0).floor(),
                        "ceil" => a(0).ceil(),
                        "round" => a(0).round(),
                        "sqrt" => a(0).max(0.0).sqrt(),
                        "sin" => a(0).sin(),
                        "cos" => a(0).cos(),
                        "tan" => a(0).tan(),
                        "pow" => a(0).powf(a(1)),
                        "exp" => a(0).exp(),
                        "log" => a(0).max(1e-300).ln(),
                        "sign" => a(0).signum(),
                        "lerp" => a(0) + (a(1) - a(0)) * a(2),
                        "deg" => a(0).to_degrees(),
                        "rad" => a(0).to_radians(),
                        _ => return Err(format!("unknown function '{f}' in '{}'", self.src)),
                    }))
                }
            },
            t => Err(format!("unexpected {t:?} in '{}'", self.src)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaxed_json() {
        let v = parse(
            r#"{
            // comment
            "a": {"x": 1, "y": [1 2 3,], /* block */ "z": "s"}
            "b": [["id", "posX"], ["n1", -0.5 {"group": "g"}], {"nodeWeight": 5}]
            "c": FLT_MAX, "d": .5, "e": +2, "a2": 1 "a2": 2,
        }"#,
        )
        .unwrap();
        assert_eq!(v["a"]["y"].as_array().unwrap().len(), 3);
        assert_eq!(v["b"][1][2]["group"], "g");
        assert_eq!(num(&v["c"]), Some(f64::MAX));
        assert_eq!(num(&v["d"]), Some(0.5));
        assert_eq!(num(&v["e"]), Some(2.0));
        assert_eq!(num(&v["a2"]), Some(2.0));
    }

    #[test]
    fn endless_nesting_is_an_error_not_a_crash() {
        assert!(parse(&"[".repeat(200_000)).is_err());
        assert!(parse(&"{\"a\":".repeat(100_000)).is_err());
        assert!(eval(&"(".repeat(200_000), &Vars::new()).is_err());
        assert!(eval(&format!("{}1", "-".repeat(200_000)), &Vars::new()).is_err());
        assert!(eval(&format!("{}1", "1 ? 1 : ".repeat(100_000)), &Vars::new()).is_err());
    }

    #[test]
    fn expressions() {
        let mut vars = Vars::new();
        vars.insert("$trackoffset_F".into(), 0.1);
        vars.insert("$a".into(), 3.0);
        let e = |s: &str| eval(s, &vars).unwrap();
        assert!((e("case($trackwidth_F == nil, $trackoffset_F+0.255, $trackwidth_F)") - 0.355).abs() < 1e-9);
        assert_eq!(e("$a * 2 + 1"), 7.0);
        assert_eq!(e("-$a^2"), -9.0);
        assert_eq!(e("max(1, $a, 2)"), 3.0);
        assert_eq!(e("$a > 2 and 5 or 6"), 5.0);
        assert_eq!(e("clamp(5, 0, 1)"), 1.0);
        let mut v = parse(r#"{"x": "$a", "y": "$=$a/2", "z": ["$=$a*$a"]}"#).unwrap();
        let mut miss = vec![];
        resolve(&mut v, &vars, &mut miss);
        assert_eq!(num(&v["x"]), Some(3.0));
        assert_eq!(num(&v["y"]), Some(1.5));
        assert_eq!(num(&v["z"][0]), Some(9.0));
        assert!(miss.is_empty());
    }
}
