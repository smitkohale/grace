//! Redaction: removes secrets and personal data before anything is stored or
//! shown (spec §12, R8). Replacements read `[redacted:<kind>]`.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::sync::{LazyLock, OnceLock};

const API_KEY: &str = "[redacted:api-key]";
const TOKEN: &str = "[redacted:token]";

/// One pattern plus a check that decides whether a match is really a secret
/// (`None` keeps the original text).
struct Rule {
    re: Pattern,
    /// What a text has to contain for a match, in the cases that `needs` has.
    needs: Needs,
    /// The same as a pattern: every match has one of its own in it, after
    /// nothing but [`is_in_name`]. Looking for it is much quicker.
    hint: Option<Pattern>,
    replace: Replace,
}

/// A pattern that's built the first time a text needs it. Each call that
/// Grace's hook checks is a process of its own, and building them all takes
/// longer than everything else it does.
struct Pattern {
    text: String,
    built: OnceLock<Regex>,
}

impl Pattern {
    fn new(text: impl Into<String>) -> Pattern {
        Pattern {
            text: text.into(),
            built: OnceLock::new(),
        }
    }

    fn get(&self) -> &Regex {
        self.built
            .get_or_init(|| Regex::new(&self.text).expect("redaction pattern is valid"))
    }
}

/// The words that say whether a rule has to look at a text.
#[derive(Clone, Copy)]
enum Needs {
    /// One of these is enough.
    Word(&'static [&'static str]),
    /// One of these, and a word of a secret's name.
    Named(&'static [&'static str]),
    /// One of these, and then the pattern has to be in the text as it came,
    /// before other rules changed it.
    Match(&'static [&'static str]),
    /// The same, in upper or lower case. These are in lower case.
    AnyCase(&'static [&'static str]),
}

/// Whether `text` has one of the lower-case `words` in it, as `(?i)` reads
/// them: `ſ` is an `s` there too, and the Kelvin sign a `k`.
fn has_in_any_case(text: &str, words: &[&str]) -> bool {
    let bytes = text.as_bytes();
    let starts = |at: usize, word: &str| {
        let part = bytes.get(at..at + word.len());
        part.is_some_and(|part| part.eq_ignore_ascii_case(word.as_bytes()))
    };
    let mut first = [false; 256];
    for word in words {
        let letter = word.as_bytes()[0];
        first[usize::from(letter)] = true;
        first[usize::from(letter.to_ascii_uppercase())] = true;
    }
    bytes
        .iter()
        .enumerate()
        .any(|(at, byte)| first[usize::from(*byte)] && words.iter().any(|word| starts(at, word)))
        || text.contains(['\u{17f}', '\u{212a}'])
}

/// The characters of a name in front of a `=`.
fn is_in_name(byte: &u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_.-".contains(byte)
}

/// What takes a match's place. `None` keeps it, and looks on inside it.
#[derive(Clone, Copy)]
enum Replace {
    Match(fn(&Captures) -> Option<String>),
    /// Given the text after the match too. Also says how much of that goes.
    Longer(fn(&Captures, &str) -> Option<(String, usize)>),
}

fn rule(needs: Needs, pattern: &str, replace: fn(&Captures) -> Option<String>) -> Rule {
    rule_for(needs, pattern, Replace::Match(replace))
}

fn rule_for(needs: Needs, pattern: impl Into<String>, replace: Replace) -> Rule {
    Rule {
        re: Pattern::new(pattern),
        needs,
        hint: None,
        replace,
    }
}

fn has_digit_and_letter(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit()) && text.chars().any(|c| c.is_ascii_alphabetic())
}

/// The names of secrets, as part of a longer name or not.
const SECRET: &str = r"(?:passwd|password|passphrase|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|auth|(?:private|encryption|account|signing|master)[_-]?key)";

/// What's in every such name, and in those with a `pass`, in lower case.
const IN_NAMES: &[&str] = &["pass", "pwd", "secret", "token", "key", "auth"];

/// A whole name that suggests a secret, of the characters in `class`. A short
/// `pass` has to be its last word: `DB_PASS` and `dbPass`, not `bypass`.
fn named(class: &str) -> String {
    format!(
        r"(?:[{class}]*{SECRET}[{class}]*|(?:[{class}]*[_.:-])?pass|[{class}]*(?-i:[a-z0-9]Pass))"
    )
}

/// A value after an opening quote, up to the closing one, or else up to where
/// a space or a quote ends it. In JSON the quotes have a `\` before them.
const VALUE: &str = r#"(?:(")((?:\\.|[^"\\\r\n])+)"|(')((?:\\.|[^'\\\r\n])+)'|(\\+")((?:[^"\\\r\n]|\\+[^"\\\r\n])+)(\\+")|(\\*["']?)(,*(?:\\*[^\s"',;\\])+))"#;

/// What [`VALUE`] found, its first group being `first`: the value, and the
/// quotes around it.
fn value<'a>(c: &'a Captures, first: usize) -> (&'a str, &'a str, &'a str) {
    let group = |n: usize| c.get(first + n).map(|found| found.as_str());
    if let Some(value) = group(1) {
        return ("\"", value, "\"");
    }
    if let Some(value) = group(3) {
        return ("'", value, "'");
    }
    if let Some(value) = group(5) {
        return (
            group(4).unwrap_or_default(),
            value,
            group(6).unwrap_or_default(),
        );
    }
    (
        group(7).unwrap_or_default(),
        group(8).unwrap_or_default(),
        "",
    )
}

/// A password without quotes can have commas in it. How much of `after`, the
/// text that follows its first part, still belongs to it: not the next
/// `name=value`, nor a comma that ends it.
fn past_commas(after: &str) -> usize {
    let mut end = 0;
    while after[end..].starts_with(',') {
        let rest = after[end..].trim_start_matches(',');
        let part = &rest[..one_word(rest, ",")];
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
        let next = part.trim_start_matches(word);
        let is_name = next.len() < part.len() && next.starts_with([':', '=']);
        if part.is_empty() || is_name || part.starts_with(['[', '{', '(']) {
            break;
        }
        end = after.len() - rest.len() + part.len();
    }
    end
}

/// How much of `text` comes before a space, a quote, a `;` or one of `ends`.
fn one_word(text: &str, ends: &str) -> usize {
    let stop = |c: char| c.is_whitespace() || "\"';".contains(c) || ends.contains(c);
    let word = &text[..text.find(stop).unwrap_or(text.len())];
    // In JSON, a quote has a `\\` before it.
    match text[word.len()..].starts_with(['"', '\'']) {
        true => word.trim_end_matches('\\').len(),
        false => word.len(),
    }
}

/// A command's argument goes on up to a space.
fn rest_of_word(after: &str) -> usize {
    one_word(after, "")
}

