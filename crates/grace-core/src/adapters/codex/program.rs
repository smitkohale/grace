//! The tool calls in one of Codex's small programs.
//!
//! Its newer versions don't call their tools directly: the model writes a
//! little JavaScript that does, such as
//! `const r = await tools.exec_command({cmd: "pnpm test"});`. Grace reads the
//! calls it spells out, and never runs it.

use serde_json::{Map, Value};
use std::collections::HashMap;

/// How deep values may sit inside each other. Deeper ones aren't read, so a
/// crafted program can't run Grace out of stack.
const MAX_DEPTH: usize = 40;
/// Longer patterns are taken for divisions.
const MAX_PATTERN: usize = 1_000;

/// A call to one of the program's `tools`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProgramCall {
    pub tool: String,
    /// What it's given, as far as the program spells it out.
    pub input: Option<Value>,
}

/// The calls a program makes, in the order they're written.
pub(super) fn calls(code: &str) -> Vec<ProgramCall> {
    let tokens = tokens(code);
    let mut found = Vec::new();
    let mut program = Program {
        names: names(&tokens),
        // Names can stand for each other over and over. Whatever a program
        // does with them, reading it stays in proportion to its length.
        left: 20 * code.len() + 100_000,
        tokens: &tokens,
    };
    for at in 0..tokens.len() {
        if tokens[at] != Token::Name("tools") {
            continue;
        }
        let (tool, open) = match &tokens[at + 1..] {
            [Token::Sign('.'), Token::Name(tool), Token::Sign('('), ..] => (*tool, at + 4),
            [
                Token::Sign('['),
                Token::Text(tool),
                Token::Sign(']'),
                Token::Sign('('),
                ..,
            ] => (tool.as_str(), at + 5),
            _ => continue,
        };
        found.push(ProgramCall {
            tool: tool.to_string(),
            input: program.value(open, 0).0.known(),
        });
    }
    found
}

#[derive(Debug, Clone, PartialEq)]
enum Token<'c> {
    /// A name or a word of the language.
    Name(&'c str),
    /// Text in quotes. What a template puts in later stays as `${…}`.
    Text(String),
    Number(f64),
    /// A regular expression.
    Pattern,
    /// One character of anything else.
    Sign(char),
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    let bytes = code.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let rest = &code[at..];
        match byte {
            _ if byte.is_ascii_whitespace() => at += 1,
            b'/' if rest.starts_with("//") => at += rest.find('\n').unwrap_or(rest.len()),
            b'/' if rest.starts_with("/*") => {
                at += rest[2..].find("*/").map_or(rest.len(), |end| end + 4);
            }
            b'/' => match pattern_len(rest).filter(|_| starts_a_value(tokens.last())) {
                Some(len) => {
                    tokens.push(Token::Pattern);
                    at += len;
                }
                None => {
                    tokens.push(Token::Sign('/'));
                    at += 1;
                }
            },
            b'"' | b'\'' => {
                let end = quoted_end(bytes, at);
                let inside = &code[at + 1..end];
                let inside = inside.strip_suffix(byte as char).unwrap_or(inside);
                tokens.push(Token::Text(unescaped(inside)));
                at = end;
            }
            b'`' => {
                let raw = matches!(
                    &tokens[..],
                    [
                        ..,
                        Token::Name("String"),
                        Token::Sign('.'),
                        Token::Name("raw")
                    ]
                );
                let (text, len) = template(rest, raw);
                if raw {
                    tokens.truncate(tokens.len() - 3);
                }
                tokens.push(Token::Text(text));
                at += len;
            }
            b'0'..=b'9' => {
                let (number, len) = number(rest);
                tokens.push(number);
                at += len;
            }
            _ if in_name(byte) => {
                let len = rest.bytes().take_while(|byte| in_name(*byte)).count();
                tokens.push(Token::Name(&rest[..len]));
                at += len;
            }
            _ => {
                tokens.push(Token::Sign(byte as char));
                at += 1;
            }
        }
    }
    tokens
}

fn in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii()
}

