//! Made-up Antigravity chats, written from the tables and field numbers in
//! `docs/plans/m9-antigravity-format.md`.

#![allow(dead_code)]

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

pub const TABLES: &str = r#"
CREATE TABLE trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
CREATE TABLE trajectory_metadata_blob (id text DEFAULT "main" PRIMARY KEY, data blob);
CREATE TABLE steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0,
  has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob,
  task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
CREATE TABLE gen_metadata (idx integer PRIMARY KEY, data blob, size integer NOT NULL DEFAULT 0);
CREATE TABLE executor_metadata (idx integer PRIMARY KEY, data blob);
CREATE TABLE parent_references (idx integer PRIMARY KEY, data blob);
CREATE TABLE battle_mode_infos (idx integer PRIMARY KEY, data blob);
"#;

/// 2026-01-02T03:04:05Z, when the made-up chats begin.
pub const START: u64 = 1_767_323_045;

/// A protobuf message being written.
#[derive(Clone, Default)]
pub struct Pb(pub Vec<u8>);

pub fn pb() -> Pb {
    Pb::default()
}

impl Pb {
    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    pub fn num(mut self, field: u64, value: u64) -> Pb {
        self.varint(field << 3);
        self.varint(value);
        self
    }

    pub fn raw(mut self, field: u64, bytes: &[u8]) -> Pb {
        self.varint(field << 3 | 2);
        self.varint(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn text(self, field: u64, text: &str) -> Pb {
        self.raw(field, text.as_bytes())
    }

    pub fn msg(self, field: u64, inner: Pb) -> Pb {
        self.raw(field, &inner.0)
    }

    pub fn packed(self, field: u64, numbers: &[u64]) -> Pb {
        let mut list = pb();
        numbers.iter().for_each(|n| list.varint(*n));
        self.raw(field, &list.0)
    }
}

/// One of the AI's calls.
#[derive(Clone)]
pub struct Call {
    pub id: String,
    pub tool: String,
    pub args: Value,
}

pub fn call(id: &str, tool: &str, args: Value) -> Call {
    Call {
        id: id.into(),
        tool: tool.into(),
        args,
    }
}

pub fn run(id: &str, command: &str) -> Call {
    call(
        id,
        "run_command",
        json!({ "CommandLine": command, "WaitMsBeforeAsync": 1000, "toolSummary": "Sample" }),
    )
}

/// One step of a chat, for the database and for the log.
#[derive(Clone)]
pub struct Step {
    pub kind: i64,
    pub status: i64,
    pub metadata: Pb,
    pub payload: Pb,
    pub line: Value,
}

fn log_type(kind: i64) -> &'static str {
    match kind {
        5 => "CODE_ACTION",
        7 => "GREP_SEARCH",
        8 => "VIEW_FILE",
        9 => "LIST_DIRECTORY",
        14 => "USER_INPUT",
        15 => "PLANNER_RESPONSE",
        17 => "ERROR_MESSAGE",
        21 => "RUN_COMMAND",
        23 => "CHECKPOINT",
        98 => "CONVERSATION_HISTORY",
        101 => "SYSTEM_MESSAGE",
        132 => "GENERIC",
        _ => "SOMETHING_NEW",
    }
}

pub fn step(kind: i64, source: &str) -> Step {
    Step {
        kind,
        status: 3,
        metadata: pb(),
        payload: pb(),
        line: json!({ "source": source, "type": log_type(kind), "status": "DONE" }),
    }
}

/// A request, as the person typed it.
pub fn you(words: &str) -> Step {
    let mut step = step(14, "USER_EXPLICIT");
    step.payload = pb().msg(19, pb().text(2, words));
    step.line["content"] = format!(
        "<USER_REQUEST>\n{words}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nsample metadata\n</ADDITIONAL_METADATA>"
    )
    .into();
    step
}

/// The AI's answer and its calls.
pub fn said(text: &str, calls: &[Call]) -> Step {
    let mut step = step(15, "MODEL");
    let mut answer = pb().text(1, text).text(3, "Sample thinking.");
    for call in calls {
        let args = call.args.to_string();
        answer = answer.msg(7, pb().text(1, &call.id).text(2, &call.tool).text(3, &args));
    }
    step.payload = pb().msg(20, answer);
    step.line["content"] = text.into();
    step.line["thinking"] = "Sample thinking.".into();
    if !calls.is_empty() {
        let all = calls
            .iter()
            .map(|call| json!({ "name": call.tool, "args": call.args }));
        step.line["tool_calls"] = all.collect::<Vec<_>>().into();
    }
    step
}

/// The answer's context: new and cached tokens.
pub fn used(mut step: Step, input: u64, cached: u64) -> Step {
    step.metadata = step
        .metadata
        .msg(9, pb().num(2, input).num(3, 40).num(5, cached));
    step.line["input_tokens"] = input.into();
    step.line["cache_read_tokens"] = cached.into();
    step
}

/// What a call gave back. Only the log has the words.
pub fn result(call: &Call, output: &str) -> Step {
    let kind = match call.tool.as_str() {
        "run_command" => 21,
        "view_file" => 8,
        "write_to_file" | "replace_file_content" | "write_file" | "edit_file" => 5,
        _ => 132,
    };
    let mut step = step(kind, "MODEL");
    step.metadata = pb().msg(
        4,
        pb().text(1, &call.id)
            .text(2, &call.tool)
            .text(3, &call.args.to_string()),
    );
    step.line["content"] =
        format!("Created At: 2026-01-02T03:04:08Z\nCompleted At: 2026-01-02T03:04:09Z\n{output}")
            .into();
    step
}

pub fn failed(mut step: Step) -> Step {
    step.status = 7;
    step.line["status"] = "ERROR".into();
    step
}

/// Something Antigravity added.
pub fn added(kind: i64, text: &str) -> Step {
    let mut step = step(kind, "SYSTEM");
    step.line["content"] = text.into();
    step
}

/// A call of the model: its steps, its model, and what it was sent.
#[derive(Clone)]
pub struct Gen {
    pub steps: Vec<u64>,
    pub model: String,
    pub instructions: Option<String>,
    /// Role (1 user, 2 AI, 4 tool result), text and call ID.
    pub messages: Vec<(u64, String, String)>,
}

pub fn sent(steps: &[u64], instructions: &str, asked: &[&str]) -> Gen {
    Gen {
        steps: steps.to_vec(),
        model: "sample-model".into(),
        instructions: Some(instructions.into()),
        messages: asked
            .iter()
            .map(|text| (1, text.to_string(), String::new()))
            .collect(),
    }
}

/// An earlier call, which keeps its steps and model only.
pub fn earlier(steps: &[u64], model: &str) -> Gen {
    Gen {
        steps: steps.to_vec(),
        model: model.into(),
        instructions: None,
        messages: Vec::new(),
    }
}

#[derive(Clone)]
pub struct Chat {
    pub id: String,
    pub folder: Option<String>,
    pub steps: Vec<Step>,
    pub gens: Vec<Gen>,
    /// The chat it was forked from.
    pub parent: Option<String>,
    /// The log starts here.
    pub log_from: usize,
    pub version: i64,
    /// When step 0 was written.
    pub start: u64,
}

pub fn id(n: u32) -> String {
    format!("5b1c0000-0000-4000-8000-{n:012}")
}

/// A `file:///` address as Antigravity writes it.
pub fn address(folder: &Path) -> String {
    let path = folder.to_string_lossy().replace('\\', "/");
    let path = path.replace('%', "%25").replace(' ', "%20");
    match path.strip_prefix('/') {
        Some(path) => format!("file:///{path}"),
        None => format!("file:///{path}"),
    }
}

pub fn chat(n: u32, steps: Vec<Step>) -> Chat {
    Chat {
        id: id(n),
        folder: Some("file:///c%3A/work/Maple%20%26%20Moss".into()),
        steps,
        gens: Vec::new(),
        parent: None,
        log_from: 0,
        version: 1,
        start: START,
    }
}

impl Chat {
    pub fn gens(mut self, gens: Vec<Gen>) -> Chat {
        self.gens = gens;
        self
    }

