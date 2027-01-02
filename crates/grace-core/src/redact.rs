//! Redaction: removes secrets and personal data before anything is stored or
//! shown (spec §12, R8). Replacements read `[redacted:<kind>]`.

use regex::{Captures, Regex, RegexSet};
use std::borrow::Cow;
use std::sync::LazyLock;

const API_KEY: &str = "[redacted:api-key]";
const TOKEN: &str = "[redacted:token]";

/// One pattern plus a check that decides whether a match is really a secret
/// (`None` keeps the original text).
struct Rule {
    re: Regex,
    /// What the text has to contain for a match, when that's quicker to look
    /// for. Otherwise empty, and [`ANY_RULE`] looks for the whole pattern.
    needs: &'static [&'static str],
    replace: Replace,
}

/// What takes a match's place. `None` keeps it, and looks on inside it.
#[derive(Clone, Copy)]
enum Replace {
    Match(fn(&Captures) -> Option<String>),
    /// Given the text after the match too. Also says how much of that goes.
    Longer(fn(&Captures, &str) -> Option<(String, usize)>),
}

fn rule(pattern: &str, replace: fn(&Captures) -> Option<String>) -> Rule {
    rule_for(&[], pattern, Replace::Match(replace))
}

/// A rule for texts that contain one of `needs`, or for any without them.
fn rule_for(needs: &'static [&'static str], pattern: &str, replace: Replace) -> Rule {
    Rule {
        re: Regex::new(pattern).expect("redaction pattern is valid"),
        needs,
        replace,
    }
}

fn has_digit_and_letter(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit()) && text.chars().any(|c| c.is_ascii_alphabetic())
}

/// The names of secrets, as part of a longer name or not.
const SECRET: &str = r"(?:passwd|password|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|auth)";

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