/// Replaces the [`VALUE`] at the group `first`, the secret `name`'s, if it
/// looks like one. Without quotes, `more` says how much of `after` is still
/// part of it.
fn hide(
    c: &Captures,
    first: usize,
    name: &str,
    after: &str,
    more: fn(&str) -> usize,
) -> Option<(String, usize)> {
    let (open, found, close) = value(c, first);
    let more = if close.is_empty() { more(after) } else { 0 };
    let kind = kind(name, &format!("{found}{}", &after[..more]))?;
    let before = &c[0][..c[0].len() - open.len() - found.len() - close.len()];
    Some((format!("{before}{open}{kind}{close}"), more))
}

/// Whether only a `pass` at its end makes `name` one of a secret.
fn is_short_pass(name: &str) -> bool {
    static LONGER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("(?i){SECRET}")).expect("the pattern is valid"));
    name.to_ascii_lowercase().ends_with("pass") && !LONGER.is_match(name)
}

/// A count, as in `pass: 120`, or the other result.
fn is_result(value: &str) -> bool {
    let number = |c: char| c.is_ascii_digit() || ".,/%".contains(c);
    (value.len() < 6 && value.chars().all(number)) || value.to_ascii_lowercase().starts_with("fail")
}

/// Whether the value of a name that ends in `pass` is a password. Such a name
/// can also be about tests, or the first of two times.
fn is_pass_value(c: &Captures, after: &str) -> bool {
    let (name, between) = (&c[1], &c[2]);
    let (open, found, _) = value(c, 3);
    if is_result(found) {
        return false;
    }
    let apart = between.contains(char::is_whitespace);
    if !open.is_empty() || !apart {
        return true;
    }
    // `--- PASS: TestName`
    let (upper, longer) = (
        !name.contains(|c: char| c.is_ascii_lowercase()),
        name.len() > 4,
    );
    if upper || found.contains('(') {
        return upper && longer;
    }
    let after = after.trim_start_matches([' ', '\t']);
    let is_last = after.is_empty() || after.starts_with(['\r', '\n', '\\', '"', '\'', ',', '}']);
    (longer && is_last) || (found.len() >= 6 && has_digit_and_letter(found))
}

/// `name = value` and `"name": "value"` pairs whose name suggests a secret.
fn assignment(c: &Captures, after: &str) -> Option<(String, usize)> {
    let arrow = c[2].contains("=>") || c[2].contains(":=");
    let (open, found, _) = value(c, 3);
    // Without quotes, what follows an arrow is mostly code. A `:=` without
    // spaces is a Makefile's or a shell's.
    let is_code = c[2].contains(char::is_whitespace)
        || found.contains('(')
        || (c[2].contains("=>") && !has_digit_and_letter(found));
    if (arrow && open.is_empty() && is_code) || (is_short_pass(&c[1]) && !is_pass_value(c, after)) {
        return None;
    }
    let more = match is_password(&c[1]) {
        true => past_commas,
        false => |_: &str| 0,
    };
    hide(c, 3, &c[1], after, more)
}

/// `--password value`, `"--password", "value"` and `setx NAME value`.
fn argument(c: &Captures, after: &str) -> Option<(String, usize)> {
    let name = c[2].to_ascii_lowercase();
    let about = ["file", "stdin", "path", "length", "count", "name", "type"];
    let found = value(c, 4).1;
    if about.iter().any(|end| name.ends_with(end)) || !is_given(found) {
        return None;
    }
    // `openssl -pass` takes `pass:password`, which is a pair, and these.
    let from = ["pass:", "file:", "env:", "fd:", "stdin"];
    let is_from = from.iter().any(|start| found.starts_with(start));
    if is_short_pass(&name) && (is_result(found) || is_from) {
        return None;
    }
    hide(c, 4, &name, after, rest_of_word)
}

/// `name="password" value="…"`, as in a page or in .NET's settings.
fn attribute(c: &Captures, after: &str) -> Option<(String, usize)> {
    let found = value(c, 3);
    if found.0.is_empty() || (is_short_pass(&c[2]) && is_result(found.1)) {
        return None;
    }
    hide(c, 3, &c[2], after, |_| 0)
}

/// `net user name password`, which can also be the start of a sentence.
fn net_user(c: &Captures, after: &str) -> Option<(String, usize)> {
    let found = value(c, 2).1;
    let after = after.trim_start_matches([' ', '\t']);
    let ends = after.is_empty() || after.starts_with(['/', '\r', '\n', '\\', '"', '\'']);
    let is_word = found.chars().all(char::is_alphabetic);
    (is_given(found) && !found.starts_with(['/', '*']) && (ends || !is_word))
        .then(|| hide(c, 2, "password", after, |_| 0))
        .flatten()
}

/// `mysql -ppassword` and the like.
fn short_argument(c: &Captures, after: &str) -> Option<(String, usize)> {
    let found = value(c, 2).1;
    let only = |c: char| c.is_ascii_digit() || c == ':';
    // `docker run mysql -p3306:3306`
    let ports = found.contains(':') && found.chars().all(only);
    (is_given(found) && !ports)
        .then(|| hide(c, 2, "password", after, rest_of_word))
        .flatten()
}

/// How far to look for the end of a password in an address.
const ADDRESS: usize = 300;

/// `scheme://name:`, with a password and an `@` after it.
fn address(c: &Captures, after: &str) -> Option<(String, usize)> {
    // `http://[::1]:3000`
    let is_host = c[2]
        .strip_prefix('[')
        .is_some_and(|host| host.chars().all(|c| c.is_ascii_hexdigit()));
    // The name was another address's `scheme:`.
    let is_scheme = after.starts_with("//");
    if after.starts_with("[redacted") || is_port(after) || is_host || is_scheme {
        return None;
    }
    // Some passwords have a `/` or an `@` of their own.
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\');
    let near = after.char_indices().take(ADDRESS);
    let last = near
        .take_while(|(_, c)| !ends(*c))
        .filter(|(_, c)| *c == '@')
        .last();
    let first = || {
        let at = after.find(|c: char| c.is_whitespace() || matches!(c, '@' | '/'))?;
        after[at..].starts_with('@').then_some(at)
    };
    let end = last.map(|(at, _)| at).or_else(first).filter(|at| *at > 0)?;
    Some((format!("{}[redacted:credentials]", &c[0]), end))
}

/// Whether an argument is a value, not the next option or where the value
/// comes from.
fn is_given(value: &str) -> bool {
    !value.starts_with(['-', '$', '<', '%', '|', '>', '&'])
}

fn is_password(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("pass") || name.contains("pwd") || name.contains("secret")
}