    pub fn folder(mut self, folder: &Path) -> Chat {
        self.folder = Some(address(folder));
        self
    }

    /// The database and the log, in this product's folder.
    pub fn write(&self, product: &Path) -> PathBuf {
        self.write_log(product);
        self.write_db(product)
    }

    pub fn write_db(&self, product: &Path) -> PathBuf {
        let path = self.db(product);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&path);
        self.fill(&Connection::open(&path).unwrap());
        path
    }

    pub fn db(&self, product: &Path) -> PathBuf {
        product
            .join("conversations")
            .join(format!("{}.db", self.id))
    }

    pub fn log(&self, product: &Path) -> PathBuf {
        product
            .join("brain")
            .join(&self.id)
            .join(".system_generated/logs/transcript_full.jsonl")
    }

    pub fn fill(&self, db: &Connection) {
        db.execute_batch(&format!("BEGIN; {TABLES}")).unwrap();
        db.pragma_update(None, "user_version", self.version)
            .unwrap();
        let mut about = pb();
        if let Some(folder) = &self.folder {
            about = about.msg(1, pb().text(1, folder));
        }
        about = about.msg(2, pb().num(1, self.start + self.log_from as u64));
        db.execute(
            "INSERT INTO trajectory_metadata_blob (data) VALUES (?1)",
            [about.0],
        )
        .unwrap();
        self.add_steps(db, 0);
        for (idx, one) in self.gens.iter().enumerate() {
            let mut request = pb();
            if let Some(instructions) = &one.instructions {
                request = request.text(1, instructions);
                for (role, text, call) in &one.messages {
                    let mut message = pb().num(2, *role).text(3, text);
                    if !call.is_empty() {
                        message = message.text(7, call);
                    }
                    request = request.msg(2, message);
                }
            }
            let data = pb()
                .msg(1, request.text(19, &one.model))
                .packed(2, &one.steps);
            db.execute(
                "INSERT INTO gen_metadata (idx, data, size) VALUES (?1, ?2, ?3)",
                params![idx as i64, data.0, data.0.len() as i64],
            )
            .unwrap();
        }
        if let Some(parent) = &self.parent {
            let data = pb().msg(1, pb().text(1, parent)).num(2, 3);
            db.execute("INSERT INTO parent_references VALUES (0, ?1)", [data.0])
                .unwrap();
        }
        db.execute_batch("COMMIT").unwrap();
    }