/// Whether a `/` after `previous` starts a pattern rather than divides.
fn starts_a_value(previous: Option<&Token>) -> bool {
    match previous {
        Some(Token::Name(word)) => matches!(
            *word,
            "return" | "typeof" | "case" | "in" | "of" | "await" | "delete" | "void" | "else"
        ),
        Some(Token::Text(_) | Token::Number(_) | Token::Pattern) => false,
        Some(Token::Sign(sign)) => !matches!(sign, ')' | ']'),
        None => true,
    }
}

/// How long the pattern at the start of `rest` is, with its flags.
fn pattern_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut in_class = false;
    let mut at = 1;
    while at < bytes.len().min(MAX_PATTERN) {
        match bytes[at] {
            b'\n' => return None,
            b'\\' => at += 1,
            b'[' => in_class = true,
            b']' => in_class = false,
            b'/' if !in_class => {
                let flags = bytes[at + 1..].iter();
                let flags = flags.take_while(|byte| byte.is_ascii_alphabetic());
                return Some(at + 1 + flags.count());
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where the quoted text that starts at `start` ends, past its last quote.
fn quoted_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            byte if byte == bytes[start] => return at + 1,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// A template's text, and how long it is in the program.
fn template(rest: &str, raw: bool) -> (String, usize) {
    let bytes = rest.as_bytes();
    let mut text = String::new();
    // Where the part not yet added to `text` starts.
    let mut from = 1;
    let mut at = 1;
    let add = |text: &mut String, part: &str| match raw {
        true => text.push_str(part),
        false => text.push_str(&unescaped(part)),
    };
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                add(&mut text, &rest[from..at]);
                return (text, at + 1);
            }
            b'$' if bytes.get(at + 1) == Some(&b'{') => {
                add(&mut text, &rest[from..at]);
                from = at;
                at = filled_in_end(bytes, at + 2);
                text.push_str(&rest[from..at]);
                from = at;
            }
            _ => at += 1,
        }
    }
    add(&mut text, &rest[from.min(rest.len())..]);
    (text, rest.len())
}

/// Where a template's `${…}` ends, past its `}`. `at` is just after the `{`.
fn filled_in_end(bytes: &[u8], mut at: usize) -> usize {
    // What's open: `{` for braces, '`' for a template inside them.
    let mut open = vec![b'{'];
    while at < bytes.len() {
        let in_template = open.last() == Some(&b'`');
        match bytes[at] {
            b'\\' => at += 1,
            b'`' if in_template => drop(open.pop()),
            b'$' if in_template && bytes.get(at + 1) == Some(&b'{') => {
                open.push(b'{');
                at += 1;
            }
            _ if in_template => {}
            opening @ (b'{' | b'`') => open.push(opening),
            b'}' => {
                open.pop();
                if open.is_empty() {
                    return at + 1;
                }
            }
            b'"' | b'\'' => at = quoted_end(bytes, at) - 1,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// Text between quotes, with `\n` and the like turned into what they mean.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(slash) = rest.find('\\') {
        out.push_str(&rest[..slash]);
        rest = &rest[slash + 1..];
        let Some(escaped) = rest.chars().next() else {
            break;
        };
        let after = &rest[escaped.len_utf8()..];
        rest = match escaped {
            'n' => add(&mut out, '\n', after),
            't' => add(&mut out, '\t', after),
            'r' => add(&mut out, '\r', after),
            'b' => add(&mut out, '\u{8}', after),
            'f' => add(&mut out, '\u{c}', after),
            'v' => add(&mut out, '\u{b}', after),
            '0' => add(&mut out, '\0', after),
            // The line goes on in the next one.
            '\n' => after,
            '\r' => after.strip_prefix('\n').unwrap_or(after),
            'x' | 'u' => {
                let (code, after) = hex(escaped, after);
                match after.strip_prefix("\\u").map(|after| hex('u', after)) {
                    // Two halves of one character, as JavaScript writes 🍵.
                    Some((low @ 0xDC00..=0xDFFF, after)) if (0xD800..0xDC00).contains(&code) => {
                        let both = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                        add(&mut out, letter(both), after)
                    }
                    _ => add(&mut out, letter(code), after),
                }
            }
            other => add(&mut out, other, after),
        };
    }
    out.push_str(rest);
    out
}

fn add<'t>(out: &mut String, character: char, after: &'t str) -> &'t str {
    out.push(character);
    after
}