/// Where a secret comes from, rather than the secret: `${NAME}`, `$(command)`,
/// `process.env.NAME`.
fn is_reference(value: &str) -> bool {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:\$\{\w+\}|\$\{\{(?:\s*[\w.-]+\s*\}\})?|\$\([\w./-]*\)?|\$\((?:cat|pass show|op read|security find-|gh auth)[\w./ :-]*\)",
            r"|(?:process\.env|import\.meta\.env|os\.environ|os\.getenv|ENV)(?:[.\[(][\w.\[(]*)?[\])};!]*)$",
        ))
        .expect("the pattern is valid")
    });
    REFERENCE.is_match(value)
}

/// Where a key is kept: `~/.ssh/id_ed25519`. Some keys start with a `/` too.
fn is_key_file(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let starts = ["~/", "./", "../"].iter().any(|one| value.starts_with(one));
    let ends = [".pem", ".key", ".p8", ".der", ".pub"];
    let named = ["", "_file", "_path", "-file", "-path"].iter().any(|end| {
        let name = name.strip_suffix(end);
        name.is_some_and(|name| name.ends_with("private_key") || name.ends_with("private-key"))
    });
    named
        && (starts
            || (value.starts_with('/') && value.contains('.'))
            || ends.iter().any(|end| value.ends_with(end)))
}

/// What to put in place of `value`, if the two look like a secret.
fn kind(name: &str, value: &str) -> Option<&'static str> {
    if value.starts_with("[redacted") || is_reference(value) {
        return None;
    }
    // `password: str)` only says what it is.
    let lower = value.trim_end_matches([')', ']', '>', '?', ';', ':']);
    let lower = lower.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "true"
            | "false"
            | "null"
            | "none"
            | "undefined"
            | "required"
            | "optional"
            | "string"
            | "str"
            | "yes"
            | "no"
    ) {
        return None;
    }
    if is_password(name) {
        return (value.chars().count() >= 3).then_some("[redacted:password]");
    }
    if is_key_file(name, value) {
        return None;
    }
    let looks_secret = |word: &str| {
        (word.len() >= 12 && has_digit_and_letter(word))
            || (word.len() >= 24 && !word.chars().all(|ch| ch.is_ascii_digit()))
    };
    value.split_whitespace().any(looks_secret).then_some(TOKEN)
}

/// A port, and what follows it, rather than a password: `8080/a`.
fn is_port(value: &str) -> bool {
    let rest = value.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = value.len() - rest.len();
    (1..=5).contains(&digits) && rest.starts_with('/')
}

/// Ordered from most to least specific; later rules never undo earlier ones.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(rules);

