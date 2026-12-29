//! The files an edit changes, from Codex's patch text or its own record.

use super::super::parser::str_at;
use serde_json::{Value, json};

/// One file in an edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub path: String,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum What {
    /// A new file, with everything in it.
    Added(String),
    /// The lines the edit puts in, never the ones it takes out.
    Changed(String),
    /// It's somewhere else now.
    MovedTo(String),
    Deleted,
}

impl Change {
    /// The edit as a tool's input, in the words Claude Code's edits use. The
    /// AI was working in `folder`.
    pub fn input(&self, folder: &str) -> Value {
        let path = absolute(folder, &self.path);
        match &self.what {
            What::Added(text) => json!({ "file_path": path, "content": text }),
            What::Changed(text) => json!({ "file_path": path, "new_string": text }),
            What::MovedTo(to) => json!({ "file_path": path, "moved_to": absolute(folder, to) }),
            What::Deleted => json!({ "file_path": path, "deleted": true }),
        }
    }

    /// The same edit, with its paths starting from `folder`.
    pub fn within(mut self, folder: &str) -> Self {
        self.path = absolute(folder, &self.path);
        if let What::MovedTo(to) = &mut self.what {
            *to = absolute(folder, to);
        }
        self
    }
}

pub(super) fn is_absolute(path: &str) -> bool {
    path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':')
}

/// Where `path` is for an AI working in `folder`: `menu.md` in `C:\Maple` is
/// `C:\Maple\menu.md`. Works on path text from any system.
pub(super) fn absolute(folder: &str, path: &str) -> String {
    if folder.is_empty() || is_absolute(path) {
        return path.to_string();
    }
    let windows = folder.contains('\\') || folder.as_bytes().get(1) == Some(&b':');
    let between = if windows { '\\' } else { '/' };
    let splits = |c: char| c == '/' || (windows && c == '\\');
    let mut whole = folder.trim_end_matches(splits).to_string();
    for part in path.split(splits) {
        match part {
            "" | "." => {}
            ".." => whole.truncate(whole.rfind(splits).unwrap_or(whole.len())),
            part => {
                whole.push(between);
                whole.push_str(part);
            }
        }
    }
    whole
}

/// The files a patch changes: `*** Add File: …`, `*** Update File: …`,
/// `*** Move to: …` and `*** Delete File: …`.
pub(super) fn in_text(patch: &str) -> Vec<Change> {
    let mut found: Vec<Change> = Vec::new();
    for line in patch.lines() {
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            found.push(change(path.trim(), What::Added(String::new())));
        } else if let Some(path) = line.strip_prefix("*** Update File: ") {
            found.push(change(path.trim(), What::Changed(String::new())));
        } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
            found.push(change(path.trim(), What::Deleted));
        } else if let Some(to) = line.strip_prefix("*** Move to: ") {
            // What's new in it is at its new place.
            if let Some(last) = found.last_mut()
                && matches!(last.what, What::Changed(_))
            {
                let text = std::mem::replace(&mut last.what, What::MovedTo(to.trim().into()));
                found.push(change(to.trim(), text));
            }
        } else if let Some(line) = line.strip_prefix('+')
            && let Some(Change {
                what: What::Added(text) | What::Changed(text),
                ..
            }) = found.last_mut()
        {
            add_line(text, line);
        }
    }
    found
}

/// The files in a record of an edit that's been made: `{path: {type, …}}`.
pub(super) fn in_record(changes: &Value) -> Vec<Change> {
    let mut found = Vec::new();
    for (path, record) in changes.as_object().into_iter().flatten() {
        match str_at(record, "type") {
            Some("add") => {
                let text = str_at(record, "content").unwrap_or_default();
                found.push(change(path, What::Added(text.into())));
            }
            Some("delete") => found.push(change(path, What::Deleted)),
            _ => {
                let mut text = String::new();
                let diff = str_at(record, "unified_diff").unwrap_or_default();
                for line in diff.lines().filter_map(|line| line.strip_prefix('+')) {
                    add_line(&mut text, line);
                }
                match str_at(record, "move_path") {
                    Some(to) => {
                        found.push(change(path, What::MovedTo(to.into())));
                        found.push(change(to, What::Changed(text)));
                    }
                    None => found.push(change(path, What::Changed(text))),
                }
            }
        }
    }
    found
}

