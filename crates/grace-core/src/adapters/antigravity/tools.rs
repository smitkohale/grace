//! Antigravity's tool calls in the words that Grace's checks know: a command,
//! or a change to a file. Two sets of names are in use for edits. The report
//! has their paths; the names for the text they write are Grace's best guess,
//! and an edit without any of them is counted as unknown.

use super::super::parser::str_at;
use serde_json::{Value, json};
use std::borrow::Cow;

pub(crate) const RUN_COMMAND: &str = "run_command";
pub(super) const UPDATE_STEPS: &str = "update_steps";
/// The calls that change a file, for a hook to ask about.
pub(crate) const EDITS: [&str; 5] = [
    "write_to_file",
    "replace_file_content",
    "multi_replace_file_content",
    "write_file",
    "edit_file",
];
const FILE_KEYS: [&str; 4] = ["TargetFile", "AbsolutePath", "Path", "FilePath"];
/// New text. What an edit replaces has other names, such as `TargetContent`.
const TEXT_KEYS: [&str; 8] = [
    "CodeContent",
    "ReplacementContent",
    "Content",
    "NewContent",
    "NewText",
    "NewString",
    "FileContent",
    "Text",
];

/// A call as Grace's checks look at it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Known<'c> {
    pub tool: Cow<'c, str>,
    pub input: Value,
    /// An edit whose text Grace couldn't find.
    pub unclear: bool,
}

impl Known<'_> {
    /// The file it changes.
    pub fn edits(&self) -> Option<&str> {
        matches!(&*self.tool, "Write" | "Edit" | "MultiEdit")
            .then(|| str_at(&self.input, "file_path"))
            .flatten()
    }
}

/// The value under one of these names, however they're written: `TargetFile`,
/// `targetFile` or `target_file`.
fn under<'a>(args: &'a Value, names: &[&str]) -> Option<&'a Value> {
    let plain = |name: &str| name.replace('_', "").to_lowercase();
    let args = args.as_object()?;
    names.iter().find_map(|name| {
        let name = plain(name);
        args.iter()
            .find(|(key, _)| plain(key) == name)
            .map(|(_, value)| value)
    })
}

fn text_under<'a>(args: &'a Value, names: &[&str]) -> Option<&'a str> {
    under(args, names)?.as_str()
}

/// `folder` is the project's: Antigravity doesn't say which shell it runs, so
/// a folder on a drive means PowerShell, as it does for Codex. Without one,
/// it's this computer's own.
pub(crate) fn known<'c>(tool: &'c str, args: &Value, folder: Option<&str>) -> Known<'c> {
    let as_it_is = |input| Known {
        tool: tool.into(),
        input,
        unclear: false,
    };
    if tool == RUN_COMMAND {
        let windows = folder.map_or(cfg!(windows), |folder| {
            folder.as_bytes().get(1) == Some(&b':')
        });
        let command = text_under(args, &["CommandLine", "Command"]);
        return Known {
            tool: if windows { "PowerShell" } else { "Bash" }.into(),
            input: json!({ "command": command.unwrap_or_default() }),
            unclear: command.is_none(),
        };
    }
    if !EDITS.contains(&tool) {
        return as_it_is(args.clone());
    }
    let Some(file) = text_under(args, &FILE_KEYS) else {
        return Known {
            unclear: true,
            ..as_it_is(args.clone())
        };
    };
    let chunks = under(args, &["ReplacementChunks", "Edits"]);
    let chunks: Vec<&str> = match chunks {
        // Written as text in some calls.
        Some(Value::String(_)) | None => Vec::new(),
        Some(chunks) => {
            let chunks = chunks.as_array().into_iter().flatten();
            chunks
                .filter_map(|one| text_under(one, &TEXT_KEYS))
                .collect()
        }
    };
    let text = text_under(args, &TEXT_KEYS);
    let (name, input) = match (tool, chunks.as_slice()) {
        ("write_to_file" | "write_file", _) => {
            ("Write", json!({ "file_path": file, "content": text }))
        }
        (_, []) => ("Edit", json!({ "file_path": file, "new_string": text })),
        (_, chunks) => {
            let edits = chunks.iter().map(|text| json!({ "new_string": text }));
            let edits = edits.collect::<Vec<_>>();
            ("MultiEdit", json!({ "file_path": file, "edits": edits }))
        }
    };
    Known {
        tool: name.into(),
        input,
        unclear: text.is_none() && chunks.is_empty(),
    }
}

/// The task list that a call sets, in the words Grace's reader knows.
pub(super) fn plan(args: &Value) -> Option<Vec<Value>> {
    let steps = match under(args, &["steps"])? {
        // Arguments can hold their lists as text.
        Value::String(text) => Cow::Owned(serde_json::from_str(text).ok()?),
        steps => Cow::Borrowed(steps),
    };
    let item = |step: &Value| {
        if let Some(text) = step.as_str() {
            return json!({ "content": text, "status": "pending" });
        }
        let words = [
            "content",
            "text",
            "title",
            "step",
            "name",
            "task",
            "description",
        ];
        let mut item = json!({});
        if let Some(text) = text_under(step, &words) {
            item["content"] = text.into();
        }
        if let Some(status) = text_under(step, &["status", "state"]) {
            item["status"] = plain_status(status).into();
        }
        item
    };
    Some(steps.as_array()?.iter().map(item).collect())
}

/// `STATUS_DONE` and its like, as the other tools say it.
fn plain_status(status: &str) -> String {
    let status = status.to_lowercase();
    let short = status.rsplit("status_").next().unwrap_or(&status);
    match short {
        "done" | "complete" | "completed" | "finished" => "completed",
        "in_progress" | "inprogress" | "active" | "running" | "current" => "in_progress",
        "pending" | "todo" | "not_started" | "open" => "pending",
        other => other,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_however_theyre_written() {
        for key in ["CommandLine", "commandLine", "command_line"] {
            let call = known(RUN_COMMAND, &json!({ key: "npm test" }), Some("/home/test"));
            assert_eq!((&*call.tool, call.unclear), ("Bash", false));
            assert_eq!(call.input, json!({ "command": "npm test" }));
        }
        assert!(known(RUN_COMMAND, &Value::Null, None).unclear);
    }

    #[test]
    fn several_changes_to_one_file_stay_together() {
        let args = json!({ "TargetFile": "a.md", "ReplacementChunks": [
            { "TargetContent": "old", "ReplacementContent": "one" },
            { "TargetContent": "old", "ReplacementContent": "two" },
        ] });
        let call = known("multi_replace_file_content", &args, None);
        assert_eq!(call.edits(), Some("a.md"));
        assert_eq!(call.input["edits"][1]["new_string"], "two");
        assert!(!call.input.to_string().contains("old"));
    }
}