fn rules() -> Vec<Rule> {
    vec![
        // PEM private keys, complete or cut off.
        rule(
            Needs::Match(&["PRIVATE KEY-----"]),
            r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
            |_| Some("[redacted:private-key]".into()),
        ),
        rule(
            Needs::Match(&["eyJ"]),
            r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            |_| Some("[redacted:jwt]".into()),
        ),
        rule(
            Needs::Match(&["sk-ant-"]),
            r"\bsk-ant-[A-Za-z0-9_-]{20,}",
            |_| Some(API_KEY.into()),
        ),
        rule(Needs::Match(&["sk-"]), r"\bsk-[A-Za-z0-9_-]{32,}", |c| {
            has_digit_and_letter(&c[0][3..]).then(|| API_KEY.into())
        }),
        rule(
            Needs::Match(&["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]),
            r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})",
            |_| Some(TOKEN.into()),
        ),
        rule(
            Needs::Match(&["AKIA", "ASIA"]),
            r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b",
            |_| Some(API_KEY.into()),
        ),
        rule(Needs::Match(&["AIza"]), r"\bAIza[0-9A-Za-z_-]{35}", |_| {
            Some(API_KEY.into())
        }),
        rule(
            Needs::Match(&["xox"]),
            r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
            |_| Some(TOKEN.into()),
        ),
        rule(
            Needs::Match(&["sk_", "rk_"]),
            r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}",
            |_| Some(API_KEY.into()),
        ),
        // Groq, Hugging Face, xAI, Perplexity, Replicate and Tavily.
        rule(
            Needs::Match(&["gsk_", "hf_", "xai-", "pplx-", "r8_", "tvly-"]),
            r"\b(?:gsk_|hf_|xai-|pplx-|r8_|tvly-)[A-Za-z0-9_-]{24,}",
            |c| has_digit_and_letter(&c[0][5..]).then(|| API_KEY.into()),
        ),
        // GitLab, npm, PyPI, SendGrid, DigitalOcean and Shopify.
        rule(
            Needs::Match(&["gl", "npm_", "pypi-", "SG.", "_v1_", "shp"]),
            r"\b(?:gl(?:pat|ptt|rt|dt|cbt|soat)-[A-Za-z0-9_.-]{20,}|npm_[A-Za-z0-9]{36}|pypi-[A-Za-z0-9_-]{50,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|do[opr]_v1_[a-f0-9]{64}|shp(?:at|ca|pa|ss)_[a-fA-F0-9]{32})",
            |_| Some(TOKEN.into()),
        ),
        rule(
            Needs::AnyCase(&["bearer"]),
            r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]{16,}",
            |c| Some(format!("{} {TOKEN}", &c[1])),
        ),
        rule(
            Needs::AnyCase(&["basic"]),
            r"(?i)\b(basic)\s+([A-Za-z0-9+/]{12,}={0,2})",
            |c| {
                let value = &c[2];
                (has_digit_and_letter(value) || value.contains(['+', '/', '=']))
                    .then(|| format!("{} [redacted:credentials]", &c[1]))
            },
        ),
        rule_for(
            Needs::Word(&["uthorization", "UTHORIZATION"]),
            r#"(?i)\b(authorization\\*["']?\s*[:=]\s*\\*["']?(?:token|api-?key)\s+)([A-Za-z0-9._~+/=-]{16,})"#,
            Replace::Match(|c| has_digit_and_letter(&c[2]).then(|| format!("{}{TOKEN}", &c[1]))),
        ),
        rule_for(
            Needs::Word(&["://"]),
            r"\b([a-zA-Z][a-zA-Z0-9+.-]*://)([^\s:/@]*):",
            Replace::Longer(address),
        ),
        Rule {
            hint: Some(Pattern::new(format!(
                r#"(?i)(?:{SECRET}[A-Za-z0-9_.-]*|pass)\\*["']?\s*[:=]"#
            ))),
            ..rule_for(
                Needs::AnyCase(IN_NAMES),
                format!(
                    r#"(?i)\b({})(\\*["']?\s*(?:=>|:=|:\s*&?str(?:ing)?\s*=|[:=])\s*){VALUE}"#,
                    named("A-Za-z0-9_.-")
                ),
                Replace::Longer(assignment),
            )
        },
        // Cookies, as a request or a command has them. After the pairs above,
        // whose values can go on further.
        rule_for(
            Needs::Word(&["ookie", "OOKIE", "-b"]),
            r#"(?i)((?:\b(?:set-)?cookie\\*["']?(?:\s*:\s*|\s+|=)|\s-b\s+)\\*["']?)([^\s"'\\=:{(]+=[^\r\n"'\\]+)"#,
            Replace::Match(|c| Some(format!("{}[redacted:credentials]", &c[1]))),
        ),
        rule_for(
            Needs::Named(&[" -", "--", "\n-", "\t-", "'-", "\"-"]),
            format!(
                r#"(?i)((?:^|[\s"'`(\[,])--?)({})(\s+|\\*["']\s*,\s*){VALUE}"#,
                named(r"\w-")
            ),
            Replace::Longer(argument),
        ),
        rule_for(
            Needs::Named(&["setx", "SETX", "Setx", "set -"]),
            format!(
                r"(?i)\b(setx(?:\.exe)?\s+|set\s+-\w+\s+)({})(\s+){VALUE}",
                named(r"\w")
            ),
            Replace::Longer(argument),
        ),
        // `curl -u name:password`.
        rule_for(
            Needs::Word(&["curl"]),
            r#"\b(curl\b(?:[^\r\n;|&]|&[^&]|\\\r?\n)*?[\s"'](?:-[A-Za-z]*[uU]|--user|--proxy-user)(?:\\*["']\s*,\s*|=|\s*))(?:(\\*"[^"\s:]*:)([^"\\\r\n]+)|(\\*'[^'\s:]*:)([^'\\\r\n]+)|([^"'\s:]+:)([^\s"'\\]+))"#,
            Replace::Match(|c| {
                let (name, value) =
                    [(2, 3), (4, 5), (6, 7)]
                        .into_iter()
                        .find_map(|(name, value)| {
                            Some((c.get(name)?.as_str(), c.get(value)?.as_str()))
                        })?;
                (is_given(value) && !value.starts_with("[redacted"))
                    .then(|| format!("{}{name}[redacted:credentials]", &c[1]))
            }),
        ),
        rule_for(
            Needs::Word(&["net user", "NET USER", "net.exe", "net1"]),
            format!(
                r#"(?i)((?:^|[^\w.])net1?(?:\.exe)?\s+user\s+(?:\\*"[^"\r\n\\]+\\*"|[^\s"'/]+)\s+){VALUE}"#
            ),
            Replace::Longer(net_user),
        ),
        rule_for(
            Needs::Word(&["SecureString", "securestring"]),
            format!(r"(?i)(ConvertTo-SecureString\s+(?:-(?:AsPlainText|Force|String)\s+)*){VALUE}"),
            Replace::Longer(|c, after| {
                let found = value(c, 2).1;
                (is_given(found) && !found.starts_with('('))
                    .then(|| hide(c, 2, "password", after, rest_of_word))
                    .flatten()
            }),
        ),
        // `mysql -ppassword`, `sshpass -p password`, `docker login -p password`
        // and `redis-cli -a password`.
        rule_for(
            Needs::Word(&["mysql", "mariadb", "sshpass", "login", "redis-cli"]),
            format!(
                r#"\b((?:mysql|mysqldump|mysqladmin|mariadb|mariadb-dump)\b(?:[^\r\n;|&]|\\\r?\n)*?\s-p|(?:sshpass|(?:docker|podman|helm)\b[^\r\n;|&]*?\slogin\b(?:[^\r\n;|&]|\\\r?\n)*?)(?:\s+|\\*["']\s*,\s*\\*["'])-p(?:\\*["']\s*,\s*|\s*)|redis-cli\b(?:[^\r\n;|&]|\\\r?\n)*?(?:\s+|\\*["']\s*,\s*\\*["'])-a(?:\\*["']\s*,\s*|\s+)){VALUE}"#
            ),
            Replace::Longer(short_argument),
        ),
        // SQL. A quote that ends in the middle of a word is an apostrophe.
        rule_for(
            Needs::Word(&["assword", "ASSWORD", "dentified", "DENTIFIED"]),
            r#"(?i)\b(password\s+|identified\s+(?:with\s+\S+\s+)?by\s+(?:password\s+)?)(?:(')((?:\\.|''|[^'\\\r\n])+)'|(\\*")([^"\\\r\n]+)\\*")"#,
            Replace::Longer(|c, after| {
                let (quote, found) = match (c.get(3), c.get(5)) {
                    (Some(found), _) => (&c[2], found.as_str()),
                    (_, Some(found)) => (&c[4], found.as_str()),
                    _ => return None,
                };
                let by = c[1].to_ascii_lowercase().starts_with("identified");
                if after.starts_with(char::is_alphanumeric) || (quote != "'" && !by) {
                    return None;
                }
                let kind = kind("password", found)?;
                Some((format!("{}{quote}{kind}{quote}", &c[1]), 0))
            }),
        ),
        rule_for(
            Needs::Named(&["value", "Value", "VALUE"]),
            format!(
                r#"(?i)(\b(?:key|name|id)\s*=\s*\\*["']({})\\*["'](?:\s[^<>]*?)?\svalue\s*=\s*){VALUE}"#,
                named(r"\w.:-")
            ),
            Replace::Longer(attribute),
        ),
        // `<password>…</password>`.
        rule_for(
            Needs::Named(&["</"]),
            format!(r"(?i)(<({})(?:\s[^<>]*)?>)([^<\r\n]+)(</)", named(r"\w:.-")),
            Replace::Match(|c| {
                if is_short_pass(&c[2]) && is_result(c[3].trim()) {
                    return None;
                }
                let kind = kind(&c[2], c[3].trim())?;
                Some(format!("{}{kind}{}", &c[1], &c[4]))
            }),
        ),
    ]
}

static EMAIL: LazyLock<Rule> = LazyLock::new(|| {
    rule(
        Needs::Word(&["@"]),
        r"\b([A-Za-z0-9._%+-]+)@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b",
        // `git@host:org/repo` is an SSH address, not a person.
        |c| (&c[1] != "git").then(|| "[redacted:email]".into()),
    )
});

