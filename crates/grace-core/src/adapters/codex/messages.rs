//! What a line of a Codex session says in words: the person's prompts, and
//! the rules Codex gives its model. Everything here takes a line's `payload`.

use super::super::parser::str_at;
use super::calls::output_text;
use serde_json::Value;

/// The editor puts what's open in front of the person's words, and then this.
const REQUEST: &str = "## My request for Codex:";
const REPLACED: &str =
    "These AGENTS.md instructions replace all previously provided AGENTS.md instructions.";
const REMOVED: &str = "The previously provided AGENTS.md instructions no longer apply.";

/// Something asked of the AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prompt {
    /// Empty when it's only a picture.
    pub words: String,
    /// The person wrote it. Another chat or a schedule can ask things too.
    pub typed: bool,
}

/// The project's rules (AGENTS.md) as Codex gave them to its model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rules<'t> {
    pub folder: Option<&'t str>,
    pub text: &'t str,
    /// They stopped applying here.
    pub removed: bool,
}

pub(crate) fn prompt_in(payload: &Value) -> Option<Prompt> {
    let (text, typed) = match str_at(payload, "type")? {
        // Older versions also write down what they add in the person's name.
        "user_message" if matches!(str_at(payload, "kind"), None | Some("plain")) => {
            (str_at(payload, "message")?.to_string(), true)
        }
        "item_completed" => {
            let item = &payload["item"];
            match (str_at(item, "type")?, str_at(item, "kind")) {
                ("UserMessage", _) => (output_text(&item["content"]), true),
                ("FunctionCallOutput", Some("delegation" | "automation")) => {
                    (output_text(&item["output"]), false)
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    let words = match text.contains(REQUEST) {
        true => words(&text).to_string(),
        false => text,
    };
    Some(Prompt { words, typed })
}

/// The person's own words in a message.
pub(crate) fn words(text: &str) -> &str {
    text.split_once(REQUEST)
        .map_or(text, |(_, words)| words.trim())
}

/// Whether the person wrote this part of a message in their name. Versions
/// before 0.174 don't say, but put what they add between tags of their own,
/// such as `<environment_context>`.
pub(crate) fn is_typed(kind: Option<&str>, text: &str) -> bool {
    if let Some(kind) = kind {
        return kind == "user.text";
    }
    let text = text.trim();
    let Some(rest) = text.strip_prefix('<') else {
        return true;
    };
    let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
    let tag = &rest[..end.unwrap_or(rest.len())];
    let own = tag.contains('_') || tag == "skill";
    !(own && text.ends_with(&format!("</{tag}>")))
}

/// A message's parts, each with what Codex says it is (from 0.174 on).
pub(crate) fn parts(message: &Value) -> impl Iterator<Item = (Option<&str>, &str)> {
    let kinds = &message["internal_chat_message_metadata_passthrough"]["content_item_kinds"];
    let parts = message["content"].as_array().into_iter().flatten();
    parts.enumerate().filter_map(move |(index, part)| {
        let kind = kinds[index].as_str();
        Some((kind, str_at(part, "text")?))
    })
}

/// Each time a line gives the model its rules, in order: in a message, or in
/// what's left of the chat after Codex made room.
pub(crate) fn rules_in(payload: &Value) -> Vec<Rules<'_>> {
    let history = payload["replacement_history"].as_array();
    let messages = match history {
        Some(messages) => messages.as_slice(),
        None => std::slice::from_ref(payload),
    };
    let from_codex = messages
        .iter()
        .filter(|message| matches!(str_at(message, "role"), Some("user" | "developer")));
    from_codex
        .flat_map(parts)
        .filter_map(|(kind, text)| rules(kind, text))
        .collect()
}

/// The rules in one part of a message, if that's what it is.
pub(crate) fn rules<'t>(kind: Option<&str>, text: &'t str) -> Option<Rules<'t>> {
    if !matches!(kind, None | Some("agents_md.instructions")) {
        return None;
    }
    let text = text.trim();
    // How the oldest versions wrap them.
    if let Some(inside) = between(text, "<user_instructions>", "</user_instructions>") {
        return Some(Rules {
            folder: None,
            text: inside.trim_matches('\n'),
            removed: false,
        });
    }
    let rest = text.strip_prefix("# AGENTS.md instructions")?;
    let (title, _) = rest.split_once('\n')?;
    let inside = between(rest, "<INSTRUCTIONS>\n", "</INSTRUCTIONS>")?;
    let text = inside.strip_suffix('\n').unwrap_or(inside);
    let removed = text.trim() == REMOVED;
    let text = match text.strip_prefix(REPLACED) {
        Some(rest) => rest.strip_prefix("\n\n").unwrap_or(rest),
        None if removed => "",
        None => text,
    };
    Some(Rules {
        folder: title.strip_prefix(" for ").map(str::trim),
        text,
        removed,
    })
}

/// What's between `open` and the last `close`.
fn between<'t>(text: &'t str, open: &str, close: &str) -> Option<&'t str> {
    let start = text.find(open)? + open.len();
    let end = text.rfind(close)?;
    text.get(start..end)
}

/// The shell the AI's commands run in, from the facts Codex tells its model
/// about the computer.
pub(crate) fn shell_in(text: &str) -> Option<&str> {
    let text = text.trim_start();
    text.strip_prefix("<environment_context>")?;
    between(text, "<shell>", "</shell>").map(str::trim)
}
