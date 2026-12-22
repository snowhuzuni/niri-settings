//! Kleiner KDL-v1-Parser, der zu jedem Knoten die Byte-Position kennt.
//! Dadurch lassen sich einzelne Werte ändern, ohne Kommentare oder Formatierung anzufassen.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".into(),
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }
    /// Als KDL-Token.
    pub fn token(&self) -> String {
        match self {
            Value::Str(s) => quote(s),
            Value::Float(f) => {
                let s = format!("{f:.5}");
                let s = s.trim_end_matches('0');
                if s.ends_with('.') { format!("{s}0") } else { s.to_string() }
            }
            v => v.text(),
        }
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(s.into())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

#[derive(Debug, Clone)]
pub struct Arg {
    pub value: Value,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub name_start: usize,
    pub name_end: usize,
    pub args: Vec<Arg>,
    pub props: Vec<(String, Arg)>,
    pub children: Option<Vec<Node>>,
    /// Position von `{` und `}`
    pub body: (usize, usize),
    /// auskommentiert mit `/-`
    pub disabled: bool,
}

impl Node {
    pub fn arg0(&self) -> Option<&Value> {
        self.args.first().map(|a| &a.value)
    }
    pub fn arg_text(&self) -> String {
        self.arg0().map(Value::text).unwrap_or_default()
    }
    pub fn prop(&self, key: &str) -> Option<&Value> {
        // Bei doppelten Eigenschaften gilt in KDL die letzte.
        self.props.iter().rev().find(|(k, _)| k == key).map(|(_, a)| &a.value)
    }
    pub fn kids(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().flatten().filter(|c| !c.disabled)
    }
    pub fn kids_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids().filter(move |c| c.name == name)
    }
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids().find(|c| c.name == name)
    }
    /// Ende von Name + Argumenten + Eigenschaften (vor einem `{`).
    pub fn tail(&self) -> usize {
        self.args
            .iter()
            .map(|a| a.end)
            .chain(self.props.iter().map(|(_, a)| a.end))
            .fold(self.name_end, usize::max)
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn unescape(body: &str) -> String {
    let mut o = String::new();
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some('t') => o.push('\t'),
            Some('b') => o.push('\u{8}'),
            Some('f') => o.push('\u{c}'),
            Some('u') if it.peek() == Some(&'{') => {
                it.next();
                let hex: String = it.by_ref().take_while(|c| *c != '}').collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    o.push(ch);
                }
            }
            Some(d) => o.push(d),
            None => {}
        }
    }
    o
}

fn token_value(raw: &str) -> Value {
    if raw.starts_with('"') {
        return Value::Str(unescape(&raw[1..raw.len() - 1]));
    }
    if raw.starts_with("r\"") || raw.starts_with("r#") {
        if let Some(q) = raw.find('"') {
            let hashes = q - 1;
            return Value::Str(raw[q + 1..raw.len() - 1 - hashes].to_string());
        }
    }
    match raw {
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        "null" => return Value::Null,
        _ => {}
    }
    let clean = raw.replace('_', "");
    if clean.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
        if let Some(h) = clean.strip_prefix("0x") {
            if let Ok(i) = i64::from_str_radix(h, 16) {
                return Value::Int(i);
            }
        }
        if let Ok(i) = clean.parse::<i64>() {
            return Value::Int(i);
        }
        if let Ok(f) = clean.parse::<f64>() {
            return Value::Float(f);
        }
    }
    Value::Str(raw.to_string())
}

struct Parser<'a> {
    t: &'a str,
    i: usize,
}
type Res<T> = Result<T, String>;