fn letter(code: u32) -> char {
    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The number in `\x41`, `\u0041` or `\u{41}`, and what follows it. One that
/// isn't valid stands for no character.
fn hex(kind: char, after: &str) -> (u32, &str) {
    let digits = |text: &str| u32::from_str_radix(text, 16).unwrap_or(u32::MAX);
    if let Some(braced) = after.strip_prefix('{').filter(|_| kind == 'u') {
        // Six digits are enough for any letter; a few zeros can come before.
        let end = braced.bytes().take(16).position(|byte| byte == b'}');
        let end = end.unwrap_or(0);
        let rest = braced[end..].strip_prefix('}').unwrap_or(braced);
        return (digits(&braced[..end]), rest);
    }
    let len = if kind == 'x' { 2 } else { 4 };
    match after.get(..len) {
        Some(text) if text.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            (digits(text), &after[len..])
        }
        _ => (u32::MAX, after),
    }
}

fn number(rest: &str) -> (Token<'_>, usize) {
    let mut previous = b' ';
    let len = rest
        .bytes()
        .take_while(|&byte| {
            let more = byte.is_ascii_alphanumeric()
                || matches!(byte, b'.' | b'_')
                || (matches!(byte, b'+' | b'-') && matches!(previous, b'e' | b'E'));
            previous = byte;
            more
        })
        .count();
    let digits = rest[..len].replace('_', "");
    match digits.parse() {
        Ok(number) => (Token::Number(number), len),
        // Written in another way, such as `0x10`.
        Err(_) => (Token::Sign('?'), len),
    }
}

/// Where the program gives each name its value. None when it's given more
/// than once, or by something Grace doesn't follow, such as a loop.
fn names<'c>(tokens: &[Token<'c>]) -> HashMap<&'c str, Option<usize>> {
    let mut names = HashMap::new();
    let mut give = |name: &'c str, value: Option<usize>| {
        names
            .entry(name)
            .and_modify(|known| *known = None)
            .or_insert(value);
    };
    let sign = |at: usize, sign: char| tokens.get(at) == Some(&Token::Sign(sign));
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Name("const" | "let" | "var") => match tokens.get(at + 1) {
                // `for (const name of …)`; with a `=` it's handled below.
                Some(Token::Name(name)) if !sign(at + 2, '=') => give(name, None),
                Some(Token::Sign('{' | '[')) => names_in(tokens, at + 1, &mut give),
                _ => {}
            },
            Token::Name("function") => {
                let open = (at + 1..at + 4).find(|at| sign(*at, '('));
                if let Some(open) = open {
                    names_in(tokens, open, &mut give);
                }
            }
            Token::Name(name) if at == 0 || !sign(at - 1, '.') => {
                let compound = matches!(
                    tokens.get(at + 1),
                    Some(Token::Sign('+' | '-' | '*' | '/' | '%' | '|' | '&' | '?'))
                );
                if sign(at + 1, '=') && !sign(at + 2, '=') {
                    match sign(at + 2, '>') {
                        true => give(name, None),
                        false => give(name, Some(at + 2)),
                    }
                } else if compound && sign(at + 2, '=') {
                    give(name, None);
                }
            }
            // `(a, b) => …`
            Token::Sign(')') if sign(at + 1, '=') && sign(at + 2, '>') => {
                let from = at.saturating_sub(100);
                if let Some(open) = (from..at).rev().find(|at| sign(*at, '(')) {
                    names_in(tokens, open, &mut give);
                }
            }
            _ => {}
        }
    }
    names
}

/// Gives each name in the brackets that open at `open` a value Grace doesn't
/// know.
fn names_in<'c>(tokens: &[Token<'c>], open: usize, give: &mut dyn FnMut(&'c str, Option<usize>)) {
    let mut depth = 0;
    for token in tokens.iter().skip(open).take(200) {
        match token {
            Token::Sign('(' | '[' | '{') => depth += 1,
            Token::Sign(')' | ']' | '}') => depth -= 1,
            Token::Name(name) => give(name, None),
            _ => {}
        }
        if depth == 0 {
            return;
        }
    }
}

/// What reading a value gave.
enum Read {
    Text(String),
    List(Vec<Read>),
    Other(Value),
    /// Only running the program would tell. Inside a text it's shown as this.
    Unknown(String),
}

