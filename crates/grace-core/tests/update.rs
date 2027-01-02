//! Updating from Grace 0.3.0, the version people have. The fixture is real
//! data that 0.3.0 itself made, for made-up projects
//! (`tests/fixtures/grace-0.3.0/make.mjs`), with what 0.3.0 said about it.
//!
//! Nothing here counts on how many database steps there are since, so it
//! holds for every later version too.
#![cfg(feature = "server")]

use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use grace_core::fingerprint::fnv1a64;
use grace_core::store::Store;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where the fixture was made, and then as many `x` as make it this long. The
/// test's own folder gets a name as long: the database remembers where things
/// are in the session files, which name the folder.
const MADE_IN: &str = "/tmp/grace-0.3.0-fixture/";
const LENGTH: usize = 120;
/// What 0.3.0 knows.
const ITS_SCHEMA: i64 = 8;
const TOKEN: &str = "test-token";

struct Old {
    dir: tempfile::TempDir,
    /// The folder that stands for the fixture's, with forward slashes.
    root: String,
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/grace-0.3.0")
        .join(name)
}

fn read_json(name: &str) -> String {
    fs::read_to_string(fixture(name)).unwrap()
}

/// 0.3.0's data in a folder of its own, as if it had been made there.
fn old() -> Old {
    let dir = tempfile::tempdir().unwrap();
    let mut root = dir.path().to_string_lossy().replace('\\', "/") + "/";
    assert!(root.len() < LENGTH, "{root}");
    let padded = |start: &str| format!("{start}{}", "x".repeat(LENGTH - start.len()));
    root = padded(&root);
    let made_in = padded(MADE_IN);
    let files: BTreeMap<String, String> = serde_json::from_str(&read_json("files.json")).unwrap();
    // A change remembers its file by a fingerprint, which the folder's name
    // is part of: each text's old one, and its new one.
    let mut prints = Vec::new();
    for (name, text) in &files {
        let moved = text.replace(&made_in, &root);
        let path = Path::new(&root).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &moved).unwrap();
        prints.push((fnv1a64(text.as_bytes()), fnv1a64(moved.as_bytes())));
    }
    let old = Old { dir, root };
    fs::copy(fixture("grace.db"), old.db()).unwrap();
    let db = Connection::open(old.db()).unwrap();
    for (before, now) in prints {
        let sql = "UPDATE changes SET after_hash = ?2 WHERE after_hash = ?1";
        db.execute(sql, [before, now]).unwrap();
    }
    // Every text that names the folder.
    for table in names(&db, "SELECT name FROM sqlite_master WHERE type = 'table'") {
        let columns = format!("SELECT name FROM pragma_table_info('{table}') WHERE type = 'TEXT'");
        for column in names(&db, &columns) {
            let sql = format!(
                "UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1)"
            );
            db.execute(&sql, params![made_in, old.root]).unwrap();
        }
    }
    if cfg!(windows) {
        for column in [
            "projects SET path",
            "sessions SET source_file",
            "changes SET path",
            "changes SET backup",
            "check_periods SET project_path",
            "incidents SET project_path",
            "incidents SET source_file",
            "user_tasks SET project_path",
        ] {
            let (_, name) = column.rsplit_once(' ').unwrap();
            let sql = format!("UPDATE {column} = replace({name}, '/', '\\')");
            db.execute(&sql, []).unwrap();
        }
    }
    old
}

fn names(db: &Connection, sql: &str) -> Vec<String> {
    let mut statement = db.prepare(sql).unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

fn schema(path: &Path) -> (i64, Vec<String>) {
    let db = Connection::open(path).unwrap();
    let version = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let sql = "SELECT type || ' ' || name || ' ' || ifnull(sql, '') FROM sqlite_master ORDER BY 1";
    (version, names(&db, sql))
}

impl Old {
    fn home(&self) -> PathBuf {
        Path::new(&self.root).join("Test User")
    }

    fn db(&self) -> PathBuf {
        self.home().join(".grace/grace.db")
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.home().join("Projects").join(file)).unwrap()
    }

    /// Every file of the two projects.
    fn projects(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let (mut found, mut folders) = (Vec::new(), vec![self.home().join("Projects")]);
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => found.push((path.clone(), fs::read(path).unwrap())),
                }
            }
        }
        found.sort();
        found
    }

    /// Today's Grace, on this data.
    fn serve(&self) -> Server {
        let home = self.home();
        let cli = self.dir.path().join("grace-cli");
        fs::write(&cli, "#!/no/such/program\n").unwrap();
        let discovery = DiscoveryEnv {
            grace_home: home.join(".grace"),
            path_dirs: vec![],
            local_app_data: None,
            claude_home: home.join(".claude"),
            codex_home: home.join(".codex"),
            gemini_home: home.join(".gemini"),
            ollama_addr: SocketAddr::from(([127, 0, 0, 1], 9)),
            opens_links: |_| false,
            home,
        };
        let options = ApiOptions {
            keys: Box::leak(Box::<grace_core::keys::InMemory>::default()),
            grace_home: discovery.grace_home.clone(),
            token: TOKEN.into(),
            allowed_origins: vec![],
            discovery,
            ui: None,
            cli: Some(cli),
        };
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let forever = std::future::pending();
                api::run(listener, api::router(options), forever)
                    .await
                    .unwrap();
            });
        });
        Server { port }
    }
}