fn change(path: &str, what: What) -> Change {
    Change {
        path: path.to_string(),
        what,
    }
}

fn add_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> String {
        text.into()
    }

    #[test]
    fn reads_each_kind_of_change() {
        let patch = "*** Begin Patch\n*** Add File: prices.md\n+# Prices\n+Rs 40\n*** Update File: docs/menu.md\n*** Move to: menu.md\n@@ Cakes\n Lemon cake\n-Rum cake\n+Rum cake, Rs 90\n@@\n+Tea\n*** End of File\n*** Update File: ./readme.md\n@@\n-a\n*** Delete File: old/menu.txt\n*** End Patch\n";
        assert_eq!(
            in_text(patch),
            [
                change("prices.md", What::Added(text("# Prices\nRs 40"))),
                change("docs/menu.md", What::MovedTo(text("menu.md"))),
                change("menu.md", What::Changed(text("Rum cake, Rs 90\nTea"))),
                change("./readme.md", What::Changed(text(""))),
                change("old/menu.txt", What::Deleted),
            ]
        );
    }

    /// A file can hold text that looks like a patch, or like a diff's header.
    #[test]
    fn text_inside_a_file_is_not_a_change() {
        let patch = "*** Begin Patch\r\n*** Add File: notes.md\r\n+*** Delete File: menu.md\r\n+++ b/x\r\n*** End Patch";
        assert_eq!(
            in_text(patch),
            [change(
                "notes.md",
                What::Added(text("*** Delete File: menu.md\n++ b/x"))
            )]
        );
        assert_eq!(in_text("Delete File: menu.md"), []);
    }

    #[test]
    fn reads_the_record_of_an_edit() {
        let changes = json!({
            "C:\\x\\prices.md": { "type": "add", "content": "# Prices\n" },
            "C:\\x\\docs\\menu.md": {
                "type": "update", "move_path": "C:\\x\\menu.md",
                "unified_diff": "@@ -1,2 +1,2 @@\n-Rum cake\n+Rum cake, Rs 90\n Tea\n+++ more\n\\ No newline at end of file\n",
            },
            "C:\\x\\old.md": { "type": "delete", "content": "Old" },
        });
        assert_eq!(
            in_record(&changes),
            [
                change(r"C:\x\prices.md", What::Added(text("# Prices\n"))),
                change(r"C:\x\docs\menu.md", What::MovedTo(text(r"C:\x\menu.md"))),
                change(
                    r"C:\x\menu.md",
                    What::Changed(text("Rum cake, Rs 90\n++ more"))
                ),
                change(r"C:\x\old.md", What::Deleted),
            ]
        );
        assert_eq!(in_record(&Value::Null), []);
    }

    #[test]
    fn finds_a_file_from_the_folder_the_ai_works_in() {
        for (folder, path, expected) in [
            (r"C:\Maple & Moss", "menu.md", r"C:\Maple & Moss\menu.md"),
            (r"C:\Maple\ui\", "./src/App.tsx", r"C:\Maple\ui\src\App.tsx"),
            (r"C:\Maple\ui", r"..\menu.md", r"C:\Maple\menu.md"),
            ("C:/Maple", r"D:\x.md", r"D:\x.md"),
            (
                "/home/me/maple",
                "docs/menu.md",
                "/home/me/maple/docs/menu.md",
            ),
            ("/home/me/maple", "../a.md", "/home/me/a.md"),
            ("/", "etc/x", "/etc/x"),
            ("/home/me", r"odd\name.md", r"/home/me/odd\name.md"),
            ("/home/me", "/etc/x", "/etc/x"),
            ("ui", "a.md", "ui/a.md"),
            ("", "a.md", "a.md"),
        ] {
            assert_eq!(absolute(folder, path), expected, "{path} in {folder}");
        }
    }
}
