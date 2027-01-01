use crate::privacy::extract_otp_code;
use rusqlite::{params, Connection, Transaction, TransactionBehavior};

const OTP_RULESET_VERSION: i64 = 2;
pub(super) const LATEST_THREAD_OTP: &str = "(SELECT m.otp_code FROM messages m
    WHERE m.thread_id = t.id AND m.otp_code IS NOT NULL AND (m.is_spam = 0 OR t.is_spam = 1)
    ORDER BY m.date DESC, m.rowid DESC LIMIT 1)";

pub fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA auto_vacuum = INCREMENTAL;
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA temp_store = MEMORY;
        -- The default page cache is 2 MB; a mailbox with bodies and FTS outgrows it at once.
        PRAGMA cache_size = -32000;
        PRAGMA mmap_size = 268435456;

        CREATE TABLE IF NOT EXISTS accounts (
            id TEXT PRIMARY KEY NOT NULL,
            email TEXT NOT NULL,
            display_name TEXT NOT NULL DEFAULT '',
            provider TEXT NOT NULL,
            auth_method TEXT NOT NULL,
            color TEXT NOT NULL DEFAULT '#0090FF',
            signature TEXT NOT NULL DEFAULT '',
            server_config_json TEXT NOT NULL DEFAULT '{}',
            needs_reauth INTEGER NOT NULL DEFAULT 0,
            last_synced_at INTEGER,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS pop3_downloads (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            uidl TEXT NOT NULL,
            PRIMARY KEY (account_id, uidl)
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS folders (
            id TEXT PRIMARY KEY NOT NULL,
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            remote_name TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'label',
            color TEXT,
            uid_validity INTEGER NOT NULL DEFAULT 0,
            uid_next INTEGER NOT NULL DEFAULT 0,
            highest_mod_seq INTEGER NOT NULL DEFAULT 0,
            is_pinned INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 0
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_folders_acc_remote
            ON folders(account_id, remote_name);

        CREATE TABLE IF NOT EXISTS threads (
            id TEXT PRIMARY KEY NOT NULL,
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            subject TEXT NOT NULL DEFAULT '',
            snippet TEXT NOT NULL DEFAULT '',
            participants_json TEXT NOT NULL DEFAULT '[]',
            last_date INTEGER NOT NULL,
            message_count INTEGER NOT NULL DEFAULT 1,
            is_unread INTEGER NOT NULL DEFAULT 0,
            is_starred INTEGER NOT NULL DEFAULT 0,
            is_important INTEGER NOT NULL DEFAULT 0,
            in_inbox INTEGER NOT NULL DEFAULT 1,
            is_archived INTEGER NOT NULL DEFAULT 0,
            is_trash INTEGER NOT NULL DEFAULT 0,
            is_spam INTEGER NOT NULL DEFAULT 0,
            is_sent INTEGER NOT NULL DEFAULT 0,
            is_draft INTEGER NOT NULL DEFAULT 0,
            snooze_until INTEGER,
            has_attachments INTEGER NOT NULL DEFAULT 0,
            tracker_count INTEGER NOT NULL DEFAULT 0,
            otp_code TEXT,
            labels_json TEXT NOT NULL DEFAULT '[]',
            folder_id TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_threads_inbox
            ON threads(account_id, in_inbox, is_trash, is_spam, last_date DESC);
        CREATE INDEX IF NOT EXISTS idx_threads_date
            ON threads(last_date DESC);

        CREATE TABLE IF NOT EXISTS messages (
            id TEXT PRIMARY KEY NOT NULL,
            thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            folder_id TEXT NOT NULL DEFAULT '',
            remote_uid INTEGER,
            uid_validity INTEGER,
            provider_msg_id TEXT,
            rfc_message_id TEXT NOT NULL DEFAULT '',
            in_reply_to TEXT NOT NULL DEFAULT '',
            references_header TEXT NOT NULL DEFAULT '',
            subject TEXT NOT NULL DEFAULT '',
            snippet TEXT NOT NULL DEFAULT '',
            from_name TEXT NOT NULL DEFAULT '',
            from_email TEXT NOT NULL DEFAULT '',
            to_json TEXT NOT NULL DEFAULT '[]',
            cc_json TEXT NOT NULL DEFAULT '[]',
            bcc_json TEXT NOT NULL DEFAULT '[]',
            date INTEGER NOT NULL,
            is_unread INTEGER NOT NULL DEFAULT 0,
            is_starred INTEGER NOT NULL DEFAULT 0,
            is_draft INTEGER NOT NULL DEFAULT 0,
            is_sent INTEGER NOT NULL DEFAULT 0,
            is_trash INTEGER NOT NULL DEFAULT 0,
            is_spam INTEGER NOT NULL DEFAULT 0,
            in_inbox INTEGER NOT NULL DEFAULT 1,
            list_unsubscribe TEXT,
            list_unsubscribe_post TEXT,
            otp_code TEXT,
            tracker_count INTEGER NOT NULL DEFAULT 0,
            tracker_vendors_json TEXT NOT NULL DEFAULT '[]',
            local_state TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_messages_thread
            ON messages(thread_id, date ASC);
        CREATE INDEX IF NOT EXISTS idx_messages_remote
            ON messages(account_id, folder_id, remote_uid);
        CREATE INDEX IF NOT EXISTS idx_messages_provider_id
            ON messages(account_id, provider_msg_id);

        CREATE TABLE IF NOT EXISTS message_labels (
            message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            label TEXT NOT NULL,
            PRIMARY KEY(message_id,label)
        );
        CREATE INDEX IF NOT EXISTS idx_message_labels_label ON message_labels(label,message_id);

        CREATE TABLE IF NOT EXISTS mail_todo_scans (
            message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS mail_todos (
            id TEXT PRIMARY KEY NOT NULL,
            message_id TEXT REFERENCES mail_todo_scans(message_id) ON DELETE CASCADE,
            account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            due_on TEXT,
            completed INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_mail_todos_message ON mail_todos(message_id);
        CREATE INDEX IF NOT EXISTS idx_messages_todo_recency ON messages(date DESC)
            WHERE in_inbox=1 AND is_unread=1 AND is_spam=0 AND is_trash=0 AND is_draft=0 AND is_sent=0;

        CREATE TABLE IF NOT EXISTS draft_payloads (
            message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            request TEXT NOT NULL, state TEXT NOT NULL, send_at INTEGER, error TEXT
        );
        CREATE INDEX IF NOT EXISTS draft_delivery_due ON draft_payloads(send_at) WHERE state='queued';

        -- Only this process can still be typing. A restart makes persisted edits due.
        CREATE TEMP TABLE IF NOT EXISTS draft_quiet (
            message_id TEXT PRIMARY KEY, token TEXT NOT NULL
        );
        -- Survives local deletion while an APPEND/POST is in flight. Never stores a
        -- second copy of the body or attachments. A token identifies one revision.
        CREATE TABLE IF NOT EXISTS draft_uploads (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            message_id TEXT NOT NULL, revision TEXT NOT NULL, attempt TEXT, previous TEXT,
            appended INTEGER NOT NULL DEFAULT 0,
            -- `previous` is a letter begun elsewhere. Only the trash may take it.
            original INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(account_id,message_id)
        );
        CREATE TABLE IF NOT EXISTS draft_cleanup (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            remote TEXT NOT NULL, original INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(account_id,remote)
        );
        -- Per-item retry state. A persisted digest marks the point after which
        -- a lost acknowledgement must be reconciled before another write.
        -- `refused` counts only what the server turned down, `failures` also lost connections.
        CREATE TABLE IF NOT EXISTS draft_sync_state (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            kind TEXT NOT NULL, target TEXT NOT NULL, digest BLOB,
            failures INTEGER NOT NULL DEFAULT 0, refused INTEGER NOT NULL DEFAULT 0,
            retry_at INTEGER NOT NULL DEFAULT 0,
            review_id TEXT UNIQUE, dismissed INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(account_id,kind,target)
        );
        CREATE TRIGGER IF NOT EXISTS draft_upload_finished AFTER DELETE ON draft_uploads BEGIN
            DELETE FROM draft_sync_state WHERE account_id=OLD.account_id AND kind='upload' AND target=OLD.message_id;
        END;
        CREATE TRIGGER IF NOT EXISTS draft_cleanup_finished AFTER DELETE ON draft_cleanup BEGIN
            DELETE FROM draft_sync_state WHERE account_id=OLD.account_id AND kind='cleanup' AND target=OLD.remote;
        END;
        CREATE TABLE IF NOT EXISTS draft_edits (
            edit_id TEXT PRIMARY KEY, source_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            remote TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS draft_edit_source ON draft_edits(source_id);
        CREATE TABLE IF NOT EXISTS graph_draft_versions (
            message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            etag TEXT NOT NULL
        );

        -- A successful IMAP MOVE stops being retryable before the destination UID is known.
        CREATE TABLE IF NOT EXISTS imap_folder_moves (
            message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            target_folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
            source_gone INTEGER NOT NULL DEFAULT 0,
            missed_pulls INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_imap_folder_moves_target ON imap_folder_moves(target_folder_id);

        CREATE TABLE IF NOT EXISTS message_spam_undo (
            message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
            op_id TEXT,
            was_inbox INTEGER NOT NULL,
            until INTEGER NOT NULL
        );

        -- IMAP MOVE can replace both the message row and its conversation.
        CREATE TABLE IF NOT EXISTS spam_origins (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            message_id TEXT NOT NULL,
            thread_id TEXT,
            rfc_message_id TEXT NOT NULL,
            folder_id TEXT NOT NULL,
            role TEXT NOT NULL,
            was_draft INTEGER NOT NULL,
            was_sent INTEGER NOT NULL,
            snooze_until INTEGER,
            moved_at INTEGER NOT NULL,
            PRIMARY KEY (account_id, message_id)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS idx_spam_origins_rfc ON spam_origins(account_id,rfc_message_id);
        CREATE INDEX IF NOT EXISTS idx_spam_origins_expiry ON spam_origins(moved_at);

        -- Each visit between Archive, Junk and Trash adds one return step.
        -- A UID replacement deletes the message row, so only the account owns these steps.
        CREATE TABLE IF NOT EXISTS mailbox_returns (
            seq INTEGER PRIMARY KEY,
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            message_id TEXT NOT NULL,
            rfc_message_id TEXT,
            thread_id TEXT NOT NULL,
            source TEXT NOT NULL,
            source_folder TEXT,
            destination TEXT NOT NULL,
            snooze_until INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_returns_message ON mailbox_returns(message_id);
        CREATE INDEX IF NOT EXISTS idx_returns_rfc ON mailbox_returns(account_id,rfc_message_id);
        CREATE INDEX IF NOT EXISTS idx_returns_thread ON mailbox_returns(thread_id);

        CREATE TABLE IF NOT EXISTS message_bodies (
            message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            html TEXT NOT NULL DEFAULT '',
            text TEXT NOT NULL DEFAULT '',
            search_text TEXT NOT NULL DEFAULT '',
            content_bytes INTEGER NOT NULL DEFAULT 0,
            accessed_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS attachments (
            id TEXT PRIMARY KEY NOT NULL,
            message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            filename TEXT NOT NULL,
            mime_type TEXT NOT NULL,
            size INTEGER NOT NULL DEFAULT 0,
            is_inline INTEGER NOT NULL DEFAULT 0,
            content_id TEXT,
            local_path TEXT,
            preview_data_url TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_attachments_message
            ON attachments(message_id);
        CREATE INDEX IF NOT EXISTS idx_attachments_path
            ON attachments(local_path, message_id) WHERE local_path IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_attachments_preview
            ON attachments(id) WHERE preview_data_url IS NOT NULL;

        CREATE TABLE IF NOT EXISTS removed_account_files (
            account_id TEXT PRIMARY KEY, paths TEXT NOT NULL
        ) WITHOUT ROWID;
        CREATE TRIGGER IF NOT EXISTS forget_removed_account_files AFTER INSERT ON accounts
        BEGIN
            DELETE FROM removed_account_files WHERE account_id=NEW.id;
        END;

        CREATE TABLE IF NOT EXISTS pending_body_refresh (
            message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS message_references (
            account_id TEXT NOT NULL,
            reference_id TEXT NOT NULL,
            thread_id TEXT NOT NULL,
            PRIMARY KEY (account_id, reference_id)
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS contacts (
            email TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            sent_count INTEGER NOT NULL DEFAULT 0,
            received_count INTEGER NOT NULL DEFAULT 0,
            last_used_at INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS pending_ops (
            op_id TEXT PRIMARY KEY NOT NULL,
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            queue TEXT NOT NULL,
            kind TEXT NOT NULL,
            slot_key TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            seq INTEGER NOT NULL,
            state TEXT NOT NULL DEFAULT 'pending',
            attempt INTEGER NOT NULL DEFAULT 0,
            next_attempt_at INTEGER NOT NULL DEFAULT 0,
            last_error TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_pending_ops_seq ON pending_ops(seq);
        CREATE INDEX IF NOT EXISTS idx_pending_ops_slot
            ON pending_ops(account_id, slot_key) WHERE state!='settled';
        CREATE INDEX IF NOT EXISTS idx_pending_ops_due
            ON pending_ops(account_id, state, next_attempt_at, seq);

        CREATE TABLE IF NOT EXISTS sync_state (
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            scope TEXT NOT NULL,
            cursor TEXT NOT NULL,
            last_synced_at INTEGER NOT NULL,
            PRIMARY KEY (account_id, scope)
        ) WITHOUT ROWID;

        CREATE TABLE IF NOT EXISTS allowed_image_senders (
            sender_email TEXT PRIMARY KEY NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS kv_settings (
            key TEXT PRIMARY KEY NOT NULL,
            value_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS security_analyses (
            message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            risk_level TEXT NOT NULL,
            score INTEGER NOT NULL,
            payload_json TEXT NOT NULL,
            analyzed_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS translations (
            cache_key TEXT PRIMARY KEY NOT NULL,
            message_id TEXT NOT NULL,
            target_lang TEXT NOT NULL,
            provider TEXT NOT NULL,
            source_lang TEXT,
            translated_segments_json TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_translations_created
            ON translations(created_at);

        CREATE VIRTUAL TABLE IF NOT EXISTS message_search USING fts5(
            message_id UNINDEXED,
            thread_id UNINDEXED,
            account_id UNINDEXED,
            subject,
            sender,
            recipients,
            snippet,
            body,
            tokenize='unicode61 remove_diacritics 2',
            prefix='2 3'
        );

        -- The remove_thread_refs trigger deletes by thread_id on every thread delete; without
        -- this index each one scanned the whole table (removing an account took over a minute).
        CREATE INDEX IF NOT EXISTS idx_message_references_thread
            ON message_references(thread_id);
        -- IMAP reconciliation addresses messages by folder + UID without the account id.
        CREATE INDEX IF NOT EXISTS idx_messages_folder_uid
            ON messages(folder_id, uid_validity, remote_uid);
        -- Checked every minute to release due snoozes.
        CREATE INDEX IF NOT EXISTS idx_threads_snoozed
            ON threads(snooze_until) WHERE snooze_until IS NOT NULL;
        -- The sidebar's unread and total counts are recomputed after every change. With every
        -- column they look at in one index, they are answered from the index alone instead
        -- of visiting each conversation.
        CREATE INDEX IF NOT EXISTS idx_threads_counts
            ON threads(account_id, folder_id, is_trash, is_unread, in_inbox, is_spam,
                       is_starred, is_sent, is_draft, is_archived, snooze_until);
        "#,
    )?;
    if !conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('spam_origins') WHERE name='thread_id')",
        [], |r| r.get::<_, bool>(0),
    )? {
        conn.execute_batch("ALTER TABLE spam_origins ADD COLUMN thread_id TEXT;")?;
    }
    // Existing handoffs have no server receipt. Zero denotes an unknown bound.
    for column in ["target_epoch", "min_uid", "target_uid", "ambiguous"] {
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('imap_folder_moves') WHERE name=?1)",
            [column], |r| r.get::<_, bool>(0),
        )? {
            conn.execute_batch(&format!("ALTER TABLE imap_folder_moves ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"))?;
        }
    }
    // Builds made while drafts learned to sync have these tables without the newer columns.
    for (table, column) in [("draft_uploads", "original"), ("draft_cleanup", "original"), ("draft_sync_state", "refused")] {
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            [table, column], |r| r.get::<_, bool>(0),
        )? {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"))?;
        }
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_spam_origins_thread ON spam_origins(thread_id);")?;
    // Set while an ended reminder keeps a conversation in the Inbox whose mail lies elsewhere.
    if !conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name='reminded')",
        [], |r| r.get::<_, bool>(0),
    )? {
        conn.execute_batch("ALTER TABLE threads ADD COLUMN reminded INTEGER NOT NULL DEFAULT 0;")?;
    }
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 1 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE search_keys (
                 id INTEGER PRIMARY KEY, message_id TEXT NOT NULL UNIQUE
                 REFERENCES messages(id) ON DELETE CASCADE
             );
             INSERT OR IGNORE INTO search_keys(id,message_id)
                 SELECT s.rowid,s.message_id FROM message_search s JOIN messages m ON m.id=s.message_id
                 ORDER BY s.rowid DESC;
             DELETE FROM message_search WHERE rowid NOT IN (SELECT id FROM search_keys);
             DELETE FROM message_references WHERE thread_id IN (SELECT thread_id FROM messages WHERE remote_uid IS NOT NULL);
             INSERT OR IGNORE INTO message_references(account_id, reference_id, thread_id)
                 SELECT account_id, trim(rfc_message_id,'<>'), thread_id FROM messages
                 WHERE remote_uid IS NULL AND rfc_message_id != '';
             DELETE FROM security_analyses WHERE message_id IN (SELECT id FROM messages WHERE remote_uid IS NOT NULL);
             CREATE TRIGGER remove_search_row AFTER DELETE ON search_keys BEGIN
                 DELETE FROM message_search WHERE rowid=old.id;
             END;
             CREATE TRIGGER remove_thread_refs AFTER DELETE ON threads BEGIN
                 DELETE FROM message_references WHERE thread_id=old.id;
             END;
             DELETE FROM threads WHERE NOT EXISTS (SELECT 1 FROM messages WHERE thread_id=threads.id);
             UPDATE folders SET uid_next=0 WHERE uid_validity>0;
             DELETE FROM sync_state WHERE scope='gmail_history' OR scope LIKE 'graph_delta:%';
             UPDATE kv_settings SET value_json=json_set(value_json,'$.autoAnalyzePhishing',json('false'))
               WHERE key='ai_config' AND json_valid(value_json);
             PRAGMA user_version=1;"
        )?;
        tx.commit()?;
    }
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 2 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(
            "ALTER TABLE messages ADD COLUMN reply_to_json TEXT;
             UPDATE folders SET uid_next=0 WHERE uid_validity>0;
             DELETE FROM sync_state WHERE scope IN ('gmail_history','gmail_baseline') OR scope LIKE 'graph_delta:%';
             PRAGMA user_version=2;"
        )?;
        tx.commit()?;
    }
    upgrade_to_v5(conn)?;
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 6 {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 6 {
            // Archiving on a server without an archive folder used to stop before any mail
            // moved. Waftmail now creates the folder, so those paused archives run once more.
            tx.execute(
                "UPDATE pending_ops SET state='pending', next_attempt_at=0
                 WHERE state='review' AND last_error=?1
                   AND json_extract(payload_json, '$.action')='archive'",
                ["无法确认唯一的系统文件夹，移动已暂停。"],
            )?;
            tx.pragma_update(None, "user_version", 6)?;
        }
        tx.commit()?;
    }
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 7 {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 7 {
            // What the optional decision model (or a local rule) concluded about a message:
            // its category, how likely it needs a reply, and anything that looks like
            // phishing. The two thread columns repeat the conclusion for the conversation's
            // latest incoming message so the list can filter on it. Nothing is stored here
            // while the decision model is off.
            // Each part is added only where it is missing, so the step can run again over a
            // database that already has some of it.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS message_triage (
                     message_id TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                     body_version INTEGER NOT NULL,
                     source TEXT NOT NULL,
                     category TEXT,
                     category_p REAL,
                     reply_p REAL,
                     phishing_json TEXT,
                     decided_at INTEGER NOT NULL
                 ) WITHOUT ROWID;",
            )?;
            for (column, kind) in [("triage_category", "TEXT"), ("triage_reply", "REAL")] {
                let present: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name=?1)",
                    [column],
                    |r| r.get(0),
                )?;
                if !present {
                    tx.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {column} {kind};"))?;
                }
            }
            tx.pragma_update(None, "user_version", 7)?;
        }
        tx.commit()?;
    }
    upgrade_to_v8(conn)?;
    upgrade_to_v9(conn)?;
    upgrade_to_v10(conn)?;
    upgrade_to_v11(conn)?;
    upgrade_to_v12(conn)?;
    upgrade_to_v13(conn)?;
    upgrade_to_v14(conn)?;
    repair_folder_flags(conn)?;
    ensure_perf_aux_schema(conn)?;
    revalidate_cached_otp(conn)
}

// Older versions put drafts in the Inbox when clearing spam. A received
// message in the same conversation can legitimately keep it in both lists.
fn repair_folder_flags(conn: &Connection) -> rusqlite::Result<()> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // Older versions could leave trashed messages hidden from both views.
    if tx.execute(
        "INSERT OR IGNORE INTO kv_settings(key,value_json) VALUES('trash_spam_repaired_v1','1')", []
    )? != 0 {
        tx.execute_batch(
            "UPDATE messages SET is_spam=0 WHERE is_trash=1 AND is_spam=1;
             UPDATE threads SET is_spam=0 WHERE is_trash=1 AND is_spam=1;",
        )?;
    }
    if tx.execute(
        "INSERT OR IGNORE INTO kv_settings(key,value_json) VALUES('draft_inbox_repaired_v1','1')", []
    )? != 0 {
        tx.execute_batch(
            "UPDATE messages SET in_inbox=0 WHERE is_draft=1 AND in_inbox=1;
             UPDATE threads SET in_inbox=0 WHERE is_draft=1 AND in_inbox=1
               AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.thread_id=threads.id
                   AND m.in_inbox=1 AND m.is_spam=0 AND m.is_trash=0);",
        )?;
    }
    tx.commit()
}

fn ensure_perf_aux_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_security_verdict
             ON security_analyses(message_id, risk_level, score);
         CREATE TABLE IF NOT EXISTS account_sent_recipients (
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             email TEXT NOT NULL,
             message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
             PRIMARY KEY (account_id, email, message_id)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_sent_recipients_msg
             ON account_sent_recipients(message_id);
         CREATE TABLE IF NOT EXISTS gmail_body_sizes (
             body_id BLOB PRIMARY KEY NOT NULL REFERENCES gmail_message_bodies(id) ON DELETE CASCADE,
             body_bytes INTEGER NOT NULL
         ) WITHOUT ROWID;
         -- Where a message was before it went to the Trash, so restoring can put it back.
         -- Keyed by Message-ID and not by the message row: moving mail on an IMAP server
         -- replaces the row, and the conversation with it.
         CREATE TABLE IF NOT EXISTS trash_origins (
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             rfc_message_id TEXT NOT NULL,
             thread_id TEXT NOT NULL,
             folder_id TEXT NOT NULL,
             in_inbox INTEGER NOT NULL,
             was_archived INTEGER NOT NULL,
             trashed_at INTEGER NOT NULL,
             PRIMARY KEY (account_id, rfc_message_id, folder_id)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_trash_origins_expiry ON trash_origins(trashed_at);
         CREATE INDEX IF NOT EXISTS idx_trash_origins_thread ON trash_origins(thread_id);
         -- Where an IMAP conversation just archived was, so 撤销 still finds it once the
         -- server has moved it: the move replaces the rows, and the conversation with them.
         CREATE TABLE IF NOT EXISTS archive_origins (
             thread_id TEXT NOT NULL,
             folder_id TEXT NOT NULL,
             remote_uid INTEGER NOT NULL,
             uid_validity INTEGER NOT NULL,
             account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
             rfc_message_id TEXT NOT NULL,
             archived_at INTEGER NOT NULL,
             PRIMARY KEY (thread_id, folder_id, remote_uid)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_archive_origins_expiry ON archive_origins(archived_at);
         CREATE INDEX IF NOT EXISTS idx_archive_origins_account ON archive_origins(account_id);
         CREATE INDEX IF NOT EXISTS idx_archive_origins_rfc ON archive_origins(account_id,rfc_message_id);
         -- Local and API messages keep their primary key through a move.
         CREATE TABLE IF NOT EXISTS archive_positions (
             message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
             folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
             was_sent INTEGER NOT NULL,
             was_draft INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )?;

    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // Older clients used archive_origins for every kind of move. Only actual
    // archive notes can be consumed by the archive-specific return path.
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('archive_origins') WHERE name='moved_to')",
        [], |r| r.get::<_, bool>(0),
    )? {
        tx.execute("DELETE FROM archive_origins WHERE moved_to<>'archive'", [])?;
        // A chained legacy move names its previous destination by Message-ID
        // alone. Its original UID is no longer a safe target for replay.
        tx.execute(
            "UPDATE pending_ops SET state='review',last_error=?1
             WHERE queue='mutation' AND state IN ('pending','failed')
               AND json_array_length(payload_json,'$.moved')>0",
            [crate::mail::imap::MOVED_UID_MISSING],
        )?;
    }
    // A return note outlives the transient IMAP source row. All return
    // paths need the same mailbox version, exact UID or lower bound.
    for table in ["trash_origins", "archive_origins", "spam_origins", "mailbox_returns"] {
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='target_folder_id')",
            [table], |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN target_folder_id TEXT;
                 ALTER TABLE {table} ADD COLUMN target_epoch INTEGER;
                 ALTER TABLE {table} ADD COLUMN target_uid INTEGER;
                 ALTER TABLE {table} ADD COLUMN min_uid INTEGER;"
            ))?;
        }
    }
    let marked = tx.execute(
        "INSERT OR IGNORE INTO kv_settings (key, value_json) VALUES ('perf_aux_tables_v1', '1')",
        [],
    )?;
    if marked == 1 {
        tx.execute_batch(
            "INSERT OR IGNORE INTO gmail_body_sizes(body_id, body_bytes)
             SELECT id, length(CAST(html AS BLOB)) + length(CAST(text AS BLOB))
             FROM gmail_message_bodies;

             INSERT OR IGNORE INTO account_sent_recipients(account_id, email, message_id)
             SELECT m.account_id, lower(trim(json_extract(r.value, '$.email'))), m.id
             FROM messages m, json_each(m.to_json) AS r
             WHERE m.is_sent = 1 AND m.is_draft = 0 AND json_valid(m.to_json)
               AND trim(COALESCE(json_extract(r.value, '$.email'), '')) != '';",
        )?;
    }
    tx.commit()
}