impl Read {
    fn unknown() -> Read {
        Read::Unknown("${...}".into())
    }

    fn known(self) -> Option<Value> {
        match self {
            Read::Text(text) => Some(Value::String(text)),
            Read::Other(value) => Some(value),
            Read::List(items) => items.into_iter().map(Read::known).collect(),
            Read::Unknown(_) => None,
        }
    }

    /// As part of a text.
    fn into_text(self) -> String {
        match self {
            Read::Text(text) | Read::Unknown(text) => text,
            Read::Other(Value::Number(number)) => match number.as_f64() {
                Some(whole) if whole.fract() == 0.0 => format!("{whole:.0}"),
                _ => number.to_string(),
            },
            Read::Other(value) => value.to_string(),
            Read::List(items) => joined(items, ","),
        }
    }

    /// JavaScript's `+`, which Grace reads only for putting texts together.
    fn plus(self, other: Read) -> Read {
        match (self, other) {
            (Read::Text(mut text), other) => {
                text.push_str(&other.into_text());
                Read::Text(text)
            }
            (left, Read::Text(text)) => Read::Text(left.into_text() + &text),
            _ => Read::unknown(),
        }
    }
}

fn joined(items: Vec<Read>, between: &str) -> String {
    let items: Vec<String> = items.into_iter().map(Read::into_text).collect();
    items.join(between)
}

struct Program<'t, 'c> {
    tokens: &'t [Token<'c>],
    names: HashMap<&'c str, Option<usize>>,
    /// How much more reading this program may take.
    left: usize,
}

impl Program<'_, '_> {
    /// Uses up `cost`. False once there's nothing left.
    fn spend(&mut self, cost: usize) -> bool {
        self.left = self.left.saturating_sub(cost);
        self.left > 0
    }

    fn sign(&self, at: usize) -> Option<char> {
        match self.tokens.get(at) {
            Some(Token::Sign(sign)) => Some(*sign),
            _ => None,
        }
    }

    /// The value written at `at`, and where what follows it starts.
    fn value(&mut self, at: usize, depth: usize) -> (Read, usize) {
        let (mut read, mut at) = self.operand(at, depth);
        while self.sign(at) == Some('+') {
            let (more, next) = self.operand(at + 1, depth);
            read = read.plus(more);
            at = next;
        }
        let ends = match self.tokens.get(at) {
            None | Some(Token::Sign(',' | ')' | ']' | '}' | ';')) => true,
            // The next statement, on a line of its own.
            Some(Token::Name(word)) => !matches!(*word, "in" | "of" | "instanceof"),
            _ => false,
        };
        match ends {
            true => (read, at),
            false => (Read::unknown(), self.skip(at)),
        }
    }

