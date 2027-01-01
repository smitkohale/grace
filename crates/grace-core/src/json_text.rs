//! Changing one entry in a JSON file and leaving every other byte as it is:
//! other programs' settings can be laid out in any way, and hold what Grace
//! has no business with.

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::PrettyFormatter;
use std::ops::Range;

/// An object in the text. Its braces are at the range's ends.
struct Object {
    range: Range<usize>,
    members: Vec<Member>,
}

struct Member {
    key: String,
    /// From its key to the end of its value.
    range: Range<usize>,
    value: usize,
}

/// `text`, which has to be a valid JSON object, with `value` as the member
/// `name` of the object at `path`. Objects that aren't there are added. `None`
/// when something on the way isn't an object.
pub(crate) fn put(text: &str, path: &[&str], name: &str, value: &Value) -> Option<String> {
    let mut object = object_at(text, start(text))?;
    let mut depth = 0;
    for (n, step) in path.iter().enumerate() {
        let Some(member) = member(&object, step) else {
            let mut wrapped = serde_json::json!({ name: value });
            for outer in path[n + 1..].iter().rev() {
                wrapped = serde_json::json!({ *outer: wrapped });
            }
            return insert(text, &object, depth, step, &wrapped);
        };
        object = object_at(text, member.value)?;
        depth += 1;
    }
    match member(&object, name) {
        Some(there) => {
            let value = written(text, value, &base_indent(text, there.range.start))?;
            Some(spliced(text, there.value..there.range.end, &value))
        }
        None => insert(text, &object, depth, name, value),
    }
}

/// `text` without the member `name` of the object at `path`. `None` when it
/// isn't there.
pub(crate) fn take(text: &str, path: &[&str], name: &str) -> Option<String> {
    let mut object = object_at(text, start(text))?;
    for step in path {
        object = object_at(text, member(&object, step)?.value)?;
    }
    let at = object.members.iter().rposition(|one| one.key == name)?;
    let members = &object.members;
    let gone = match (at.checked_sub(1), members.get(at + 1)) {
        (Some(before), _) => members[before].range.end..members[at].range.end,
        (None, Some(after)) => members[at].range.start..after.range.start,
        (None, None) => object.range.start + 1..object.range.end - 1,
    };
    Some(spliced(text, gone, ""))
}

fn start(text: &str) -> usize {
    text.find('{').unwrap_or(text.len())
}

fn member<'o>(object: &'o Object, name: &str) -> Option<&'o Member> {
    // Of two by one name, readers take the last.
    object.members.iter().rfind(|one| one.key == name)
}

fn spliced(text: &str, range: Range<usize>, new: &str) -> String {
    format!("{}{new}{}", &text[..range.start], &text[range.end..])
}

fn insert(text: &str, object: &Object, depth: usize, name: &str, value: &Value) -> Option<String> {
    let key = serde_json::to_string(name).ok()?;
    if let Some(last) = object.members.last() {
        // Like the one before it: on a line of its own, or not.
        let before = &text[object.range.start..last.range.start];
        let space = &before[before.trim_end_matches(char::is_whitespace).len()..];
        let value = written(text, value, &base_indent(text, last.range.start))?;
        let new = format!(",{space}{key}: {value}");
        return Some(spliced(text, last.range.end..last.range.end, &new));
    }
    let inside = object.range.start + 1..object.range.end - 1;
    if is_one_line(text) {
        let value = written(text, value, "")?;
        return Some(spliced(text, inside, &format!("{key}: {value}")));
    }
    let (unit, newline) = (unit(text), newline(text));
    let outer = unit.repeat(depth);
    let inner = format!("{outer}{unit}");
    let value = written(text, value, &inner)?;
    let new = format!("{newline}{inner}{key}: {value}{newline}{outer}");
    Some(spliced(text, inside, &new))
}

fn is_one_line(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}').trim();
    !text.contains('\n') && text != "{}"
}

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// One level of indent, as the text has it.
fn unit(text: &str) -> &str {
    let spaces = text.lines().skip(1).filter(|line| !line.trim().is_empty());
    spaces
        .map(|line| &line[..line.len() - line.trim_start().len()])
        .find(|space| !space.is_empty())
        .unwrap_or("  ")
}

/// The spaces that start the line `at` is on.
fn base_indent(text: &str, at: usize) -> String {
    let line = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let line = &text[line..at];
    line[..line.len() - line.trim_start().len()].to_string()
}

fn written(text: &str, value: &Value, base: &str) -> Option<String> {
    if is_one_line(text) {
        return serde_json::to_string(value).ok();
    }
    let mut out = Vec::new();
    let formatter = PrettyFormatter::with_indent(unit(text).as_bytes());
    let mut writer = serde_json::Serializer::with_formatter(&mut out, formatter);
    value.serialize(&mut writer).ok()?;
    let out = String::from_utf8(out).ok()?;
    Some(out.replace('\n', &format!("{}{base}", newline(text))))
}