/// To-dos the user writes themselves belong to no message. The table is rebuilt once with
/// `message_id` optional, an account for to-dos without a message, and when each was added.
/// Every existing to-do is copied over as it is, in the same order.
fn upgrade_to_v14(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 14 {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? < 14 {
        let rebuilt = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('mail_todos') WHERE name='created_at')",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !rebuilt {
            tx.execute_batch(
                "CREATE TABLE mail_todos_v14 (
                     id TEXT PRIMARY KEY NOT NULL,
                     message_id TEXT REFERENCES mail_todo_scans(message_id) ON DELETE CASCADE,
                     account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
                     title TEXT NOT NULL,
                     due_on TEXT,
                     completed INTEGER NOT NULL DEFAULT 0,
                     created_at INTEGER
                 );
                 INSERT INTO mail_todos_v14(rowid,id,message_id,title,due_on,completed)
                     SELECT rowid,id,message_id,title,due_on,completed FROM mail_todos;
                 DROP TABLE mail_todos;
                 ALTER TABLE mail_todos_v14 RENAME TO mail_todos;
                 CREATE INDEX IF NOT EXISTS idx_mail_todos_message ON mail_todos(message_id);",
            )?;
        }
        tx.pragma_update(None, "user_version", 14)?;
    }
    tx.commit()
}