    /// One part of a value, with anything done to it right away.
    fn operand(&mut self, at: usize, depth: usize) -> (Read, usize) {
        if depth > MAX_DEPTH || !self.spend(1) {
            return (Read::unknown(), self.skip(at));
        }
        let (mut read, mut at) = match self.tokens.get(at) {
            Some(Token::Text(text)) => {
                let text = text.clone();
                match self.spend(text.len()) {
                    true => (Read::Text(text), at + 1),
                    false => (Read::unknown(), at + 1),
                }
            }
            Some(Token::Number(number)) => (Read::Other((*number).into()), at + 1),
            Some(Token::Name("await")) => return self.operand(at + 1, depth + 1),
            Some(Token::Name("true")) => (Read::Other(true.into()), at + 1),
            Some(Token::Name("false")) => (Read::Other(false.into()), at + 1),
            Some(Token::Name("null")) => (Read::Other(Value::Null), at + 1),
            Some(Token::Name(name)) => (self.named(name, depth), at + 1),
            Some(Token::Sign('-')) => match self.tokens.get(at + 1) {
                Some(Token::Number(number)) => (Read::Other((-number).into()), at + 2),
                _ => (Read::unknown(), at + 1),
            },
            Some(Token::Sign('(')) => {
                let (read, end) = self.value(at + 1, depth + 1);
                match self.sign(end) {
                    Some(')') => (read, end + 1),
                    _ => (Read::unknown(), self.skip(end)),
                }
            }
            Some(Token::Sign('[')) => self.list(at + 1, depth + 1),
            Some(Token::Sign('{')) => self.object(at + 1, depth + 1),
            _ => (Read::unknown(), at + 1),
        };
        loop {
            match (&self.tokens[at.min(self.tokens.len())..], &read) {
                (
                    [
                        Token::Sign('.'),
                        Token::Name("trim"),
                        Token::Sign('('),
                        Token::Sign(')'),
                        ..,
                    ],
                    Read::Text(text),
                ) => {
                    read = Read::Text(text.trim().to_string());
                    at += 4;
                }
                (
                    [
                        Token::Sign('.'),
                        Token::Name("join"),
                        Token::Sign('('),
                        Token::Sign(')'),
                        ..,
                    ],
                    Read::List(_),
                ) => {
                    read = Read::Text(read.into_text());
                    at += 4;
                }
                (
                    [
                        Token::Sign('.'),
                        Token::Name("join"),
                        Token::Sign('('),
                        Token::Text(between),
                        Token::Sign(')'),
                        ..,
                    ],
                    Read::List(_),
                ) => {
                    if let Read::List(items) = read {
                        // Each item brings one more of what goes between.
                        let more = items.len().saturating_mul(between.len());
                        read = match self.spend(more) {
                            true => Read::Text(joined(items, between)),
                            false => Read::unknown(),
                        };
                    }
                    at += 5;
                }
                ([Token::Sign('.'), Token::Name(_), ..], _) => {
                    read = Read::unknown();
                    at += 2;
                }
                ([Token::Sign('(' | '['), ..], _) => {
                    read = Read::unknown();
                    at = self.after_brackets(at);
                }
                _ => return (read, at),
            }
        }
    }

    /// What a name stands for.
    fn named(&mut self, name: &str, depth: usize) -> Read {
        if let Some(Some(at)) = self.names.get(name).copied()
            && let (read, _) = self.value(at, depth + 1)
            && !matches!(read, Read::Unknown(_))
        {
            return read;
        }
        Read::Unknown(format!("${{{name}}}"))
    }

    fn list(&mut self, mut at: usize, depth: usize) -> (Read, usize) {
        let mut items = Vec::new();
        loop {
            match self.sign(at) {
                Some(']') => return (Read::List(items), at + 1),
                Some(',') => at += 1,
                _ if at >= self.tokens.len() || self.left == 0 => return (Read::unknown(), at),
                _ => {
                    let (item, end) = self.value(at, depth);
                    items.push(item);
                    // Never stand still, whatever is there.
                    at = end.max(at + usize::from(self.sign(end) != Some(']')));
                }
            }
        }
    }

    fn object(&mut self, mut at: usize, depth: usize) -> (Read, usize) {
        let mut fields = Map::new();
        loop {
            let key = match self.tokens.get(at) {
                None => return (Read::unknown(), at),
                Some(Token::Sign('}')) => return (Read::Other(Value::Object(fields)), at + 1),
                Some(Token::Sign(',')) => {
                    at += 1;
                    continue;
                }
                Some(Token::Name(name)) => Some((*name).to_string()),
                Some(Token::Text(text)) => Some(text.clone()),
                _ => None,
            };
            if !self.spend(1) {
                return (Read::unknown(), self.tokens.len());
            }
            let spread = (0..3).all(|dot| self.sign(at + dot) == Some('.'));
            let (read, end) = match (&key, self.sign(at + 1)) {
                (Some(_), Some(':')) => self.value(at + 2, depth),
                // `{cmd}` is short for `{cmd: cmd}`.
                (Some(name), Some(',' | '}')) => (self.named(name, depth), at + 1),
                _ if spread => self.value(at + 3, depth),
                _ => (Read::unknown(), self.skip(at)),
            };
            match (key, read.known()) {
                (Some(key), Some(value)) => drop(fields.insert(key, value)),
                (None, Some(Value::Object(more))) if spread => fields.extend(more),
                _ => {}
            }
            // Past a `)`, `]` or `;` that doesn't belong here.
            at = match self.sign(end) {
                Some(',' | '}') => end,
                _ => end.max(at + 1) + usize::from(matches!(self.sign(end), Some(')' | ']' | ';'))),
            };
        }
    }

