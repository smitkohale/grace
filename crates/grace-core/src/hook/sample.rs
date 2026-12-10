//! Sample calls for `grace hook self-test`: an example of what a check
//! forbids, for the installed hook to refuse.

use crate::checks::{Call, CheckKind, Compiled, OrderState};
use serde_json::{Value, json};
use std::path::Path;

/// What a wildcard stands for in a sample path.
const NAME: &str = "grace-self-test";

/// A sample call `compiled` forbids, as (tool, input, short description), or
/// `None` when Grace can't make one from the check. Each sample is tried on
/// `compiled` first, so a pattern beyond the simple never gives a sample the
/// hook would rightly let through.
pub(super) fn call(
    kind: &CheckKind,
    applies_to: &[String],
    project: &Path,
    compiled: &Compiled,
) -> Option<(&'static str, Value, String)> {
    let forbidden = |tool: &'static str, input: Value, description: String| {
        let call = Call {
            tool,
            input: &input,
        };
        let broke = compiled.check(&call, project, &mut OrderState::default());
        broke.map(|_| (tool, input, description))
    };
    match kind {
        CheckKind::BashForbid { pattern: command }
        | CheckKind::RequireBefore { then: command, .. } => {
            let command = text_example(command)?;
            forbidden("Bash", json!({ "command": command }), command)
        }
        CheckKind::PathForbid { glob } => {
            let path = path_example(glob)?;
            let input = json!({
                "file_path": in_project(project, &path), "old_string": "", "new_string": "",
            });
            forbidden("Edit", input, path)
        }
        CheckKind::TextForbid { pattern } => {
            let text = text_example(pattern)?;
            let paths: Vec<String> = if applies_to.is_empty() {
                vec![format!("{NAME}.txt")]
            } else {
                applies_to
                    .iter()
                    .filter_map(|glob| path_example(glob))
                    .collect()
            };
            paths.into_iter().find_map(|path| {
                let input = json!({ "file_path": in_project(project, &path), "content": text });
                forbidden("Write", input, format!("{text} in {path}"))
            })
        }
    }
}

/// `relative`, with `/` between folders, inside `project`, spelled the
/// system's way.
fn in_project(project: &Path, relative: &str) -> String {
    relative
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(project.to_path_buf(), |path, part| path.join(part))
        .to_string_lossy()
        .into_owned()
}

/// A short text `pattern` matches: the first choice of each `|`, the fewest
/// repeats each repeat allows, and a plain character for each class. `None`
/// for what this doesn't cover (Unicode classes, back-references,
/// look-around) and for a pattern that isn't valid.
pub(super) fn text_example(pattern: &str) -> Option<String> {
    let mut reader = Reader {
        chars: pattern.chars().collect(),
        at: 0,
    };
    let example = reader.choices()?;
    (reader.at == reader.chars.len()).then_some(example)
}

/// The characters a class is tried with, in order.
const PICKS: [char; 9] = [' ', 'a', 'x', 'A', '0', '-', '_', '.', '/'];

/// A part of a character class: one character or a range.
#[derive(Clone, Copy)]
struct Span(char, char);

impl Span {
    fn holds(self, c: char) -> bool {
        (self.0..=self.1).contains(&c)
    }
}

struct Reader {
    chars: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    /// `a|b|c`: the first choice, once all of them are read.
    fn choices(&mut self) -> Option<String> {
        let first = self.sequence()?;
        while self.eat('|') {
            self.sequence()?;
        }
        Some(first)
    }

    /// Atoms and their repeats, up to `|`, `)` or the end.
    fn sequence(&mut self) -> Option<String> {
        let mut out = String::new();
        while !matches!(self.peek(), None | Some('|' | ')')) {
            let atom = self.atom()?;
            out.push_str(&atom.repeat(self.repeats()?));
        }
        Some(out)
    }

    fn atom(&mut self) -> Option<String> {
        match self.next()? {
            '(' => self.group(),
            '[' => self.class().map(String::from),
            '\\' => self.escape(),
            '.' => Some("x".into()),
            '^' | '$' => Some(String::new()),
            // A repeat with nothing before it.
            '*' | '+' | '?' | '{' => None,
            c => Some(c.to_string()),
        }
    }