fn upgrade_to_v13(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 13 {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? < 13 {
        let present = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('folders') WHERE name='display_path_json')",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !present {
            tx.execute_batch("ALTER TABLE folders ADD COLUMN display_path_json TEXT;")?;
        }
        tx.pragma_update(None, "user_version", 13)?;
    }
    tx.commit()
}

fn upgrade_to_v12(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 12 {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? < 12 {
        for (table, column) in [
            ("messages", "is_answered"),
            ("messages", "answered_here"),
            ("threads", "is_answered"),
        ] {
            let present = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                params![table, column],
                |row| row.get::<_, bool>(0),
            )?;
            if !present {
                tx.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0;"
                ))?;
            }
        }
        // Read FLAGS once for existing IMAP messages, using their existing UIDs and bodies.
        tx.execute("DELETE FROM sync_state WHERE scope LIKE 'imap_snapshot:%'", [])?;
        tx.pragma_update(None, "user_version", 12)?;
    }
    tx.commit()
}

fn upgrade_to_v11(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 11 {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS address_book (
             email TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL
         ) WITHOUT ROWID;
         PRAGMA user_version=11;",
    )?;
    tx.commit()
}

fn upgrade_to_v10(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 10 {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS gmail_message_bodies (
             id BLOB PRIMARY KEY, html TEXT NOT NULL, text TEXT NOT NULL
         ) WITHOUT ROWID;",
    )?;
    for (column, definition) in [("shared_body_id", "BLOB"), ("evicted", "INTEGER NOT NULL DEFAULT 0")] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('message_bodies') WHERE name=?1)", [column], |r| r.get(0),
        )?;
        if !exists {
            tx.execute_batch(&format!("ALTER TABLE message_bodies ADD COLUMN {column} {definition}"))?;
        }
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_message_bodies_shared ON message_bodies(shared_body_id) WHERE shared_body_id IS NOT NULL;
         CREATE TRIGGER IF NOT EXISTS release_deleted_gmail_body AFTER DELETE ON message_bodies
            WHEN OLD.shared_body_id IS NOT NULL BEGIN
            DELETE FROM gmail_message_bodies WHERE id=OLD.shared_body_id
               AND NOT EXISTS(SELECT 1 FROM message_bodies WHERE shared_body_id=OLD.shared_body_id);
         END;
         CREATE TRIGGER IF NOT EXISTS release_updated_gmail_body AFTER UPDATE OF shared_body_id ON message_bodies
            WHEN OLD.shared_body_id IS NOT NULL AND NEW.shared_body_id IS NOT OLD.shared_body_id BEGIN
            DELETE FROM gmail_message_bodies WHERE id=OLD.shared_body_id
               AND NOT EXISTS(SELECT 1 FROM message_bodies WHERE shared_body_id=OLD.shared_body_id);
         END;
         PRAGMA user_version=10;",
    )?;
    tx.commit()
}