    /// Where the value being written at `at` ends, without reading it.
    fn skip(&mut self, mut at: usize) -> usize {
        while at < self.tokens.len() {
            if !self.spend(1) {
                return self.tokens.len();
            }
            match self.sign(at) {
                Some(',' | ')' | ']' | '}' | ';') => return at,
                Some('(' | '[' | '{') => at = self.after_brackets(at),
                _ => at += 1,
            }
        }
        at
    }

    /// Past the brackets that open at `at`.
    fn after_brackets(&mut self, mut at: usize) -> usize {
        let mut depth = 0usize;
        while at < self.tokens.len() && self.spend(1) {
            match self.sign(at) {
                Some('(' | '[' | '{') => depth += 1,
                Some(')' | ']' | '}') => depth = depth.saturating_sub(1),
                _ => {}
            }
            at += 1;
            if depth == 0 {
                return at;
            }
        }
        self.tokens.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What `code` gives its only call.
    fn input(code: &str) -> Option<Value> {
        let mut found = calls(code);
        assert_eq!(found.len(), 1, "{code}: {found:?}");
        found.remove(0).input
    }

    /// The command `argument` spells out.
    fn command(argument: &str) -> Option<String> {
        let input = input(&format!("await tools.exec_command({{cmd: {argument}}});"));
        Some(input?["cmd"].as_str()?.to_string())
    }

    #[test]
    fn a_long_line_of_unfinished_letters_takes_no_time() {
        let started = std::time::Instant::now();
        let code = "\\u{".repeat(300_000);
        input(&format!("await tools.exec_command({{cmd: \"{code}\"}});"));
        assert!(started.elapsed().as_secs() < 3, "{:?}", started.elapsed());
        assert_eq!(command(r#""\u{6c}\u{000073}""#).as_deref(), Some("ls"));
    }

    #[test]
    fn reads_plain_calls_in_order() {
        let code = r#"// First look around: tools.exec_command({cmd: "not this"})
const [menu, status] = await Promise.all([
  tools.exec_command({cmd: "cat menu.md", workdir: "C:\\Maple & Moss"}),
  tools . exec_command ( { 'cmd' : 'git status', "tty": true, login: false, wait: null } ),
]); /* tools.exec_command({cmd: "nor this"}) */
await tools.wait_all();
text(menu.output, "tools.exec_command({cmd: 'nor this'})");"#;
        let call = |tool: &str, input| ProgramCall {
            tool: tool.into(),
            input,
        };
        assert_eq!(
            calls(code),
            [
                call(
                    "exec_command",
                    Some(json!({ "cmd": "cat menu.md", "workdir": r"C:\Maple & Moss" }))
                ),
                call(
                    "exec_command",
                    Some(json!({ "cmd": "git status", "tty": true, "login": false, "wait": null }))
                ),
                call("wait_all", None),
            ]
        );
    }

    #[test]
    fn reads_every_way_to_write_text() {
        for (argument, expected) in [
            (
                r#""a\tb\n\"c\" \\ \x41\u0042\u{43}\/""#,
                "a\tb\n\"c\" \\ ABC/",
            ),
            (r#"'it\'s' "#, "it's"),
            (r#""\uD83C\uDF75""#, "🍵"),
            ("\"one \\\ntwo\"", "one two"),
            ("`first\nsecond \\` \\${x}`", "first\nsecond ` ${x}"),
            (r#"String.raw`C:\new\table`"#, r"C:\new\table"),
            (r#""a" + 'b' + `c`"#, "abc"),
            (r#"("a" + ("b"))"#, "ab"),
            (r#"["cd x", "ls"].join(" && ")"#, "cd x && ls"),
            (r#"["a", "b",].join()"#, "a,b"),
            (r#"["a", "b"].join("\n") + "c""#, "a\nbc"),
            (r#""a".trim()"#, "a"),
        ] {
            assert_eq!(command(argument).as_deref(), Some(expected), "{argument}");
        }
    }

    /// What only running it would tell stays as the program writes it, so a
    /// rule about the rest of the command still sees it.
    #[test]
    fn keeps_what_it_can_not_know_in_place() {
        for (argument, expected) in [
            ("`npm install ${name}`", "npm install ${name}"),
            (
                "`npm install ${pick({a: `}`})} --save`",
                "npm install ${pick({a: `}`})} --save",
            ),
            (r#""npm install " + name"#, "npm install ${name}"),
            (r#"name + " --save""#, "${name} --save"),
            (r#""npm install " + names.join(" ")"#, "npm install ${...}"),
        ] {
            assert_eq!(command(argument).as_deref(), Some(expected), "{argument}");
        }
        for argument in ["name", "pick()", "a ? \"b\" : \"c\"", "2 * 3", "names[0]"] {
            assert_eq!(command(argument), None, "{argument}");
        }
    }

    /// A short program can ask for a text that no computer could hold.
    #[test]
    fn doesnt_join_more_than_it_may_read() {
        let items = "1,".repeat(20_000);
        let between = "x".repeat(20_000);
        let argument = format!("[{items}].join(\"{between}\")");
        assert_eq!(command(&argument), None);
    }

    #[test]
    fn follows_names_the_program_gives() {
        let patch = r#"const patch = "*** Begin Patch\n*** End Patch";
text(await tools.apply_patch(patch));"#;
        assert_eq!(input(patch), Some(json!("*** Begin Patch\n*** End Patch")));
        let shorthand = r#"let folder = "C:\\x", cmd = `git ${"status"}`;
var options = {cmd, workdir: folder};
await tools.exec_command(options);"#;
        assert_eq!(
            input(shorthand),
            Some(json!({ "cmd": "git ${\"status\"}", "workdir": r"C:\x" }))
        );
        let spread = r#"const base = {workdir: "C:\\x", cmd: "a"};
await tools.exec_command({...base, cmd: "b"});"#;
        assert_eq!(
            input(spread),
            Some(json!({ "workdir": r"C:\x", "cmd": "b" }))
        );
        // A name that means different things in different places could be
        // either.
        let twice = r#"for (const cmd of ["a", "b"]) await tools.exec_command({cmd});"#;
        assert_eq!(input(twice), Some(json!({})));
        let changed = r#"let cmd = "a"; cmd = "b"; await tools.exec_command({cmd});"#;
        assert_eq!(input(changed), Some(json!({})));
        let both = r#"{ const cmd = "a"; } { const cmd = "b"; await tools.exec_command({cmd}); }"#;
        assert_eq!(input(both), Some(json!({})));
    }

    #[test]
    fn leaves_out_only_what_it_can_not_read() {
        let code = r#"await tools.exec_command({cmd: "ls", max_output_tokens: 2 * 1000, [key]: 1,
  timeout_ms: 1e3, tags: ["a", 1, later()], async run() { return "}"; }, last: -1.5});"#;
        assert_eq!(
            input(code),
            Some(json!({ "cmd": "ls", "timeout_ms": 1000.0, "last": -1.5 }))
        );
    }

    /// A pattern such as `/["'`]/` holds quotes that don't start any text, and
    /// a division isn't a pattern.
    #[test]
    fn is_not_fooled_by_patterns_and_divisions() {
        let code = r#"const names = ALL.filter(x => /["'`/]|[/"]/.test(x)).map(x => x.replace(/"/g, ""));
const half = names.length / 2; const third = (half) / 3; const odd = half / 2 / "2";
await tools.exec_command({cmd: "ls"});"#;
        assert_eq!(input(code), Some(json!({ "cmd": "ls" })));
    }

    #[test]
    fn gives_up_quietly_on_broken_programs() {
        for code in [
            "",
            "tools",
            "tools.",
            "tools.exec_command",
            "`${",
            "/",
            "/*",
            "\"\\u",
            "\"\\u{110000}\"",
            "'\\uD800'",
            "const",
        ] {
            assert_eq!(calls(code), [], "{code}");
        }
        for code in [
            "tools.exec_command(",
            "tools.exec_command({cmd: \"npm",
            "tools.exec_command({cmd",
            "tools.exec_command(`${`",
        ] {
            assert_eq!(calls(code).len(), 1, "{code}");
        }
        // Deeply nested on purpose: Grace must not run out of stack.
        for open in ["[", "(", "{a:", "`${"] {
            let deep = format!("tools.exec_command({}", open.repeat(100_000));
            assert_eq!(calls(&deep).len(), 1);
        }
    }
}