/// The object whose `{` is at `start`.
fn object_at(text: &str, start: usize) -> Option<Object> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'{') {
        return None;
    }
    let mut members = Vec::new();
    let mut at = past_space(bytes, start + 1);
    while bytes.get(at)? != &b'}' {
        if bytes[at] == b',' {
            at = past_space(bytes, at + 1);
        }
        let key_end = past_value(bytes, at)?;
        let key = serde_json::from_str(text.get(at..key_end)?).ok()?;
        let colon = past_space(bytes, key_end);
        let value = past_space(bytes, (bytes.get(colon)? == &b':').then_some(colon + 1)?);
        let end = past_value(bytes, value)?;
        members.push(Member {
            key,
            range: at..end,
            value,
        });
        at = past_space(bytes, end);
    }
    Some(Object {
        range: start..at + 1,
        members,
    })
}

fn past_space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Just past the value that starts at `at`.
fn past_value(bytes: &[u8], mut at: usize) -> Option<usize> {
    let mut depth = 0usize;
    loop {
        match bytes.get(at)? {
            b'"' => {
                at += 1;
                while bytes.get(at)? != &b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'{' | b'[' => {
                depth += 1;
                at += 1;
                continue;
            }
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                at += 1;
            }
            byte if depth > 0 && (byte.is_ascii_whitespace() || b",:".contains(byte)) => {
                at += 1;
                continue;
            }
            _ => {
                let ends = |byte: &u8| byte.is_ascii_whitespace() || b",:}]".contains(byte);
                while bytes.get(at).is_some_and(|byte| !ends(byte)) {
                    at += 1;
                }
            }
        }
        if depth == 0 {
            return Some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What's put in can be read, nothing else moved, and taking it out gives
    /// the same bytes again.
    #[test]
    fn only_its_own_entry_changes() {
        let entry = json!({ "command": "grace", "args": ["mcp"] });
        for text in [
            r#"{"mcpServers":{"a":{"env":{"KEY":"}\"{"},"n":1.50}}}"#,
            "{\n  \"mcpServers\": {\n    \"a\": { \"args\": [\"x\", \"y\"] },\n    \"b\": {}\n  },\n  \"other\": [1,2]\n}\n",
            "{\r\n\t\"mcpServers\": {\r\n\t\t\"a\": { \"k\" : true }\r\n\t}\r\n}",
            "\u{feff}{ \"x\": null, \"mcpServers\": { \"é\": [[]] } }",
            "{\"mcpServers\": {}}",
        ] {
            let with = put(text, &["mcpServers"], "grace", &entry).unwrap();
            let plain = with.trim_start_matches('\u{feff}');
            let read: Value = serde_json::from_str(plain).unwrap();
            assert_eq!(read["mcpServers"]["grace"], entry, "{with}");
            assert_eq!(take(&with, &["mcpServers"], "grace").unwrap(), text);
            // Again, it changes in its place.
            let other = put(&with, &["mcpServers"], "grace", &json!(1)).unwrap();
            assert_eq!(take(&other, &["mcpServers"], "grace").unwrap(), text);
        }
    }

    #[test]
    fn writes_in_the_files_own_style() {
        let text = "{\n  \"a\": {}\n}\n";
        let with = put(text, &["s"], "grace", &json!({ "x": [1] })).unwrap();
        let wanted = "{\n  \"a\": {},\n  \"s\": {\n    \"grace\": {\n      \"x\": [\n        1\n      ]\n    }\n  }\n}\n";
        assert_eq!(with, wanted);
        let new = put("{}\n", &[], "grace", &json!({ "x": 1 })).unwrap();
        assert_eq!(new, "{\n  \"grace\": {\n    \"x\": 1\n  }\n}\n");
    }

    #[test]
    fn takes_out_the_first_the_middle_and_the_only_one() {
        let text = r#"{ "a": 1, "b": "x,}", "c": [3] }"#;
        assert_eq!(take(text, &[], "a").unwrap(), r#"{ "b": "x,}", "c": [3] }"#);
        assert_eq!(take(text, &[], "b").unwrap(), r#"{ "a": 1, "c": [3] }"#);
        assert_eq!(take(r#"{ "a": 1 }"#, &[], "a").unwrap(), "{}");
        assert_eq!(take(text, &[], "d"), None);
        assert_eq!(take(text, &["a"], "d"), None, "not an object");
        assert_eq!(put(text, &["a"], "d", &json!(1)), None);
    }

    #[test]
    fn never_panics_on_what_isnt_json() {
        let text = r#"{"a":{"b":[1,"\"é"],"c":{}}}"#;
        for (end, _) in text.char_indices() {
            put(&text[..end], &["a"], "x", &json!(1));
            take(&text[..end], &["a"], "b");
            take(&text[end..], &["a"], "b");
        }
    }
}