fn blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{a0}' | '\u{feff}')
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.t[self.i..].chars().next()
    }
    fn at(&self, s: &str) -> bool {
        self.t[self.i..].starts_with(s)
    }
    fn err<T>(&self, msg: &str) -> Res<T> {
        let line = self.t[..self.i.min(self.t.len())].matches('\n').count() + 1;
        Err(format!("Zeile/line {line}: {msg}"))
    }
    fn skip_block(&mut self) -> Res<()> {
        let mut depth = 0;
        while let Some(c) = self.peek() {
            if self.at("/*") {
                depth += 1;
                self.i += 2;
            } else if self.at("*/") {
                depth -= 1;
                self.i += 2;
                if depth == 0 {
                    return Ok(());
                }
            } else {
                self.i += c.len_utf8();
            }
        }
        self.err("unterminated /* comment")
    }
    fn skip_line(&mut self) {
        self.i = self.t[self.i..].find('\n').map_or(self.t.len(), |p| self.i + p);
    }
    fn skip_inline(&mut self) -> Res<()> {
        while let Some(c) = self.peek() {
            if blank(c) {
                self.i += c.len_utf8();
            } else if self.at("/*") {
                self.skip_block()?;
            } else if c == '\\' {
                // Zeilenfortsetzung
                let rest = &self.t[self.i + 1..];
                let eol = rest.find('\n').unwrap_or(rest.len());
                let line = rest[..eol].trim();
                if line.is_empty() || line.starts_with("//") {
                    self.i = (self.i + 1 + eol + 1).min(self.t.len());
                } else {
                    return self.err("unexpected \\");
                }
            } else {
                break;
            }
        }
        Ok(())
    }
    fn skip_all(&mut self) -> Res<()> {
        while let Some(c) = self.peek() {
            if blank(c) || matches!(c, '\r' | '\n' | ';') {
                self.i += c.len_utf8();
            } else if self.at("//") {
                self.skip_line();
            } else if self.at("/*") {
                self.skip_block()?;
            } else {
                break;
            }
        }
        Ok(())
    }
    fn skip_type(&mut self) -> Res<()> {
        if self.peek() == Some('(') {
            match self.t[self.i..].find(')') {
                Some(p) => self.i += p + 1,
                None => return self.err("unterminated type annotation"),
            }
        }
        Ok(())
    }
    fn token(&mut self) -> Res<&'a str> {
        let s = self.i;
        let b = self.t.as_bytes();
        match self.peek() {
            None => return self.err("unexpected end of file"),
            Some('"') => {
                let mut j = s + 1;
                while j < b.len() && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                if j >= b.len() {
                    return self.err("unterminated string");
                }
                self.i = j + 1;
                return Ok(&self.t[s..self.i]);
            }
            Some('r') => {
                let rest = &self.t[s + 1..];
                let h = rest.len() - rest.trim_start_matches('#').len();
                if rest[h..].starts_with('"') {
                    let end = format!("\"{}", "#".repeat(h));
                    let Some(p) = rest[h + 1..].find(&end) else {
                        return self.err("unterminated raw string");
                    };
                    self.i = s + 1 + h + 1 + p + end.len();
                    return Ok(&self.t[s..self.i]);
                }
            }
            _ => {}
        }
        while let Some(c) = self.peek() {
            if blank(c) || "\r\n;{}()=\\\"".contains(c) || self.at("//") || self.at("/*") {
                break;
            }
            self.i += c.len_utf8();
        }
        if self.i == s {
            return self.err(&format!("unexpected character {:?}", self.peek().unwrap_or(' ')));
        }
        Ok(&self.t[s..self.i])
    }
    fn close(&mut self) -> Res<()> {
        self.skip_all()?;
        if self.peek() != Some('}') {
            return self.err("missing closing }");
        }
        self.i += 1;
        Ok(())
    }
    fn nodes(&mut self, top: bool) -> Res<Vec<Node>> {
        let mut out = vec![];
        loop {
            self.skip_all()?;
            match self.peek() {
                None => break,
                Some('}') if top => return self.err("unexpected }"),
                Some('}') => break,
                _ => {}
            }
            let start = self.i;
            let disabled = self.at("/-");
            if disabled {
                self.i += 2;
                self.skip_all()?;
            }
            let mut n = self.node()?;
            n.start = start;
            n.disabled = disabled;
            out.push(n);
        }
        Ok(out)
    }
    fn node(&mut self) -> Res<Node> {
        let mut n = Node::default();
        self.skip_type()?;
        n.name_start = self.i;
        let raw = self.token()?;
        n.name_end = self.i;
        let mut last = self.i;
        n.name = if raw.starts_with('"') { token_value(raw).text() } else { raw.to_string() };
        loop {
            self.skip_inline()?;
            let Some(c) = self.peek() else { break };
            if matches!(c, '\r' | '\n' | ';' | '}') || self.at("//") {
                break;
            }
            if c == '{' {
                let s = self.i;
                self.i += 1;
                n.children = Some(self.nodes(false)?);
                self.close()?;
                n.body = (s, self.i - 1);
                last = self.i;
                break;
            }
            let disabled = self.at("/-");
            if disabled {
                self.i += 2;
                self.skip_inline()?;
                if self.peek() == Some('{') {
                    self.i += 1;
                    self.nodes(false)?;
                    self.close()?;
                    continue;
                }
            }
            let start = self.i;
            self.skip_type()?;
            let tok = self.token()?;
            let mut end = self.i;
            if self.peek() == Some('=') {
                self.i += 1;
                self.skip_type()?;
                let vs = self.i;
                let v = token_value(self.token()?);
                end = self.i;
                if !disabled {
                    n.props.push((tok.trim_matches('"').to_string(), Arg { value: v, start: vs, end }));
                }
            } else if !disabled {
                n.args.push(Arg { value: token_value(tok), start, end });
            }
            if !disabled {
                last = end;
            }
        }
        n.end = last;
        Ok(n)
    }
}

pub fn parse(text: &str) -> Result<Vec<Node>, String> {
    Parser { t: text, i: 0 }.nodes(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offsets_and_values() {
        let t = "// ä\nlayout { gaps 2; struts {} }\n/-border { off }\nwindow-rule {\n match title=r#\"^a\\d\"b$\"# app-id=\"x\\\\y\" // c\n}\n";
        let n = parse(t).unwrap();
        assert_eq!(n.len(), 3);
        let g = &n[0].children.as_ref().unwrap()[0];
        assert_eq!(&t[g.args[0].start..g.args[0].end], "2");
        assert!(n[1].disabled);
        let m = n[2].child("match").unwrap();
        assert_eq!(m.prop("title").unwrap().text(), "^a\\d\"b$");
        assert_eq!(m.prop("app-id").unwrap().text(), "x\\y");
    }
    #[test]
    fn errors() {
        assert!(parse("a {").is_err());
        assert!(parse("}").is_err());
        assert!(parse("a \"x").is_err());
    }
    #[test]
    fn floats() {
        assert_eq!(Value::Float(1.0).token(), "1.0");
        assert_eq!(Value::Float(1.25).token(), "1.25");
        assert_eq!(Value::Float(-0.3).token(), "-0.3");
    }
}