fn upgrade_to_v9(conn: &Connection) -> rusqlite::Result<()> {
    if conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 9 {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 9 {
        for (column, default) in [("is_system", 0), ("is_hidden", 0), ("is_present", 1)] {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('folders') WHERE name=?1)",
                [column], |row| row.get(0),
            )?;
            if !exists {
                tx.execute_batch(&format!("ALTER TABLE folders ADD COLUMN {column} INTEGER NOT NULL DEFAULT {default};"))?;
            }
        }
        tx.execute_batch(
            "UPDATE folders SET is_system=1 WHERE role!='label'
               OR (account_id IN (SELECT id FROM accounts WHERE provider='gmail')
                 AND (lower(remote_name) GLOB '[[]gmail]/*'
                   OR lower(remote_name) GLOB '[[]googlemail]/*'
                   OR lower(remote_name) GLOB '[[]google mail]/*'));
             PRAGMA user_version=9;",
        )?;
    }
    tx.commit()
}

fn upgrade_to_v8(conn: &Connection) -> rusqlite::Result<()> {
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? >= 8 {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 8 {
        for (column, kind) in [("last_sent_message_id", "TEXT"), ("last_sent_date", "INTEGER")] {
            let present: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name=?1)",
                [column],
                |row| row.get(0),
            )?;
            if !present {
                tx.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {column} {kind};"))?;
            }
        }
        let has_baseline: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('accounts') WHERE name='decision_baseline_at')",
            [], |row| row.get(0),
        )?;
        if !has_baseline {
            tx.execute_batch(
                "ALTER TABLE accounts ADD COLUMN decision_baseline_at INTEGER;
                 UPDATE accounts SET decision_baseline_at=last_synced_at;",
            )?;
        }
        tx.execute_batch(
            "UPDATE threads SET last_sent_message_id=(
                 SELECT id FROM messages m WHERE m.thread_id=threads.id AND m.is_sent=1
                   AND m.is_draft=0 AND m.is_trash=0 AND m.is_spam=0
                 ORDER BY m.date DESC, m.rowid DESC LIMIT 1
             ) WHERE is_sent=1;
             UPDATE threads SET last_sent_date=(SELECT date FROM messages m WHERE m.id=last_sent_message_id),
                 is_sent=last_sent_message_id IS NOT NULL WHERE is_sent=1;
             CREATE INDEX IF NOT EXISTS idx_threads_sent_date ON threads(last_sent_date DESC,id DESC)
                 WHERE is_sent=1 AND is_trash=0;
             CREATE INDEX IF NOT EXISTS idx_threads_sent_account ON threads(account_id,last_sent_date DESC,id DESC)
                 WHERE is_sent=1 AND is_trash=0;
             UPDATE attachments SET filename=CASE WHEN filename IN ('','attachment','attachment.bin')
                 THEN 'message.eml' ELSE filename || '.eml' END
                 WHERE lower(mime_type)='message/rfc822' AND lower(filename) NOT LIKE '%.eml';
             INSERT OR IGNORE INTO kv_settings(key,value_json)
                 VALUES('decision_auto_since',CAST(unixepoch('subsec')*1000 AS INTEGER));
             PRAGMA user_version=8;",
        )?;
    }
    tx.commit()
}

