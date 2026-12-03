//! Schema migrations, applied in order and tracked with `PRAGMA user_version`.
//! Never edit a released migration: add a new one.

pub const MIGRATIONS: &[&str] = &[
    // v1 (M0): projects, sessions, events, context changes, format drift.
    r"
    CREATE TABLE projects (
        id INTEGER PRIMARY KEY,
        path TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL
    );

    CREATE TABLE sessions (
        id INTEGER PRIMARY KEY,
        tool TEXT NOT NULL,
        session_id TEXT NOT NULL,
        source_file TEXT NOT NULL UNIQUE,
        project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL,
        title TEXT,
        first_prompt TEXT,
        last_prompt TEXT,
        version TEXT,
        entrypoint TEXT,
        git_branch TEXT,
        models TEXT NOT NULL DEFAULT '[]',
        started_at TEXT,
        last_active_at TEXT,
        turns INTEGER NOT NULL DEFAULT 0,
        compactions INTEGER NOT NULL DEFAULT 0,
        event_count INTEGER NOT NULL DEFAULT 0,
        bad_lines INTEGER NOT NULL DEFAULT 0,
        file_size INTEGER NOT NULL DEFAULT 0,
        file_mtime_ms INTEGER,
        head_hash TEXT,
        parse_state TEXT,
        scanned_at TEXT
    );
    CREATE INDEX sessions_last_active ON sessions(last_active_at DESC);
    CREATE INDEX sessions_project ON sessions(project_id);

    CREATE TABLE events (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        seq INTEGER NOT NULL,
        kind TEXT NOT NULL,
        label TEXT NOT NULL,
        line_no INTEGER NOT NULL,
        turn INTEGER,
        ts TEXT,
        uuid TEXT,
        parent_uuid TEXT,
        model TEXT,
        summary TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT '{}',
        PRIMARY KEY (session_ref, seq)
    ) WITHOUT ROWID;
    CREATE INDEX events_kind ON events(session_ref, kind);

    CREATE TABLE boundaries (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        idx INTEGER NOT NULL,
        kind TEXT NOT NULL,
        event_seq INTEGER NOT NULL,
        line_no INTEGER NOT NULL,
        ts TEXT,
        detail TEXT NOT NULL DEFAULT '{}',
        PRIMARY KEY (session_ref, idx)
    ) WITHOUT ROWID;

    CREATE TABLE drift (
        tool TEXT NOT NULL,
        label TEXT NOT NULL,
        version TEXT NOT NULL DEFAULT '',
        count INTEGER NOT NULL DEFAULT 0,
        first_seen TEXT NOT NULL,
        last_seen TEXT NOT NULL,
        PRIMARY KEY (tool, label, version)
    ) WITHOUT ROWID;
    ",
    // v2 (M1): every file Grace writes outside ~/.grace, for undo.
    r"
    CREATE TABLE changes (
        id INTEGER PRIMARY KEY,
        made_at TEXT NOT NULL,
        path TEXT NOT NULL,
        summary TEXT NOT NULL,
        backup TEXT,
        after_hash TEXT NOT NULL,
        undone_at TEXT
    );
    ",
    // v3 (M1): where each request message sits in its transcript.
    r"
    CREATE TABLE blobs (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        hash TEXT NOT NULL,
        line_no INTEGER NOT NULL,
        offset INTEGER NOT NULL,
        PRIMARY KEY (session_ref, hash)
    ) WITHOUT ROWID;
    ",
    // v4 (M1): delivery check results, per rule and context change.
    r"
    CREATE TABLE rule_deliveries (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        boundary_idx INTEGER NOT NULL,
        rule_id TEXT NOT NULL,
        status TEXT NOT NULL,
        line_no INTEGER NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0,
        checked_at TEXT NOT NULL,
        PRIMARY KEY (session_ref, boundary_idx, rule_id)
    ) WITHOUT ROWID;
    ",
    // v5 (M1): problems already notified, so each notifies once.
    r"
    CREATE TABLE alerts (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        boundary_idx INTEGER NOT NULL,
        rule_id TEXT NOT NULL,
        notified_at TEXT NOT NULL,
        PRIMARY KEY (session_ref, boundary_idx, rule_id)
    ) WITHOUT ROWID;
    ",
    // v6 (M2): changes made together, such as one Fix it, are undone together;
    // `structural` says how to undo just Grace's part of a file edited since.
    r"
    CREATE TABLE change_groups (
        id INTEGER PRIMARY KEY,
        made_at TEXT NOT NULL,
        summary TEXT NOT NULL,
        undone_at TEXT
    );
    ALTER TABLE changes ADD COLUMN group_id INTEGER REFERENCES change_groups(id);
    ALTER TABLE changes ADD COLUMN structural TEXT;
    CREATE INDEX changes_group ON changes(group_id);
    ",
];