struct Server {
    port: u16,
}

impl Server {
    fn ok(&self, method: &str, path: &str) -> Value {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let wait = Some(Duration::from_secs(20));
        stream.set_read_timeout(wait).unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            self.port
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(" 200 "), "{method} {path}: {response}");
        serde_json::from_str(body).unwrap_or(Value::Null)
    }

    fn scan(&self) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "POST /api/scan HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            self.port
        )
        .unwrap();
        stream.read_to_string(&mut String::new()).unwrap();
        let started = Instant::now();
        loop {
            let job = self.ok("GET", "/api/scan");
            if job["running"] == false {
                assert_eq!(job["error"], Value::Null, "{job}");
                assert_eq!(job["last"]["errors"], json!([]), "{job}");
                // What was judged already isn't a new problem.
                assert_eq!(job["found"]["new_incidents"], json!([]), "{job}");
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "{job}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// What Grace says in other words since 0.3.0, on purpose. A chat gets them
/// once it's read again.
const IN_OTHER_WORDS: [(&str, &str); 2] = [
    ("Context compacted (", "Chat summarised ("),
    ("Compaction summary (", "The summary of the chat so far ("),
];

/// What 0.3.0 said, as today's Grace says it.
fn in_todays_words(said: &str) -> String {
    let mut words = IN_OTHER_WORDS.iter();
    let renamed = words.find_map(|(then, now)| Some(format!("{now}{}", said.strip_prefix(then)?)));
    renamed.unwrap_or_else(|| said.to_string())
}

/// Where today's answer no longer has what 0.3.0 said. New fields are fine.
fn lost(old: &Value, new: &Value, at: &str, found: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(old), Value::Object(_)) => {
            for (key, old) in old {
                lost(old, &new[key], &format!("{at}.{key}"), found);
            }
        }
        (Value::Array(old), Value::Array(all)) if old.len() == all.len() => {
            for (n, (old, new)) in old.iter().zip(all).enumerate() {
                lost(old, new, &format!("{at}[{n}]"), found);
            }
        }
        _ if old == new => {}
        (Value::String(old), Value::String(new)) if in_todays_words(old) == *new => {}
        // The note says when it was written.
        _ if at.ends_with("/brief.text") => {
            let rest = |text: &Value| {
                let text = text.as_str().unwrap_or_default();
                text.split_once('\n').map(|(_, rest)| rest.to_string())
            };
            if rest(old).is_none() || rest(old) != rest(new) {
                found.push(format!("{at}: {old} became {new}"));
            }
        }
        _ => found.push(format!("{at}: {old} became {new}")),
    }
}

#[test]
fn nothing_is_lost_and_no_file_changes_without_a_yes() {
    let old = old();
    assert_eq!(schema(&old.db()).0, ITS_SCHEMA);
    let files = old.projects();
    // On Windows a path has other slashes, so there both sides get the same.
    let slashes = |json: String| match cfg!(windows) {
        true => json.replace("\\\\", "/"),
        false => json,
    };
    let said = read_json("said.json");
    let made_in = format!("{MADE_IN}{}", "x".repeat(LENGTH - MADE_IN.len()));
    let said = slashes(said.replace(&made_in, &old.root));
    let said: BTreeMap<String, Value> = serde_json::from_str(&said).unwrap();
    let server = old.serve();
    for when in ["just updated", "after a scan"] {
        let mut found = Vec::new();
        for (path, told) in &said {
            let now = slashes(server.ok("GET", path).to_string());
            lost(told, &serde_json::from_str(&now).unwrap(), path, &mut found);
        }
        assert!(found.is_empty(), "{when}:\n{}", found.join("\n"));
        server.scan();
    }
    assert_eq!(
        old.projects(),
        files,
        "rules, notes and hooks stay as they were"
    );
}