fn upgrade_to_v5(conn: &Connection) -> rusqlite::Result<()> {
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? >= 5 {
        return Ok(());
    }
    // Keep these steps atomic so an interrupted upgrade retains its starting version.
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let version = tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?;
    if version >= 5 {
        return Ok(());
    }
    if version < 3 {
        tx.execute_batch(
            "ALTER TABLE message_bodies ADD COLUMN body_version INTEGER NOT NULL DEFAULT 1;
             CREATE INDEX IF NOT EXISTS idx_messages_spam ON messages(account_id, thread_id)
               WHERE is_spam=1 AND is_trash=0;",
        )?;
    }
    if version < 4 {
        // Older MIME imports kept just the first display part. Keep cached mail available
        // while sync retrieves the complete parts. Each successful write retires its entry.
        tx.execute_batch(
            "INSERT OR IGNORE INTO pending_body_refresh SELECT id FROM messages
               WHERE remote_uid IS NOT NULL OR instr(id, account_id || ':gmail:')=1;
             UPDATE folders SET uid_next=0 WHERE uid_validity>0;
             DELETE FROM sync_state WHERE scope LIKE 'graph_delta:%';",
        )?;
    }
    if version >= 3 {
        // The old v3 migration forced global blocking with no record of the user's choice.
        tx.execute(
            "UPDATE kv_settings
             SET value_json=json_set(value_json, '$.blockRemoteImages', json('false'))
             WHERE key='app_settings'
               AND CASE WHEN json_valid(value_json)
                   THEN json_type(value_json, '$.blockRemoteImages')='true' ELSE 0 END",
            [],
        )?;
    }
    tx.pragma_update(None, "user_version", 5)?;
    tx.commit()
}