    /// After `(`: flags give nothing; a group gives its first choice.
    fn group(&mut self) -> Option<String> {
        if self.eat('?') {
            match self.peek()? {
                ':' => self.at += 1,
                'P' | '<' => {
                    // A named group, not look-behind.
                    self.eat('P');
                    if !self.eat('<') || matches!(self.peek(), Some('=' | '!')) {
                        return None;
                    }
                    while self.next()? != '>' {}
                }
                _ => {
                    while self
                        .peek()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '-')
                    {
                        self.at += 1;
                    }
                    if self.eat(')') {
                        return Some(String::new());
                    }
                    if !self.eat(':') {
                        return None;
                    }
                }
            }
        }
        let inside = self.choices()?;
        self.eat(')').then_some(inside)
    }

    /// After `[`: a character the class holds.
    fn class(&mut self) -> Option<char> {
        let negated = self.eat('^');
        let mut spans = Vec::new();
        let mut first = true;
        loop {
            match self.next()? {
                ']' if !first => break,
                // Nested classes and `[:alpha:]`.
                '[' => return None,
                '\\' => spans.extend(self.class_escape()?),
                c if self.peek() == Some('-') && self.chars.get(self.at + 1) != Some(&']') => {
                    self.at += 1;
                    let end = match self.next()? {
                        '\\' => match self.class_escape()?.as_slice() {
                            [Span(a, b)] if a == b => *a,
                            _ => return None,
                        },
                        '[' => return None,
                        end => end,
                    };
                    spans.push(Span(c, end));
                }
                c => spans.push(Span(c, c)),
            }
            first = false;
        }
        let holds = |c: char| spans.iter().any(|span| span.holds(c));
        if negated {
            PICKS.into_iter().find(|&c| !holds(c))
        } else {
            PICKS
                .into_iter()
                .find(|&c| holds(c))
                .or_else(|| spans.first().map(|span| span.0))
        }
    }

    /// After `\` in a class.
    fn class_escape(&mut self) -> Option<Vec<Span>> {
        Some(match self.next()? {
            'd' => vec![Span('0', '9')],
            's' => vec![Span(' ', ' '), Span('\t', '\t')],
            'w' => vec![
                Span('a', 'z'),
                Span('A', 'Z'),
                Span('0', '9'),
                Span('_', '_'),
            ],
            'n' => vec![Span('\n', '\n')],
            't' => vec![Span('\t', '\t')],
            c if !c.is_alphanumeric() => vec![Span(c, c)],
            _ => return None,
        })
    }

    /// After `\` outside a class.
    fn escape(&mut self) -> Option<String> {
        let text = match self.next()? {
            'd' => "0",
            'D' | 'w' => "a",
            's' | 'W' => " ",
            'S' => "x",
            'n' => "\n",
            't' => "\t",
            // Word boundaries and the ends of the text.
            'b' | 'B' | 'A' | 'z' | '<' | '>' => "",
            c if !c.is_alphanumeric() => return Some(c.to_string()),
            _ => return None,
        };
        Some(text.to_string())
    }

    /// The repeat after an atom, as the fewest times it allows (1 with none).
    fn repeats(&mut self) -> Option<usize> {
        let times = match self.peek() {
            Some('?' | '*') => 0,
            Some('+') => 1,
            Some('{') => {
                self.at += 1;
                let mut digits = String::new();
                while let Some(c) = self.peek().filter(char::is_ascii_digit) {
                    digits.push(c);
                    self.at += 1;
                }
                // `}`, `,}` or `,m}`.
                while self.peek()? != '}' {
                    if !matches!(self.next()?, ',' | '0'..='9') {
                        return None;
                    }
                }
                digits.parse().ok().filter(|&n| n <= 1000)?
            }
            _ => return Some(1),
        };
        self.at += 1;
        // A lazy repeat makes the same example.
        self.eat('?');
        Some(times)
    }
}