#[test]
fn every_change_can_still_be_undone() {
    let old = old();
    let server = old.serve();
    server.scan();
    for group in server.ok("GET", "/api/change-groups").as_array().unwrap() {
        if group["undone_at"].is_null() {
            server.ok("POST", &format!("/api/change-groups/{}/undo", group["id"]));
        }
    }
    let changes = server.ok("GET", "/api/changes");
    let mut alone = 0;
    for change in changes.as_array().unwrap() {
        if change["undone_at"].is_null() {
            server.ok("POST", &format!("/api/changes/{}/undo", change["id"]));
            alone += 1;
        }
    }
    assert_eq!((changes.as_array().unwrap().len(), alone), (14, 4));

    // As they were before Grace, with what the person wrote since.
    for (file, text) in [
        (
            "Maple & Moss/AGENTS.md",
            "# Agents\n\n- [R1] Use pnpm, never npm.\n- [R2] Never edit files in migrations/.\n",
        ),
        (
            "Maple & Moss/CLAUDE.md",
            "# Notes\n- Prefer small commits.\n\n- My own line.\n",
        ),
        (
            "Tea Shop/AGENTS.md",
            "# Tea Shop\n\n- [R1] Write tests first.\n",
        ),
    ] {
        assert_eq!(old.read(file), text, "{file}");
    }
    let settings: Value =
        serde_json::from_str(&old.read("Tea Shop/.claude/settings.local.json")).unwrap();
    let mine = json!({ "permissions": { "allow": ["Bash(pnpm test)"] } });
    assert_eq!(settings, mine);
    let gone = old
        .home()
        .join("Projects/Maple & Moss/.claude/settings.local.json");
    assert!(!gone.exists(), "only Grace's hooks were in it");
    assert!(
        !old.read("Maple & Moss/.grace/keep.toml")
            .contains("block = true")
    );
    let problems = server.ok("GET", "/api/incidents");
    let open = |one: &Value| one["state"] == "open";
    assert!(problems.as_array().unwrap().iter().all(open), "{problems}");
}

/// Something stops the update in its last step. All of it is taken back, so
/// 0.3.0 can go on with the data, and the next try works.
#[test]
fn an_update_cut_off_halfway_leaves_the_data_as_it_was() {
    let old = old();
    // The last table a new database gets is made near the end.
    let whole = old.dir.path().join("new.db");
    drop(Store::open(&whole).unwrap());
    let (_, had) = schema(&old.db());
    let (_, has) = schema(&whole);
    let in_old = |one: &String| {
        let name = one.split(' ').nth(1);
        had.iter().any(|old| old.split(' ').nth(1) == name)
    };
    let db = Connection::open(&whole).unwrap();
    let tables = "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY rootpage DESC";
    let last = names(&db, tables);
    let last = last.iter().find(|name| !in_old(&format!("table {name}")));
    let last = last.expect("steps since 0.3.0 add tables");
    assert!(has.len() > had.len());

    let blocked = Connection::open(old.db()).unwrap();
    let in_the_way = format!("CREATE TABLE \"{last}\" (x)");
    blocked.execute(&in_the_way, []).unwrap();
    drop(blocked);
    let before = schema(&old.db());
    assert!(Store::open(&old.db()).is_err());
    assert_eq!(schema(&old.db()), before, "not one step of it stays");

    let unblocked = Connection::open(old.db()).unwrap();
    unblocked
        .execute(&format!("DROP TABLE \"{last}\""), [])
        .unwrap();
    drop(unblocked);
    let store = Store::open(&old.db()).unwrap();
    assert!(store.schema_version().unwrap() > ITS_SCHEMA);
    assert_eq!(store.list_projects().unwrap().len(), 2);
}

/// Someone who goes back to an older Grace is told to update, and nothing is
/// written. 0.3.0 does this by the same rule.
#[test]
fn an_older_grace_leaves_newer_data_alone() {
    let old = old();
    drop(Store::open(&old.db()).unwrap());
    let db = Connection::open(old.db()).unwrap();
    let newest: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    db.pragma_update(None, "user_version", newest + 1).unwrap();
    drop(db);
    let before = fs::read(old.db()).unwrap();
    let why = Store::open(&old.db()).err().unwrap().to_string();
    assert!(why.contains("newer version of Grace"), "{why}");
    assert!(why.contains("update Grace"), "{why}");
    assert_eq!(fs::read(old.db()).unwrap(), before);
}