fn revalidate_cached_otp(conn: &Connection) -> rusqlite::Result<()> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let needs_refresh = tx.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES ('otp_ruleset_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json
         WHERE CAST(kv_settings.value_json AS INTEGER) < ?1",
        [OTP_RULESET_VERSION],
    )?;
    if needs_refresh == 0 {
        return tx.commit();
    }

    let mut changed = Vec::new();
    {
        let mut select = tx.prepare(
            "SELECT m.id, m.otp_code, m.subject, COALESCE(b.text, '')
             FROM messages m LEFT JOIN message_bodies b ON b.message_id = m.id
             WHERE m.otp_code IS NOT NULL",
        )?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            let old_code: String = row.get(1)?;
            let subject: String = row.get(2)?;
            let body: String = row.get(3)?;
            let code = extract_otp_code(&subject, &body);
            if code.as_deref() != Some(old_code.as_str()) {
                changed.push((row.get::<_, String>(0)?, code));
            }
        }
    }
    {
        let mut update = tx.prepare("UPDATE messages SET otp_code = ?2 WHERE id = ?1")?;
        for (id, code) in changed {
            update.execute(params![id, code])?;
        }
    }
    // Match the thread summary's latest-code and spam rules.
    tx.execute(
        &format!("UPDATE threads AS t SET otp_code = {LATEST_THREAD_OTP} WHERE t.otp_code IS NOT NULL"),
        [],
    )?;
    tx.commit()
}