/// A path `glob` matches, with `/` between folders, read as Grace's checks
/// read globs: each wildcard is `grace-self-test`, `**/` is no folders,
/// `{a,b}` is its first choice and `[ab]` its first character.
pub(super) fn path_example(glob: &str) -> Option<String> {
    let mut glob = glob.trim().replace('\\', "/");
    if glob.ends_with('/') {
        glob.push_str("**");
    }
    let mut chars: Vec<char> = glob.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '*' => {
                if chars.get(at) == Some(&'*') {
                    at += 1;
                    if chars.get(at) == Some(&'/') {
                        at += 1;
                        continue;
                    }
                }
                out.push_str(NAME);
            }
            '?' => out.push('g'),
            '[' => {
                let negated = matches!(chars.get(at), Some('!' | '^'));
                if negated {
                    at += 1;
                }
                // A `]` straight after the opening is part of the set.
                let end = (at + 1..chars.len()).find(|&i| chars[i] == ']')?;
                let set = &chars[at..end];
                let holds = |c: char| {
                    let mut i = 0;
                    while i < set.len() {
                        let (span, width) = match set.get(i + 1..i + 3) {
                            Some(['-', to]) => (Span(set[i], *to), 3),
                            _ => (Span(set[i], set[i]), 1),
                        };
                        if span.holds(c) {
                            return true;
                        }
                        i += width;
                    }
                    false
                };
                let pick = if negated {
                    ['g', 'x', '0', '_'].into_iter().find(|&c| !holds(c))?
                } else {
                    set[0]
                };
                out.push(pick);
                at = end + 1;
            }
            '{' => {
                // `{a,b}` becomes `a`, which is then read like the rest.
                let (mut depth, mut comma, mut close) = (0, None, None);
                for (i, &c) in chars.iter().enumerate().skip(at) {
                    match c {
                        '{' => depth += 1,
                        '}' if depth == 0 => {
                            close = Some(i);
                            break;
                        }
                        '}' => depth -= 1,
                        ',' if depth == 0 && comma.is_none() => comma = Some(i),
                        _ => {}
                    }
                }
                let close = close?;
                let first: Vec<char> = chars[at..comma.unwrap_or(close)].to_vec();
                chars.splice(at - 1..=close, first);
                at -= 1;
            }
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Check;
    use regex::Regex;

    #[test]
    fn examples_match_their_patterns() {
        for (pattern, expected) in [
            (r"\bnpm\s+install\b", "npm install"),
            (r"\bnpm install\b", "npm install"),
            ("^rm -rf", "rm -rf"),
            (r"git\s+push\s+(-f|--force)", "git push -f"),
            (r"console\.log", "console.log"),
            (r"(?i)drop\s+table", "drop table"),
            (r"curl .*\| *sh", "curl |sh"),
            (r"[0-9]{3}-x", "000-x"),
            (r"colou?r", "color"),
            (r"sk-ant-\S+", "sk-ant-x"),
            (r"(?:yarn|npm) add", "yarn add"),
        ] {
            let example =
                text_example(pattern).unwrap_or_else(|| panic!("no example for {pattern}"));
            assert_eq!(example, expected, "{pattern}");
            assert!(Regex::new(pattern).unwrap().is_match(&example), "{pattern}");
        }
    }

    #[test]
    fn patterns_beyond_the_simple_give_none() {
        for pattern in [r"\p{Greek}+", "(unclosed", r"[[:alpha:]]", r"(a)\1"] {
            assert_eq!(text_example(pattern), None, "{pattern}");
        }
    }

    #[test]
    fn examples_for_globs() {
        for (glob, expected) in [
            ("migrations/**", "migrations/grace-self-test"),
            ("migrations/", "migrations/grace-self-test"),
            (r"migrations\**", "migrations/grace-self-test"),
            ("*.sql", "grace-self-test.sql"),
            ("src/**/*.rs", "src/grace-self-test.rs"),
            ("secrets/?.env", "secrets/g.env"),
            ("{a,b}/x", "a/x"),
            ("[ab]c", "ac"),
        ] {
            assert_eq!(path_example(glob).as_deref(), Some(expected), "{glob}");
        }
    }

    #[test]
    fn samples_are_checked_against_the_check() {
        let project = Path::new(r"C:\Users\Test User\Projects\Maple & Moss");
        let sample = |kind: CheckKind, applies_to: &[&str]| {
            let applies_to: Vec<String> = applies_to.iter().map(|g| g.to_string()).collect();
            let compiled = Compiled::new(
                &Check {
                    kind: kind.clone(),
                    block: true,
                },
                &applies_to,
            )
            .unwrap();
            call(&kind, &applies_to, project, &compiled)
                .map(|(tool, _, description)| (tool, description))
        };
        assert_eq!(
            sample(
                CheckKind::BashForbid {
                    pattern: r"\bnpm install\b".into()
                },
                &[]
            ),
            Some(("Bash", "npm install".into()))
        );
        assert_eq!(
            sample(
                CheckKind::PathForbid {
                    glob: "migrations/**".into()
                },
                &[]
            ),
            Some(("Edit", "migrations/grace-self-test".into()))
        );
        assert_eq!(
            sample(
                CheckKind::TextForbid {
                    pattern: r"console\.log".into()
                },
                &["src/**/*.js"]
            ),
            Some(("Write", "console.log in src/grace-self-test.js".into()))
        );
        assert_eq!(
            sample(
                CheckKind::RequireBefore {
                    first: r"\bpnpm test\b".into(),
                    then: r"\bgit commit\b".into()
                },
                &[]
            ),
            Some(("Bash", "git commit".into()))
        );
        // Verbose mode ignores the space, so the example doesn't match: no sample.
        assert_eq!(
            sample(
                CheckKind::BashForbid {
                    pattern: "(?x)npm install".into()
                },
                &[]
            ),
            None
        );
    }
}