/// Applies `rule` to `text`, keeping it borrowed when nothing changes.
fn apply<'a>(rule: &Rule, text: Cow<'a, str>) -> Cow<'a, str> {
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    loop {
        if let Some(hint) = &rule.hint {
            let Some(hint) = hint.get().find_at(&text, at) else {
                break;
            };
            let before = &text.as_bytes()[at..hint.start()];
            at = hint.start()
                - before
                    .iter()
                    .rev()
                    .take_while(|byte| is_in_name(byte))
                    .count();
        }
        let Some(c) = rule.re.get().captures_at(&text, at) else {
            break;
        };
        let Some(found) = c.get(0) else { break };
        let replaced = match rule.replace {
            Replace::Match(replace) => replace(&c).map(|new| (new, 0)),
            Replace::Longer(replace) => replace(&c, &text[found.end()..]),
        };
        if let Some((new, more)) = replaced {
            out.push_str(&text[copied..found.start()]);
            out.push_str(&new);
            copied = found.end() + more;
            at = copied;
        } else {
            // Something else can begin in what it took for a value.
            let name = c.get(1).map(|name| name.end());
            at = name
                .filter(|end| *end > found.start())
                .unwrap_or(found.end());
        }
    }
    if copied == 0 {
        return text;
    }
    out.push_str(&text[copied..]);
    match out == *text {
        true => text,
        false => Cow::Owned(out),
    }
}

/// `text` with what `rules` find in it replaced.
fn redact_by<'a>(rules: &[Rule], text: &'a str) -> Cow<'a, str> {
    let mut out = Cow::Borrowed(text);
    let has = |words: &[&str]| words.iter().any(|one| text.contains(one));
    for rule in rules {
        let needed = match rule.needs {
            Needs::Word(words) => has(words),
            Needs::Named(words) => has(words) && has_in_any_case(&out, IN_NAMES),
            Needs::Match(words) => has(words) && rule.re.get().is_match(text),
            // A hint looks for itself, in the text as it is by now.
            Needs::AnyCase(words) if rule.hint.is_some() => has_in_any_case(&out, words),
            Needs::AnyCase(words) => has_in_any_case(text, words) && rule.re.get().is_match(text),
        };
        if needed {
            out = apply(rule, out);
        }
    }
    out
}

/// Removes secrets (and, by default, email addresses) from text.
#[derive(Debug, Clone)]
pub struct Redactor {
    emails: bool,
}

impl Redactor {
    pub fn new(redact_emails: bool) -> Self {
        Self {
            emails: redact_emails,
        }
    }

    /// Returns `text` with every secret replaced. Borrowed when nothing changed.
    pub fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut out = redact_by(&RULES, text);
        if self.emails && out.contains('@') {
            out = apply(&EMAIL, out);
        }
        out
    }

    /// A one-line, redacted summary of at most `max` characters.
    pub fn summary(&self, text: &str, max: usize) -> String {
        let text = text.trim_start();
        let mut start = prefix_chars(text, max * 4 + 64);
        if start.len() < text.len() {
            // Half a key at the end wouldn't look like one. Without a space
            // near the end, what could be a key goes.
            let space = start.rfind(char::is_whitespace);
            let space = space.filter(|at| start[..*at].chars().count() > max);
            let in_key = |c: char| c.is_ascii_alphanumeric() || "_-+/=.".contains(c);
            start = match space {
                Some(at) => &start[..at],
                None => start.trim_end_matches(in_key),
            };
            if start.is_empty() {
                start = text;
            }
        }
        truncate_chars(&one_line(&self.redact(start)), max)
    }
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(true)
    }
}

/// Cuts `text` to at most `max` characters, ending with `…` when cut. Never splits a character.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if text.char_indices().nth(max).is_none() {
        return text.to_string();
    }
    let cut = text
        .char_indices()
        .nth(max - 1)
        .map_or(0, |(index, _)| index);
    format!("{}…", &text[..cut])
}

/// The first `max` characters of `text`, without an ellipsis.
pub fn prefix_chars(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((index, _)) => &text[..index],
        None => text,
    }
}

