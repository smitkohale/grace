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
    // v7 (M2): when each rule's check was on (a call is judged only by checks
    // on at its time), how far each session was judged, and the breaks found,
    // one incident per rule per session. A break's verdict is decided once.
    r"
    CREATE TABLE check_periods (
        id INTEGER PRIMARY KEY,
        project_path TEXT NOT NULL,
        rule_id TEXT NOT NULL,
        check_json TEXT NOT NULL,
        block INTEGER NOT NULL,
        from_ms INTEGER NOT NULL,
        until_ms INTEGER
    );
    CREATE INDEX check_periods_project ON check_periods(project_path, until_ms);

    CREATE TABLE check_progress (
        session_ref INTEGER PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
        checked_seq INTEGER NOT NULL,
        order_state TEXT NOT NULL DEFAULT '{}'
    );

    CREATE TABLE incidents (
        id INTEGER PRIMARY KEY,
        project_path TEXT NOT NULL,
        session_ref INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
        session_id TEXT NOT NULL,
        source_file TEXT NOT NULL,
        rule_id TEXT NOT NULL,
        rule_text TEXT NOT NULL,
        opened_at TEXT NOT NULL,
        fix_group INTEGER REFERENCES change_groups(id),
        notified_at TEXT,
        UNIQUE (session_id, rule_id)
    );
    CREATE INDEX incidents_project ON incidents(project_path);

    CREATE TABLE breaks (
        id INTEGER PRIMARY KEY,
        incident_id INTEGER NOT NULL REFERENCES incidents(id) ON DELETE CASCADE,
        found_by TEXT NOT NULL,
        seq INTEGER,
        line_no INTEGER NOT NULL,
        turn INTEGER,
        ts TEXT,
        tool_use_id TEXT,
        matched TEXT,
        note TEXT,
        verdict TEXT NOT NULL,
        verdict_json TEXT NOT NULL,
        recorded_at TEXT NOT NULL
    );
    CREATE INDEX breaks_incident ON breaks(incident_id);
    -- A call breaks a rule once, and a turn is flagged once per rule, even if
    -- a session is judged again.
    CREATE UNIQUE INDEX breaks_call ON breaks(incident_id, tool_use_id)
        WHERE tool_use_id IS NOT NULL;
    CREATE UNIQUE INDEX breaks_flagged_turn ON breaks(incident_id, turn)
        WHERE found_by = 'flag';
    ",
    // v8 (M3): where you left off. Each session's task list as the agent last
    // left it, the files its edits changed, and the tasks people add
    // themselves, kept on this computer only.
    r"
    CREATE TABLE session_tasks (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        idx INTEGER NOT NULL,
        text TEXT NOT NULL,
        status TEXT NOT NULL,
        line_no INTEGER NOT NULL,
        turn INTEGER,
        ts TEXT,
        PRIMARY KEY (session_ref, idx)
    ) WITHOUT ROWID;

    CREATE TABLE session_edits (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        edits INTEGER NOT NULL,
        line_no INTEGER NOT NULL,
        turn INTEGER,
        ts TEXT,
        PRIMARY KEY (session_ref, path)
    ) WITHOUT ROWID;

    CREATE TABLE user_tasks (
        id INTEGER PRIMARY KEY,
        project_path TEXT NOT NULL,
        text TEXT NOT NULL,
        created_at TEXT NOT NULL,
        done_at TEXT,
        -- Kept until then so Undo can bring it back.
        deleted_at TEXT
    );
    CREATE INDEX user_tasks_project ON user_tasks(project_path);
    -- A session moved into a worktree can leave an older copy of its
    -- transcript behind. This has each session once, by its latest copy.
    CREATE INDEX sessions_session_id ON sessions(session_id);
    CREATE VIEW latest_sessions AS
    SELECT * FROM sessions s
    WHERE NOT EXISTS (
        SELECT 1 FROM sessions newer
        WHERE newer.session_id = s.session_id AND newer.id != s.id
          AND (newer.last_active_at > s.last_active_at
               OR (newer.last_active_at = s.last_active_at AND newer.id > s.id)));
    -- The same for each project: what happened in the folder a session left
    -- still happened there.
    CREATE VIEW project_sessions AS
    SELECT * FROM sessions s
    WHERE NOT EXISTS (
        SELECT 1 FROM sessions newer
        WHERE newer.session_id = s.session_id AND newer.id != s.id
          AND newer.project_id = s.project_id
          AND (newer.last_active_at > s.last_active_at
               OR (newer.last_active_at = s.last_active_at AND newer.id > s.id)));

    -- The rule's words when they were checked, so each context change is
    -- checked once for them.
    ALTER TABLE rule_deliveries ADD COLUMN rule_text TEXT NOT NULL DEFAULT '';
    ",
    // v9 (M4): a second tool. A problem says which one broke the rule, also
    // when its session is gone.
    r"
    ALTER TABLE incidents ADD COLUMN tool TEXT NOT NULL DEFAULT 'claude_code';

    -- The notes Grace wrote for carrying on in another AI. The mark ties the
    -- chat that starts with one to the session it goes on from.
    CREATE TABLE handoffs (
        mark TEXT PRIMARY KEY,
        project_path TEXT NOT NULL,
        from_tool TEXT NOT NULL,
        from_session_id TEXT NOT NULL,
        to_tool TEXT NOT NULL,
        created_at TEXT NOT NULL,
        note TEXT NOT NULL,
        -- keep.toml's, at that time: JSON lists of {id, text, loads}.
        rules TEXT NOT NULL,
        decisions TEXT NOT NULL,
        -- The changes that brought the rules along, if there were any.
        group_id INTEGER,
        -- How much its chats held when Grace last looked for lost rules, and
        -- the ones she found: a list like `rules`.
        checked_size INTEGER,
        lost TEXT NOT NULL DEFAULT '[]',
        -- When the person was told that a rule didn't arrive.
        alerted_at TEXT
    );
    ",
    // v10 (M5): search. The words of what was said and run, looked up by
    // where the event is: session_ref * 2^32 + seq. The words themselves
    // aren't kept as text; the transcript has them. Sessions are read again
    // to fill it in, so this starts with the summaries of the ones whose
    // file is out of reach.
    r"
    CREATE VIRTUAL TABLE event_words USING fts5(
        words, content='', contentless_delete=1,
        tokenize='porter unicode61 remove_diacritics 2');
    CREATE TRIGGER event_words_gone AFTER DELETE ON events BEGIN
        DELETE FROM event_words WHERE rowid = old.session_ref * 4294967296 + old.seq;
    END;
    INSERT INTO event_words (rowid, words)
    SELECT session_ref * 4294967296 + seq, summary FROM events
    WHERE kind = 'tool_call'
       OR (kind = 'user_message' AND json_extract(detail, '$.meta') IS NOT 1)
       OR (kind = 'assistant_message' AND label NOT LIKE '%thinking' AND label NOT LIKE '%reasoning');

    -- What people asked Grace herself, and what she found and answered.
    CREATE TABLE chat_messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        asked_at TEXT NOT NULL,
        -- The project it's about, or NULL for all of them.
        project_path TEXT,
        question TEXT NOT NULL,
        -- What she found: a JSON list, in the order of their numbers.
        notes TEXT NOT NULL,
        -- found, ready, sent, answered or failed.
        state TEXT NOT NULL,
        -- Exactly what goes to the AI, and where: JSON.
        request TEXT,
        answer TEXT,
        cut INTEGER NOT NULL DEFAULT 0,
        trouble TEXT,
        -- How many earlier questions go along in the request.
        earlier INTEGER NOT NULL DEFAULT 0,
        sent_at TEXT,
        -- Changes to tasks that the answer proposes: a JSON list.
        changes TEXT NOT NULL DEFAULT '[]'
    );
    ",
    // v11 (M6): what web chats and apps that use Ollama need. Their chats are
    // sessions like any other, read from a transcript Grace writes herself.
    r"
    -- What the person lets Grace say about them in context packs.
    CREATE TABLE profile (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        text TEXT NOT NULL,
        approved_at TEXT NOT NULL
    );

    CREATE TABLE saved_chats (
        session_ref INTEGER PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
        -- A web chat's page, without its query.
        url TEXT,
        -- A fingerprint of each message, to tell which chat a request to
        -- Ollama goes on with: a JSON list.
        messages TEXT NOT NULL DEFAULT '[]'
    );

    -- What each request to Ollama held, and how much of it the model got.
    CREATE TABLE proxy_requests (
        id INTEGER PRIMARY KEY,
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        at TEXT NOT NULL,
        path TEXT NOT NULL,
        model TEXT NOT NULL,
        size_low INTEGER NOT NULL,
        size_high INTEGER NOT NULL,
        window INTEGER,
        window_source TEXT,
        largest INTEGER,
        fit TEXT NOT NULL,
        refuses INTEGER NOT NULL,
        -- A JSON list of {id, text, certain}.
        rules_at_risk TEXT NOT NULL
    );
    CREATE INDEX proxy_requests_session ON proxy_requests(session_ref);

    -- The cut rules the person was told about, so each chat tells them once.
    CREATE TABLE proxy_told (
        session_ref INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        rule_id TEXT NOT NULL,
        told_at TEXT NOT NULL,
        PRIMARY KEY (session_ref, rule_id)
    ) WITHOUT ROWID;

    -- The browsers whose extension may talk to Grace.
    CREATE TABLE browsers (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        origin TEXT NOT NULL,
        -- SHA-256 of a random 256-bit token. Grace doesn't keep the token.
        token_hash TEXT NOT NULL UNIQUE,
        paired_at TEXT NOT NULL
    );
    ",
    // v12 (M7): what the Memory check has seen and found, and how the Quick
    // checks went. No words from a memory or an AI, only which ones. An entry
    // can be in several projects: some memories are shared.
    r"
    CREATE TABLE memory_checks (
        project_path TEXT PRIMARY KEY,
        -- Stands for the rules it compared with. Others mean comparing all.
        rules TEXT NOT NULL,
        checked_at TEXT NOT NULL
    );

    CREATE TABLE memory_entries (
        project_path TEXT NOT NULL,
        key TEXT NOT NULL,
        source TEXT NOT NULL,
        first_seen TEXT NOT NULL,
        PRIMARY KEY (project_path, key)
    ) WITHOUT ROWID;

    CREATE TABLE memory_findings (
        project_path TEXT NOT NULL,
        key TEXT NOT NULL,
        rule_id TEXT NOT NULL,
        -- Stands for the rule's words at that time.
        rule TEXT NOT NULL,
        sureness TEXT NOT NULL,
        found_at TEXT NOT NULL,
        -- When the person said it's fine.
        dismissed_at TEXT,
        -- The changes that took it out.
        group_id INTEGER REFERENCES change_groups(id),
        PRIMARY KEY (project_path, key, rule_id)
    ) WITHOUT ROWID;

    CREATE TABLE quick_checks (
        id INTEGER PRIMARY KEY,
        project_path TEXT NOT NULL,
        -- The chat whose copy was asked, or NULL for a new one.
        session_id TEXT,
        ai TEXT NOT NULL,
        asked_at TEXT NOT NULL,
        asked INTEGER NOT NULL,
        knew INTEGER NOT NULL,
        -- The IDs of the rules it missed: a JSON list.
        missed TEXT NOT NULL,
        -- 0 when the AI looked something up, which proves nothing.
        counts INTEGER NOT NULL,
        tokens INTEGER
    );
    CREATE INDEX quick_checks_project ON quick_checks(project_path, id);
    ",
    // v13 (M8): Find the moment. The answers that were paid for, so the same
    // question never costs twice, and what the last search of each problem
    // found. Neither holds the chat: a key is a fingerprint, and a part that
    // broke a rule is redacted.
    r"
    CREATE TABLE moment_runs (
        -- Stands for one whole request and the check that judged its answers.
        key TEXT PRIMARY KEY,
        -- For each answer, the part that broke the rule, if any: a JSON list.
        runs TEXT NOT NULL,
        kept_at TEXT NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE moments (
        incident_id INTEGER PRIMARY KEY REFERENCES incidents(id) ON DELETE CASCADE,
        -- The break it looked into.
        break_id INTEGER NOT NULL,
        found_at TEXT NOT NULL,
        result TEXT NOT NULL
    );
    ",
    // v14: the tests saved with the fixes, as they were at the last check.
    r"
    CREATE TABLE saved_tests (
        -- The problem whose fix saved it.
        incident_id INTEGER PRIMARY KEY REFERENCES incidents(id) ON DELETE CASCADE,
        -- Stands for everything it rests on.
        inputs TEXT NOT NULL,
        checked_at TEXT NOT NULL,
        -- What no longer holds, or NULL when it passed.
        failed TEXT,
        -- A notification told of it.
        told INTEGER NOT NULL DEFAULT 0,
        -- The person said it's fine.
        fine INTEGER NOT NULL DEFAULT 0
    );
    ",
];