/// `name = value` and `"name": "value"` pairs whose name suggests a secret.
fn assignment(c: &Captures, after: &str) -> Option<(String, usize)> {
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
    if about.iter().any(|end| name.ends_with(end)) || !is_given(value(c, 4).1) {
        return None;
    }
    hide(c, 4, &name, after, rest_of_word)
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

/// What to put in place of `value`, if the two look like a secret.
fn kind(name: &str, value: &str) -> Option<&'static str> {
    if value.starts_with("[redacted") {
        return None;
    }
    let lower = value.to_ascii_lowercase();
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
            | "yes"
            | "no"
    ) {
        return None;
    }
    if is_password(name) {
        return (value.chars().count() >= 3).then_some("[redacted:password]");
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
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        // PEM private keys, complete or cut off.
        rule(
            r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
            |_| Some("[redacted:private-key]".into()),
        ),
        rule(
            r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            |_| Some("[redacted:jwt]".into()),
        ),
        rule(r"\bsk-ant-[A-Za-z0-9_-]{20,}", |_| Some(API_KEY.into())),
        rule(r"\bsk-[A-Za-z0-9_-]{32,}", |c| {
            has_digit_and_letter(&c[0][3..]).then(|| API_KEY.into())
        }),
        rule(
            r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})",
            |_| Some(TOKEN.into()),
        ),
        rule(r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b", |_| Some(API_KEY.into())),
        rule(r"\bAIza[0-9A-Za-z_-]{35}", |_| Some(API_KEY.into())),
        rule(r"\bxox[abprs]-[A-Za-z0-9-]{10,}", |_| Some(TOKEN.into())),
        rule(r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}", |_| {
            Some(API_KEY.into())
        }),
        // Groq, Hugging Face, xAI, Perplexity, Replicate and Tavily.
        rule(
            r"\b(?:gsk_|hf_|xai-|pplx-|r8_|tvly-)[A-Za-z0-9_-]{24,}",
            |c| has_digit_and_letter(&c[0][5..]).then(|| API_KEY.into()),
        ),
        // GitLab, npm, PyPI, SendGrid, DigitalOcean and Shopify.
        rule(
            r"\b(?:gl(?:pat|ptt|rt|dt|cbt|soat)-[A-Za-z0-9_.-]{20,}|npm_[A-Za-z0-9]{36}|pypi-[A-Za-z0-9_-]{50,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|do[opr]_v1_[a-f0-9]{64}|shp(?:at|ca|pa|ss)_[a-fA-F0-9]{32})",
            |_| Some(TOKEN.into()),
        ),
        rule(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]{16,}", |c| {
            Some(format!("{} {TOKEN}", &c[1]))
        }),
        rule(r"(?i)\b(basic)\s+([A-Za-z0-9+/]{12,}={0,2})", |c| {
            let value = &c[2];
            (has_digit_and_letter(value) || value.contains(['+', '/', '=']))
                .then(|| format!("{} [redacted:credentials]", &c[1]))
        }),
        rule_for(
            &["://"],
            r"\b([a-zA-Z][a-zA-Z0-9+.-]*://)([^\s:/@]*):",
            Replace::Longer(address),
        ),
        rule_for(
            &[],
            &format!(
                r#"(?i)\b([A-Za-z0-9_.-]*{SECRET}[A-Za-z0-9_.-]*)(\\*["']?\s*[:=]\s*){VALUE}"#
            ),
            Replace::Longer(assignment),
        ),
        // Cookies, as a request or a command has them. After the pairs above,
        // whose values can go on further.
        rule_for(
            &["ookie", "OOKIE", "-b"],
            r#"(?i)((?:\b(?:set-)?cookie\\*["']?(?:\s*:\s*|\s+|=)|\s-b\s+)\\*["']?)([^\s"'\\=:{(]+=[^\r\n"'\\]+)"#,
            Replace::Match(|c| Some(format!("{}[redacted:credentials]", &c[1]))),
        ),
        rule_for(
            &[" -", "--", "\n-", "\t-", "'-", "\"-"],
            &format!(
                r#"(?i)((?:^|[\s"'`(\[,])--?)([\w-]*{SECRET}[\w-]*)(\s+|\\*["']\s*,\s*){VALUE}"#
            ),
            Replace::Longer(argument),
        ),
        rule_for(
            &["setx", "SETX", "Setx", "set -"],
            &format!(r"(?i)\b(setx(?:\.exe)?\s+|set\s+-\w+\s+)(\w*{SECRET}\w*)(\s+){VALUE}"),
            Replace::Longer(argument),
        ),
        // `curl -u name:password`.
        rule_for(
            &["curl"],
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
        // `mysql -ppassword`, `sshpass -p password` and `docker login -p password`.
        rule_for(
            &["mysql", "mariadb", "sshpass", "login"],
            &format!(
                r#"\b((?:mysql|mysqldump|mysqladmin|mariadb|mariadb-dump)\b(?:[^\r\n;|&]|\\\r?\n)*?\s-p|(?:sshpass|(?:docker|podman|helm)\b[^\r\n;|&]*?\slogin\b(?:[^\r\n;|&]|\\\r?\n)*?)(?:\s+|\\*["']\s*,\s*\\*["'])-p(?:\\*["']\s*,\s*|\s*)){VALUE}"#
            ),
            Replace::Longer(short_argument),
        ),
        // `<password>…</password>`.
        rule_for(
            &["</"],
            &format!(r"(?i)(<([\w:.-]*{SECRET}[\w.-]*)(?:\s[^<>]*)?>)([^<\r\n]+)(</)"),
            Replace::Match(|c| {
                let kind = kind(&c[2], c[3].trim())?;
                Some(format!("{}{kind}{}", &c[1], &c[4]))
            }),
        ),
    ]
});

/// Fast path: one pass to see whether any rule could match at all.
static ANY_RULE: LazyLock<RegexSet> = LazyLock::new(|| {
    // One with needs of its own never matches here.
    let pattern = |rule: &'static Rule| match rule.needs {
        [] => rule.re.as_str(),
        _ => r"[^\s\S]",
    };
    RegexSet::new(RULES.iter().map(pattern)).expect("redaction patterns are valid")
});

static EMAIL: LazyLock<Rule> = LazyLock::new(|| {
    rule(
        r"\b([A-Za-z0-9._%+-]+)@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b",
        // `git@host:org/repo` is an SSH address, not a person.
        |c| (&c[1] != "git").then(|| "[redacted:email]".into()),
    )
});

/// Applies `rule` to `text`, keeping it borrowed when nothing changes.
fn apply<'a>(rule: &Rule, text: Cow<'a, str>) -> Cow<'a, str> {
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    while let Some(c) = rule.re.captures_at(&text, at) {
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
        let mut out = Cow::Borrowed(text);
        let hits = ANY_RULE.matches(text);
        for (index, rule) in RULES.iter().enumerate() {
            let needed = rule.needs.iter().any(|one| text.contains(one));
            if needed || hits.matched(index) {
                out = apply(rule, out);
            }
        }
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