/// Collapses every run of whitespace, including newlines, into one space.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str) -> String {
        Redactor::new(true).redact(text).into_owned()
    }

    fn built(rules: &[Rule]) -> usize {
        let hints = rules.iter().filter_map(|rule| rule.hint.as_ref());
        let patterns = rules.iter().map(|rule| &rule.re).chain(hints);
        patterns.filter(|one| one.built.get().is_some()).count()
    }

    /// The hook starts anew for each call, so it has to be quick from the
    /// first text on.
    #[test]
    fn builds_only_the_patterns_that_a_text_needs() {
        let rules = rules();
        for text in ["npm install left-pad", "git push --force origin main"] {
            assert_eq!(redact_by(&rules, text), text);
        }
        assert_eq!(built(&rules), 0);
        assert_eq!(
            redact_by(&rules, "PASSWORD=hunter2"),
            "PASSWORD=[redacted:password]"
        );
        // The pairs' hint and pattern, and SQL's `password '…'`.
        assert_eq!(built(&rules), 3);
    }

    #[test]
    fn every_pattern_is_valid() {
        for rule in rules() {
            rule.re.get();
            rule.hint.iter().for_each(|hint| {
                hint.get();
            });
        }
    }

    /// `(?i)` takes two more letters for an `s` and a `k`.
    #[test]
    fn finds_words_in_any_case_as_the_patterns_do() {
        let key = "QWxhZGRpbjpvcGVuIHNlc2FtZQ==";
        for name in ["Basic", "BASIC", "ba\u{17f}ic"] {
            assert_eq!(
                r(&format!("{name} {key}")),
                format!("{name} [redacted:credentials]")
            );
        }
    }

    #[test]
    fn redacts_anthropic_key() {
        let out =
            r("export ANTHROPIC_API_KEY sk-ant-api03-AbCdEf0123456789_xyzXYZ-0123456789abcdef");
        assert!(out.contains("[redacted:api-key]"), "{out}");
        assert!(!out.contains("sk-ant-api03"), "{out}");
    }

    #[test]
    fn redacts_openai_keys() {
        assert_eq!(
            r("key sk-proj-Ab12Cd34Ef56Gh78Ij90Kl12Mn34Op56Qr78"),
            "key [redacted:api-key]"
        );
        assert_eq!(
            r("sk-0123456789abcdefABCDEF0123456789abcd"),
            "[redacted:api-key]"
        );
    }

    #[test]
    fn redacts_github_tokens() {
        assert_eq!(
            r("ghp_0123456789abcdefghijABCDEFGHIJ012345"),
            "[redacted:token]"
        );
        assert_eq!(
            r("gho_0123456789abcdefghijABCDEFGHIJ012345"),
            "[redacted:token]"
        );
        assert_eq!(
            r("github_pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuv"),
            "[redacted:token]"
        );
    }

    #[test]
    fn redacts_cloud_and_saas_keys() {
        assert_eq!(r("AKIAIOSFODNN7EXAMPLE"), "[redacted:api-key]");
        assert_eq!(
            r("AIzaSyA-0123456789abcdefghijklmnopqrstu"),
            "[redacted:api-key]"
        );
        assert_eq!(r("xoxb-123456789012-abcdefABCDEF"), "[redacted:token]");
        assert_eq!(r("sk_live_0123456789abcdefABCD"), "[redacted:api-key]");
        assert_eq!(r("rk_live_0123456789abcdefABCD"), "[redacted:api-key]");
    }

    #[test]
    fn redacts_newer_kinds_of_keys() {
        // Put together here: GitHub refuses a push with one written out.
        let openrouter = format!("sk-or-v1-{}", "0123456789abcdef".repeat(4));
        assert_eq!(r(&openrouter), "[redacted:api-key]");
        for key in [
            "gsk_0123456789abcdefghijABCDEFGHIJ0123456789abcdefghijAB",
            "hf_0123456789abcdefghijABCDEFGHIJabcd",
            "xai-0123456789abcdefghijABCDEFGHIJ0123456789",
            "pplx-0123456789abcdefghijABCDEFGHIJ0123456789",
        ] {
            assert_eq!(r(&format!("key {key} end")), "key [redacted:api-key] end");
        }
        for token in [
            "glpat-0123456789abcdefghij",
            "npm_0123456789abcdefghijABCDEFGHIJ012345",
            "SG.0123456789abcdefghij.0123456789abcdefghijABCDEFGHIJ",
        ] {
            assert_eq!(r(&format!("key {token} end")), "key [redacted:token] end");
        }
        let plain = "npm_config_registry hf_hub_download_with_progress_bars gsk_ glpat-";
        assert_eq!(r(plain), plain);
    }

    #[test]
    fn redacts_jwt() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        assert_eq!(r(&format!("token {jwt} end")), "token [redacted:jwt] end");
    }

    #[test]
    fn redacts_private_key_blocks_even_when_cut_off() {
        let full = "a\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----\nb";
        assert_eq!(r(full), "a\n[redacted:private-key]\nb");
        let cut = "x -----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA";
        assert_eq!(r(cut), "x [redacted:private-key]");
    }

    #[test]
    fn redacts_bearer_and_basic_auth() {
        assert_eq!(
            r("Authorization: Bearer abcdef0123456789abcdef"),
            "Authorization: Bearer [redacted:token]"
        );
        assert_eq!(
            r("Authorization: Basic dXNlcjpwYXNzd29yZDEyMw=="),
            "Authorization: Basic [redacted:credentials]"
        );
    }

    #[test]
    fn redacts_url_credentials() {
        assert_eq!(
            r("git clone https://user:p4ssw0rd@example.com/repo.git"),
            "git clone https://user:[redacted:credentials]@example.com/repo.git"
        );
    }

    #[test]
    fn redacts_assignments() {
        assert_eq!(r("password=hunter2"), "password=[redacted:password]");
        assert_eq!(
            r("DB_PASSWORD: correct-horse"),
            "DB_PASSWORD: [redacted:password]"
        );
        assert_eq!(
            r(r#"{"api_key": "abc123def456ghi789"}"#),
            r#"{"api_key": "[redacted:token]"}"#
        );
        // Inside JSON, once and twice.
        assert_eq!(
            r(r#"{"text":"PASSWORD = \"hunter2\" here"}"#),
            r#"{"text":"PASSWORD = \"[redacted:password]\" here"}"#
        );
        assert_eq!(
            r(r#"{\\\"password\\\":\\\"hunter2\\\"}"#),
            r#"{\\\"password\\\":\\\"[redacted:password]\\\"}"#
        );
        assert_eq!(r(r"password=ab\cd\ef"), "password=[redacted:password]");
    }

    #[test]
    fn redacts_email_by_default_and_keeps_it_when_disabled() {
        assert_eq!(
            r("mail jane.doe+x@example.co.uk now"),
            "mail [redacted:email] now"
        );
        let keep = Redactor::new(false).redact("jane@example.com").into_owned();
        assert_eq!(keep, "jane@example.com");
    }

    #[test]
    fn redacts_passwords_given_to_a_command() {
        // None of these is a real one.
        for (text, wanted) in [
            (
                "tool --password hunter2 --force",
                "tool --password [redacted:password] --force",
            ),
            (
                "tool --token 'abc123def456ghi' x",
                "tool --token '[redacted:token]' x",
            ),
            (
                "curl -u jane:hunter2 https://example.com",
                "curl -u jane:[redacted:credentials] https://example.com",
            ),
            (
                "curl --user 'jane:hun ter2' x",
                "curl --user 'jane:[redacted:credentials]' x",
            ),
            (
                "mysql -u root -phunter2 shop",
                "mysql -u root -p[redacted:password] shop",
            ),
            (
                "sshpass -p hunter2 ssh box",
                "sshpass -p [redacted:password] ssh box",
            ),
            (
                r#"["sshpass","-p","hunter2"]"#,
                r#"["sshpass","-p","[redacted:password]"]"#,
            ),
            (
                r#"["curl","-u","jane:hunter2"]"#,
                r#"["curl","-u","jane:[redacted:credentials]"]"#,
            ),
            (
                "docker login -u jane -p hunter2 example.com",
                "docker login -u jane -p [redacted:password] example.com",
            ),
            (
                "curl -b 'sid=abc123' x",
                "curl -b '[redacted:credentials]' x",
            ),
            (
                "setx MY_API_KEY abc123def456ghi",
                "setx MY_API_KEY [redacted:token]",
            ),
        ] {
            assert_eq!(r(text), wanted);
        }
    }

    #[test]
    fn redacts_whole_passwords() {
        for (text, wanted) in [
            (
                "DB_PASSWORD=S3cret,Pass99 next",
                "DB_PASSWORD=[redacted:password] next",
            ),
            (
                r#"password = "correct horse; battery" end"#,
                r#"password = "[redacted:password]" end"#,
            ),
            (
                r#"{"t":"password=\"correct horse\" end"}"#,
                r#"{"t":"password=\"[redacted:password]\" end"}"#,
            ),
            (
                r#"{"password":"hunter2","user":"jane"}"#,
                r#"{"password":"[redacted:password]","user":"jane"}"#,
            ),
            (
                r#"{password:hunter2,user:"jane"}"#,
                r#"{password:[redacted:password],user:"jane"}"#,
            ),
            (
                "<password>hunter2</password>",
                "<password>[redacted:password]</password>",
            ),
            (
                "Cookie: session=abc; theme=dark\nHost: x",
                "Cookie: [redacted:credentials]\nHost: x",
            ),
            (
                "Set-Cookie: sid=abc123; Path=/",
                "Set-Cookie: [redacted:credentials]",
            ),
        ] {
            assert_eq!(r(text), wanted);
        }
    }

    #[test]
    fn redacts_any_password_in_an_address() {
        for (text, wanted) in [
            (
                "redis://:hunter2@example.com/0",
                "redis://:[redacted:credentials]@example.com/0",
            ),
            (
                "postgres://jane:hun/ter@2@db.example.com/shop",
                "postgres://jane:[redacted:credentials]@db.example.com/shop",
            ),
        ] {
            assert_eq!(r(text), wanted);
        }
    }

    #[test]
    fn keeps_commands_without_passwords() {
        for text in [
            "tool --password-stdin < file",
            "tool --password --force",
            "--token $TOKEN and --password \"$PASS\"",
            "git push -u origin main",
            "docker run -u 1000:1000 image",
            "docker run -p 8080:80 image",
            "mkdir -p src/app",
            "mysql -p shop",
            "mysql -P 3306 -h db",
            "the password is required",
            "https://example.com:8080/a/b@c",
            "http://localhost:3000/@scope/name",
            "const token = getToken(user, next)",
            "the cookie: a small file",
            "setx PATH C:/tools",
        ] {
            assert_eq!(r(text), text);
        }
    }

    #[test]
    fn looks_on_inside_what_isnt_a_secret() {
        for (text, wanted) in [
            (
                r#""author": "use password=letmein""#,
                r#""author": "use password=[redacted:password]""#,
            ),
            (
                "http://localhost:8080/?next=postgres://jane:hunter2@db",
                "http://localhost:8080/?next=postgres://jane:[redacted:credentials]@db",
            ),
            (
                "postgres://jane:123#abc@db postgres://jane:12345?x@db/shop",
                "postgres://jane:[redacted:credentials]@db postgres://jane:[redacted:credentials]@db/shop",
            ),
            (
                "http://localhost:8080?a=1 http://localhost:8080#top, me@x",
                "http://localhost:8080?a=1 http://localhost:8080#top, me@x",
            ),
            (
                "http://example.com?to=postgres://jane:hunter2@db",
                "http://example.com?to=postgres://jane:[redacted:credentials]@db",
            ),
            (
                "http://[::1]:3000/@scope http://[::1]/postgres://jane:hunter2@db",
                "http://[::1]:3000/@scope http://[::1]/postgres://jane:[redacted:credentials]@db",
            ),
            (
                "tool --auth --password hunter2",
                "tool --auth --password [redacted:password]",
            ),
            (
                r"password=ab1,c\def x password=abc,,hunter2 x password=,hunter2",
                "password=[redacted:password] x password=[redacted:password] x password=[redacted:password]",
            ),
            (
                "--api-key abcdef123456,ghijkl789012 --password ab1,cd=ef",
                "--api-key [redacted:token] --password [redacted:password]",
            ),
            (
                r#"{"c":"tool --password ab1,cd\"}"#,
                r#"{"c":"tool --password [redacted:password]\"}"#,
            ),
            (
                "password=pw12,timeout=3,secret=xyz9,",
                "password=[redacted:password],timeout=3,secret=[redacted:password],",
            ),
            (
                "curl \\\n  -u jane:hunter2 x",
                "curl \\\n  -u jane:[redacted:credentials] x",
            ),
            (
                "mysql -u root -p12345678 shop",
                "mysql -u root -p[redacted:password] shop",
            ),
        ] {
            assert_eq!(r(text), wanted);
        }
        let ports = "docker run mysql -p3306:3306";
        assert_eq!(r(ports), ports);
    }

    /// Each text has its secret as `X`, which is the same made-up one in all.
    fn hides(kind: &str, texts: &[&str]) {
        let secret = match kind {
            "password" => "hunter2",
            _ => "abcd1234efgh5678ij",
        };
        for text in texts {
            let wanted = text.replace('X', &format!("[redacted:{kind}]"));
            assert_eq!(r(&text.replace('X', secret)), wanted);
        }
    }

    #[test]
    fn redacts_names_that_end_in_pass() {
        hides(
            "password",
            &[
                "DB_PASS=X",
                "export SMTP_PASS=X next",
                "SMTP_PASS = X",
                "pass: X",
                "smtp_pass: X",
                r#"auth: { user: "jane", pass: "X" }"#,
                r#"{"user":"jane","pass":"X"}"#,
                r#"{"t":"{\"pass\": \"X\"}"}"#,
                r#"db_pass = "X""#,
                "dbPass: 'X',",
                "PASSPHRASE=X",
                "gpg --passphrase X -d a",
                "gpg --passphrase=X -d a",
                "tool --db-pass X a",
                "<pass>X</pass>",
                "setx DB_PASS X",
            ],
        );
        assert_eq!(r("DB_PASS=letmein"), "DB_PASS=[redacted:password]");
        assert_eq!(r("db_pass: letmein\na"), "db_pass: [redacted:password]\na");
    }

    #[test]
    fn redacts_quoted_passwords_after_an_arrow_or_a_walrus() {
        hides(
            "password",
            &[
                "'password' => 'X',",
                ":password => \"X\"",
                "'pass'=>'X'",
                r#"password := "X""#,
                r#"{"t":"password := \"X\""}"#,
                r#"password: str = "X""#,
                "PASSWORD:=X",
            ],
        );
    }

    #[test]
    fn redacts_passwords_in_sql() {
        hides(
            "password",
            &[
                "CREATE USER jane WITH PASSWORD 'X';",
                "alter role jane password 'X'",
                "CREATE USER 'jane'@'%' IDENTIFIED BY 'X';",
                "IDENTIFIED WITH mysql_native_password BY 'X'",
                r#"IDENTIFIED BY "X""#,
                r#"{"sql":"IDENTIFIED BY \"X\""}"#,
            ],
        );
        assert_eq!(r("PASSWORD 'it''s me'"), "PASSWORD '[redacted:password]'");
    }

    #[test]
    fn redacts_values_beside_their_names() {
        hides(
            "password",
            &[
                r#"<add key="DbPassword" value="X" />"#,
                r#"<add key="Smtp:Pass" value="X" />"#,
                r#"<input name="password" type="password" value="X">"#,
                r#"{"t":"<input name=\"password\" value=\"X\">"}"#,
                "<input name='password' value='X'>",
            ],
        );
        hides("token", &[r#"<add key="ApiKey" value="X" />"#]);
    }

    #[test]
    fn redacts_long_keys_by_name() {
        hides(
            "token",
            &[
                r#""private_key": "X""#,
                "PRIVATE_KEY=X",
                "ENCRYPTION_KEY=X",
                "AccountName=jane;AccountKey=X;EndpointSuffix=a",
                "signing_key: X",
                "RAILS_MASTER_KEY=X",
                "tool --private-key X",
            ],
        );
        let hex = format!("PRIVATE_KEY=0x{}", "12ab".repeat(16));
        assert_eq!(r(&hex), "PRIVATE_KEY=[redacted:token]");
    }

    #[test]
    fn redacts_other_kinds_of_authorization() {
        hides(
            "token",
            &[
                "Authorization: token X",
                "authorization: ApiKey X",
                "curl -H 'Authorization: Token X' x",
            ],
        );
        for text in [
            "Authorization: token required-for-everything",
            "Authorization: ApiKey abc123",
        ] {
            assert_eq!(r(text), text);
        }
    }

    #[test]
    fn redacts_passwords_given_to_more_commands() {
        hides(
            "password",
            &[
                "net user jane X /add",
                "net user \"jane doe\" X",
                "cmdkey /add:box /user:jane /pass:X",
                "ConvertTo-SecureString \"X\" -AsPlainText -Force",
                "ConvertTo-SecureString -String 'X' -AsPlainText",
                "redis-cli -h box -a X ping",
                r#"["redis-cli","-a","X"]"#,
                "openssl rsa -passin pass:X -in a",
                "openssl rsa -passout pass:X -in a",
                "openssl enc -pass pass:X -in a",
            ],
        );
        for text in [
            "net user jane /delete",
            "a .net user accounts page",
            "net user accounts are kept here",
            "openssl enc -pass file:secret.txt -pass env:NAME",
            "ffmpeg -pass 1 a",
            "ConvertTo-SecureString $plain -Force",
        ] {
            assert_eq!(r(text), text);
        }
    }

    #[test]
    fn keeps_what_only_reads_like_a_password() {
        for text in [
            "passed: 120",
            "tests_passed=120",
            "pass: 120",
            "pass: 120, fail: 3",
            "pass=12,fail=3",
            "pass:fail",
            r#"{"pass":120,"fail":3}"#,
            "--- PASS: TestSaves2Files (0.00s)",
            "pass: the tests are green",
            "first_pass = collect(items2, names)",
            "bypass: abc123def",
            "compass = north12345",
            "bypass=abc123def --bypass abc123def",
            "passport: AB123456",
            "password => password.length",
            "(password)=>password.length",
            "password := readPassword()",
            "password=${DB_PASSWORD}",
            r#"password: "${DB_PASSWORD}""#,
            "password: ${{ secrets.DB_PASSWORD }}",
            "password=$(security find-it)",
            r#"password="$(cat /run/secrets/db)""#,
            "password: process.env.DB_PASSWORD,",
            r#"password = os.environ["DB_PASSWORD"]"#,
            r#"password = os.environ.get("DB_PASSWORD")"#,
            "def login(name: str, password: str):",
            "def login(password: str) -> None",
            "the password isn't 'here'",
            "ansible --private-key ~/.ssh/id_ed25519 a",
            "private_key: /home/jane/.ssh/id_ed25519",
            "ansible_ssh_private_key_file=/home/jane/.ssh/id_ed25519",
            "PRIVATE_KEY_PATH=./keys/server12.pem",
        ] {
            assert_eq!(r(text), text);
        }
        // What stands in for a missing one can be a real one.
        for text in [
            "password=${DB_PASSWORD:-hunter2}",
            "password=\"$(echo hunter2)\"",
            "PASSWORD:=hunter2.and.more",
            "${DB_PASSWORD:=letmein}",
            "PASSWORD:=letmein",
            "PASSWORD=\"$(openssl passwd -6 hunter2)\"",
            "PASSWORD=\"$(tool -nbB admin hunter2)\"",
        ] {
            let out = r(text);
            assert!(
                !out.contains("hunter2") && !out.contains("letmein"),
                "{out}"
            );
        }
    }

    #[test]
    fn a_long_line_takes_no_time() {
        for part in [
            "token=1,",
            "password=ab,",
            "password=,a",
            "http://a:1/",
            "a://b:c@",
            "--auth --token ",
            "token=\"a token='a ",
            "curl -u $a:b ",
            "basic auth=true,",
            "pass=1,",
            "db_pass: a ",
            "name=\"password\" ",
            "name='password' value='' ",
            "password 'a",
            "identified with a ",
            "redis-cli -a ",
            "net user a ",
        ] {
            let text = part.repeat(200_000 / part.len()) + "@";
            let started = std::time::Instant::now();
            r(&text);
            let took = started.elapsed();
            assert!(took.as_secs() < 5, "{part}: {took:?}");
        }
    }

    #[test]
    fn a_summary_of_text_without_spaces_is_still_full() {
        let text = format!("Fix: {}", "\u{4fee}".repeat(900));
        let s = Redactor::new(true).summary(&text, 100);
        assert_eq!(s.chars().count(), 100);
        let json = format!("Fix: {}", r#"{"a":1,"b":[2,3]},"#.repeat(60));
        let s = Redactor::new(true).summary(&json, 100);
        assert_eq!(s.chars().count(), 100);
        let s = Redactor::new(true).summary(&"a/b".repeat(300), 100);
        assert_eq!(s.chars().count(), 100);
    }

    #[test]
    fn a_summary_never_ends_in_half_a_key() {
        let key = format!("sk-ant-{}", "api03-AbCdEf0123456789".repeat(3));
        // Where the summary stops reading falls inside the key.
        let text = format!("{}{key}", "a\n".to_string() + &" ".repeat(440));
        let s = Redactor::new(true).summary(&text, 100);
        assert_eq!(s, "a");
        let address = "postgres://jane:hunter!abcdef@example.com";
        let text = format!("a\n{}{address}", " ".repeat(440));
        assert_eq!(Redactor::new(true).summary(&text, 100), "a");
    }

    #[test]
    fn keeps_normal_text() {
        for text in [
            "Use pnpm, never npm.",
            "550e8400-e29b-41d4-a716-446655440000",
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
            "the sk- prefix",
            "AKIA alone",
            "tokens: 150000",
            "max_tokens: 4096",
            "bearer tokens are short",
            "basic configuration",
            "git@github.com:smitkohale/grace.git",
            "react@18.2.0",
        ] {
            assert_eq!(r(text), text, "changed: {text}");
        }
    }

    #[test]
    fn is_idempotent() {
        let once = r("password=hunter2 sk-ant-api03-AbCdEf0123456789_xyzXYZ-0123456789 a@b.io");
        assert_eq!(r(&once), once);
    }

    #[test]
    fn unchanged_text_is_borrowed() {
        let redactor = Redactor::new(true);
        assert!(matches!(redactor.redact("plain words"), Cow::Borrowed(_)));
    }

    #[test]
    fn truncates_on_char_boundaries() {
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("hello world", 6), "hello…");
        assert_eq!(truncate_chars("héllo wörld", 3), "hé…");
        assert_eq!(truncate_chars("abc", 0), "");
    }

    #[test]
    fn summary_is_one_redacted_line() {
        let s = Redactor::new(true).summary("line one\n  line two with password=hunter2", 30);
        assert_eq!(s, "line one line two with passwo…");
        let s = Redactor::new(true).summary("pw password=hunter2", 40);
        assert_eq!(s, "pw password=[redacted:password]");
    }
}