    /// The steps from `from` on.
    pub fn add_steps(&self, db: &Connection, from: usize) {
        for (idx, step) in self.steps.iter().enumerate().skip(from) {
            let time = pb().num(1, self.start + idx as u64).num(2, 0);
            let mut metadata = pb().msg(1, time);
            metadata.0.extend_from_slice(&step.metadata.0);
            db.execute(
                "INSERT INTO steps (idx, step_type, status, metadata, step_payload) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![idx as i64, step.kind, step.status, metadata.0, step.payload.0],
            )
            .unwrap();
        }
    }

    pub fn log_text(&self) -> String {
        let mut text = String::new();
        for (idx, step) in self.steps.iter().enumerate().skip(self.log_from) {
            let mut line = json!({ "step_index": idx });
            for (key, value) in step.line.as_object().unwrap() {
                line[key] = value.clone();
            }
            let at =
                grace_core::timefmt::format_rfc3339_ms((self.start + idx as u64) as i64 * 1000);
            line["created_at"] = at.into();
            if step.kind == 15 {
                line["model"] = "sample-model".into();
            }
            text += &format!("{line}\n");
        }
        text
    }

    pub fn write_log(&self, product: &Path) -> PathBuf {
        let path = self.log(product);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, self.log_text()).unwrap();
        path
    }
}

/// The index of chats: id, parent, title and folder.
pub fn write_index(product: &Path, version: i64, chats: &[(&str, &str, &str, &str)]) {
    fs::create_dir_all(product).unwrap();
    let path = product.join("conversation_summaries.db");
    let _ = fs::remove_file(&path);
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id text PRIMARY KEY, title text, preview text,
           workspace_uris text, project_id text, parent_conversation_id text)",
    )
    .unwrap();
    db.pragma_update(None, "user_version", version).unwrap();
    for (id, parent, title, folder) in chats {
        let folders = json!([folder]).to_string();
        db.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, '', ?3, '', ?4)",
            params![id, title, folders, parent],
        )
        .unwrap();
    }
}

/// Every file under `folder`, with its bytes and when it changed.
pub fn everything_in(folder: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => folders.push(path),
                false => {
                    let changed = entry.metadata().unwrap().modified().unwrap();
                    found.push((path.clone(), fs::read(&path).unwrap(), changed));
                }
            }
        }
    }
    found.sort();
    found
}
