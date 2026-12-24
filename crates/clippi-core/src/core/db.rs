//! Database persistence for clipboard items

use crate::core::cache_cleanup::{
    CleanupSyncScope, ClearClipboardResult, ConfirmedStaleItem, DeleteItemsResult,
    StaleItemCandidate,
};
use crate::core::filters::ClipboardFilters;
use crate::core::html_text::FRAGMENT_MARKER;
use crate::core::types::{
    ClipboardItem, ContentType, FileData, TagInfo, LIST_RICH_AUX_LIMIT, LIST_RICH_HTML_LIMIT,
};
use rusqlite::{params, Connection, OptionalExtension, Result as SqlResult};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

/// Statistics returned by [`Database::merge_from`].
#[derive(Debug, Default)]
pub struct MergeStats {
    pub items_added: usize,
    pub items_updated: usize,
    pub tags_added: usize,
    pub tags_updated: usize,
}

/// Titlebar filter availability + clearable count, loaded in a single
/// database round trip (previously two EXISTS + two COUNT queries).
#[derive(Debug, Clone, Copy, Default)]
pub struct TitlebarStats {
    pub has_hotkey_items: bool,
    pub has_favorite_items: bool,
    pub clearable_history_count: u32,
}

pub struct Database {
    conn: Connection,
    source_app_cache: RefCell<Option<SourceAppCache>>,
    titlebar_stats_cache: RefCell<Option<TitlebarStatsCache>>,
}

struct SourceAppCache {
    revision: (u64, i64),
    apps: Arc<SourceApps>,
}

/// Cached [`TitlebarStats`] keyed by the [`Database::change_revision`] it was
/// computed from. The aggregate only depends on the table contents, so it can
/// be reused for as long as no write has landed.
struct TitlebarStatsCache {
    revision: (u64, i64),
    stats: TitlebarStats,
}

// Cache misses of [`Database::load_titlebar_stats`], per thread. Test-only so
// the cache test can tell a served-from-cache read from a re-query without
// exposing internals to production callers.
#[cfg(test)]
thread_local! {
    static TITLEBAR_STATS_QUERIES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
struct SourceApps {
    names: Vec<String>,
    icons: HashMap<String, std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrunedClipboardItem {
    pub id: i64,
    pub content_hash: u64,
    pub content_type: ContentType,
    pub is_favorite: bool,
    pub custom_hotkey: String,
    pub file_data: String,
}

const SOURCE_APP_ICON_INLINE_LIMIT: usize = 256 * 1024;
/// How many ids one tag query binds at a time.
///
/// SQLite's `MAX_VARIABLE_NUMBER` defaults to 32766 and rejects the whole
/// statement above it, so a page-wide `IN (?,?…)` silently broke list loading
/// once a page exceeded that many rows (32,767 items reproduced it). Batching
/// keeps every statement far below the limit regardless of history size.
const TAG_QUERY_BATCH: usize = 8_000;

const LIST_FULL_TEXT_LIMIT: usize = 8192;
const LIST_NOTE_LIMIT: usize = 2048;

/// Upper bound for a sane consecutive-missing observation count. Values
/// outside `0..=MAX` (e.g. a corrupt negative i64 cast to u32) are treated
/// as no history at all so they can never satisfy the delete threshold.
const STALE_OBSERVATION_COUNT_MAX: i64 = 1_000;

/// Predicate matching the rows that automatic history maintenance may delete:
/// the retention window, the item limit, and the stale-item cleanup all use
/// it. Pinned items, favorites, tagged items, noted items, and items with a
/// custom hotkey are user-curated — they neither count toward `max_items` nor
/// expire nor get reclaimed when their source disappears, so curating an item
/// is what makes it permanent.
const MAINTENANCE_DELETABLE_PREDICATE: &str = "meta_type != 'transfer' \
     AND pinned = 0 \
     AND is_favorite = 0 \
     AND custom_hotkey = '' \
     AND note = '' \
     AND NOT EXISTS ( \
         SELECT 1 FROM item_tags WHERE item_tags.item_id = clipboard_items.id \
     )";

/// How many rows the history limit may delete.
///
/// `created_at >= ''` is a deliberate, always-true range predicate (the column
/// is `TEXT NOT NULL`): it makes SQLite drive the count from `idx_deletable`
/// instead of scanning the wide item rows. Without it the planner prefers a
/// table scan or the near-useless `is_favorite` index, and this query runs on
/// the UI thread after every capture once the user has set `max_items`.
fn prune_deletable_count_sql() -> String {
    format!(
        "SELECT COUNT(*) FROM clipboard_items WHERE {MAINTENANCE_DELETABLE_PREDICATE} \
         AND created_at >= ''"
    )
}

/// The titlebar aggregate, served by the v12 indexes.
///
/// `MAX(custom_hotkey <> '')` used to scan every row; the two flags are
/// `EXISTS` probes that stop at the first matching entry of a tiny partial
/// index. The count is the same value as the old `count_clipboard_items()`
/// (transfer rows excluded), read from a narrow covering index.
const TITLEBAR_STATS_SQL: &str = "SELECT
        EXISTS(SELECT 1 FROM clipboard_items WHERE custom_hotkey <> ''),
        EXISTS(SELECT 1 FROM clipboard_items WHERE is_favorite = 1),
        (SELECT COUNT(*) FROM clipboard_items WHERE meta_type != 'transfer')
     ";

/// Predicate selecting the rows a "clear clipboard history" call deletes.
/// Each `include_*` flag turns one protection off instead of deleting that
/// category by default, so favorites, tagged items, and noted items survive
/// unless the user opts in. Pinned items are protected unconditionally: the
/// bulletproof intent of a pin is "keep this", so clearing is never allowed to
/// discard one without an explicit unpin first.
const CLEAR_HISTORY_SELECTION_PREDICATE: &str = "meta_type != 'transfer' \
     AND pinned = 0 \
     AND (?1 OR is_favorite = 0) \
     AND (?2 OR NOT EXISTS ( \
         SELECT 1 FROM item_tags WHERE item_tags.item_id = clipboard_items.id \
     )) \
     AND (?3 OR note = '')";

pub fn legacy_tag_uid(name: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("clippi-tag:{name}").as_bytes(),
    )
    .to_string()
}

fn new_tag_uid() -> String {
    Uuid::new_v4().to_string()
}

fn source_app_icon_cache_key(app_name: &str) -> Option<String> {
    let safe: String = app_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    (!safe.is_empty()).then_some(format!("icons/{safe}"))
}

fn file_icon_cache_key(file_path: &str, is_dir: bool) -> String {
    let ext_lower = std::path::Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_else(|| "file".to_string());

    if crate::platform::source::extension_has_embedded_icon(&ext_lower) {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        file_path.hash(&mut hasher);
        format!("file_icons/{ext_lower}_{:016x}", hasher.finish())
    } else if is_dir {
        "file_icons/folder".to_string()
    } else {
        format!("file_icons/{ext_lower}")
    }
}

fn item_select_columns() -> String {
    item_select_columns_with_icon(true)
}

/// Full-payload column list for callers that only *scan* rows.
///
/// The keyword search reads up to [`crate::state::app`]'s scan limit rows per
/// keystroke just to decide whether each one matches. Nothing on that path
/// looks at `source_app_icon`, and the inline icon (a base64 PNG, capped at
/// [`SOURCE_APP_ICON_INLINE_LIMIT`] per row) is the largest field it would
/// otherwise drag along for every scanned row. The column is kept in place —
/// [`row_to_item`] reads by position — but resolved to an empty string;
/// survivors get their icon back through [`Database::fill_source_app_icons`].
fn item_scan_columns() -> String {
    item_select_columns_with_icon(false)
}

fn item_select_columns_with_icon(inline_icon: bool) -> String {
    let icon = if inline_icon {
        format!(
            "CASE WHEN length(source_app_icon) <= {SOURCE_APP_ICON_INLINE_LIMIT} THEN source_app_icon ELSE '' END"
        )
    } else {
        "''".to_string()
    };
    format!(
        "id, content_type, full_text, content_hash, created_at, updated_at, image_path, rich_data, file_data, is_favorite, note, source_app_name, {icon}, image_width, image_height, size, meta_type, custom_hotkey, custom_hotkey_format, existence_observed_at, pinned"
    )
}

fn list_item_select_columns() -> String {
    // Word/WPS/Excel bury `<!--StartFragment-->` behind tens of KB of Office
    // XML, so cutting the html from the front would keep metadata only and the
    // card would render nothing. An overflowing payload whose fragment sits
    // past half the budget is cut from the fragment instead; anything else
    // keeps the document head, which carries the embedded stylesheet.
    // `html_text::preview_html` applies the same rule to the in-memory
    // previews of keyword pages; keep both sides in lockstep.
    let html = "coalesce(json_extract(rich_data, '$.html'), '')";
    // `instr` is 1-based, so `instr - 1` is the character count before the
    // marker and the comparison matches `preview_start_offset`'s `> reserve`
    // exactly. Without the correction a head of exactly half the budget would
    // be anchored in SQL and kept in Rust.
    let html_preview = format!(
        "CASE \
         WHEN length({html}) > {LIST_RICH_HTML_LIMIT} \
              AND instr({html}, '{FRAGMENT_MARKER}') - 1 > {head_reserve} \
         THEN substr({html}, instr({html}, '{FRAGMENT_MARKER}'), {LIST_RICH_HTML_LIMIT}) \
         ELSE substr({html}, 1, {LIST_RICH_HTML_LIMIT}) END",
        head_reserve = LIST_RICH_HTML_LIMIT / 2
    );
    format!(
        "id, content_type, substr(full_text, 1, {LIST_FULL_TEXT_LIMIT}), content_hash, created_at, updated_at, image_path,
         CASE
             WHEN list_preview_len = length(cast(rich_data AS BLOB)) THEN list_preview
             WHEN rich_data = '' OR NOT json_valid(rich_data) THEN ''
             ELSE json_object(
                 'has_links', json(CASE json_extract(rich_data, '$.has_links') WHEN 1 THEN 'true' WHEN 0 THEN 'false' ELSE 'null' END),
                 'html', NULLIF({html_preview}, ''),
                 'rtf', NULLIF(substr(coalesce(json_extract(rich_data, '$.rtf'), ''), 1, {LIST_RICH_HTML_LIMIT}), ''),
                 'ocr_text', NULLIF(substr(coalesce(json_extract(rich_data, '$.ocr_text'), ''), 1, {LIST_RICH_AUX_LIMIT}), ''),
                 'qr_text', NULLIF(substr(coalesce(json_extract(rich_data, '$.qr_text'), ''), 1, {LIST_RICH_AUX_LIMIT}), ''),
                 'page_title', NULLIF(substr(coalesce(json_extract(rich_data, '$.page_title'), ''), 1, {LIST_RICH_AUX_LIMIT}), ''),
                 'drive_label', NULLIF(substr(coalesce(json_extract(rich_data, '$.drive_label'), ''), 1, {LIST_RICH_AUX_LIMIT}), ''),
                 'remote_host', NULLIF(substr(coalesce(json_extract(rich_data, '$.remote_host'), ''), 1, {LIST_RICH_AUX_LIMIT}), '')
             )
         END,
         file_data, is_favorite, substr(note, 1, {LIST_NOTE_LIMIT}), source_app_name, CASE WHEN length(source_app_icon) <= {SOURCE_APP_ICON_INLINE_LIMIT} THEN source_app_icon ELSE '' END, image_width, image_height, size, meta_type, custom_hotkey, custom_hotkey_format, existence_observed_at, pinned"
    )
}

/// Connection-level pragmas shared by the UI connection and the job
/// connections.
///
/// - WAL keeps readers (lists, analysis jobs) from blocking the capture write.
/// - The page cache stays small (2 MB) on purpose: the app trims its working
///   set when it hides, so a large private cache would be reclaimed anyway.
/// - `mmap_size` maps up to 256 MB of the database read-only. Mapped reads skip
///   the page-cache copy that the keyword scan and the background cleanups pay
///   for: measured on a 20k-row / 207 MB history, one 1 600-row keyword scan
///   drops from 66 ms to 31 ms without growing the SQLite heap. SQLite ignores
///   the limit on filesystems that cannot map the file.
fn apply_connection_pragmas(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA cache_size = -2000;
         PRAGMA mmap_size = 268435456;
         PRAGMA foreign_keys = ON;",
    )
}

/// The bounded list preview stored next to `rich_data`, plus the byte length of
/// the payload it was derived from.
///
/// That length is the freshness stamp: the list projection only trusts
/// `list_preview` while it still equals `length(cast(rich_data AS BLOB))`. A
/// write path that forgets to refresh the preview (a future one, or a partial
/// one such as a merge) therefore degrades to the SQL projection instead of
/// rendering a stale card. Reading the payload just to measure it costs far
/// less than parsing it eleven times (see `list_item_select_columns`).
fn list_preview_columns(rich_data: &str) -> (String, i64) {
    let preview = if rich_data.is_empty() {
        String::new()
    } else {
        // Invalid JSON keeps the SQL guard's `''` behaviour; such rows are only
        // produced by legacy builds, never by a `RichData` write.
        match serde_json::from_str::<crate::core::types::RichData>(rich_data) {
            Ok(rich) => rich.list_preview_json(),
            Err(_) => String::new(),
        }
    };
    (preview, rich_data.len() as i64)
}

impl Database {
    /// The actual SQLite file, or None for an in-memory database.
    pub fn file_path(&self) -> Option<&str> {
        self.conn.path()
    }

    pub fn open(path: &str) -> SqlResult<Self> {
        let conn = Connection::open(path)?;
        // Wait up to 5s if the database is locked (e.g. previous process still exiting).
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        apply_connection_pragmas(&conn)?;
        let db = Self {
            conn,
            source_app_cache: RefCell::new(None),
            titlebar_stats_cache: RefCell::new(None),
        };
        db.init_schema()?;
        db.prune_oversized_source_icons()?;
        Ok(db)
    }

    /// Open a connection for a short-lived background job.
    ///
    /// Jobs (OCR, QR, link analysis, page-title fetch) run while `AppState`
    /// already holds the migrated schema, so they do not need to re-run the
    /// migration chain or the startup maintenance pass. `open()` used to do
    /// both for every job: `run_db_migrations` walks the whole migration list
    /// and the schema-repair checks, and `prune_oversized_source_icons` runs a
    /// full-table `UPDATE` (a write transaction) that serialises against the
    /// capture path. On a large history that turned "one background analysis"
    /// into a write-lock wait for the next clipboard capture.
    ///
    /// Only for databases the main window has already opened. A job never
    /// creates or upgrades a schema.
    pub fn open_for_job(path: &str) -> SqlResult<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        apply_connection_pragmas(&conn)?;
        Ok(Self {
            conn,
            source_app_cache: RefCell::new(None),
            titlebar_stats_cache: RefCell::new(None),
        })
    }

    /// Flush WAL to main database file before copy/migration.
    pub fn checkpoint(&self) -> SqlResult<()> {
        self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
    }

    /// A file copy requires a complete checkpoint, including its busy status.
    pub fn checkpoint_for_migration(&self) -> SqlResult<()> {
        let busy: i64 = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        if busy != 0 {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("database checkpoint did not complete".into()),
            ));
        }
        Ok(())
    }

    /// Fold the WAL back into the main file on a background thread.
    ///
    /// `wal_checkpoint(TRUNCATE)` waits for every reader to finish (the
    /// connection's `busy_timeout` bounds the wait) and touches the disk, so
    /// running it on the UI thread turns any concurrent reader — an analysis
    /// worker, the sync service — into a freeze. One user's log showed a 3.3 s
    /// `wm hide`, and the silent-start release runs the same code in the first
    /// seconds after launch. Hiding a window only needs the WAL folded back
    /// eventually, so this opens its own short-lived connection, never blocks
    /// the caller, and logs how long it took.
    ///
    /// Best-effort: a busy database is reported and left for the next attempt.
    /// `trim_working_set_after` only *requests* the working-set trim; the UI
    /// poll loop performs it after this thread has exited (see
    /// [`crate::platform::util::request_working_set_trim`]).
    pub fn spawn_background_checkpoint(
        db_path: &str,
        reason: &'static str,
        trim_working_set_after: bool,
    ) {
        let path = db_path.to_string();
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let result = {
                rusqlite::Connection::open(&path).and_then(|conn| {
                    // Short timeout: a hidden panel never needs the WAL folded
                    // back synchronously, and a long wait here just keeps this
                    // thread (and its memory) alive.
                    conn.busy_timeout(std::time::Duration::from_millis(500))?;
                    let mut statement = conn.prepare("PRAGMA wal_checkpoint(TRUNCATE);")?;
                    // `wal_checkpoint` reports contention in a result row
                    // (busy, log, checkpointed) instead of failing the call.
                    let (busy, log_frames, checkpointed): (i64, i64, i64) =
                        statement.query_row([], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })?;
                    if busy != 0 {
                        log::info!(
                            "db checkpoint busy reason={reason} (readers active; log={log_frames} checkpointed={checkpointed})"
                        );
                    }
                    Ok(())
                })
            };
            let elapsed = started.elapsed().as_millis();
            match result {
                Ok(()) => log::info!("db checkpoint done reason={reason} ms={elapsed}"),
                Err(error) => {
                    log::warn!("db checkpoint failed reason={reason} ms={elapsed} err={error}")
                }
            }
            if trim_working_set_after {
                // Deferred to the UI thread deliberately: trimming from inside
                // this thread keeps its own stack and buffers in the working
                // set, which leaves the process a few MB higher than it needs
                // to be.
                crate::platform::util::request_working_set_trim();
            }
        });
    }

    fn init_schema(&self) -> SqlResult<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS clipboard_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content_type TEXT NOT NULL DEFAULT 'text',
                full_text TEXT NOT NULL,
                content_hash INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                image_path TEXT NOT NULL DEFAULT '',
                rich_data TEXT NOT NULL DEFAULT '',
                file_data TEXT NOT NULL DEFAULT '',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                note TEXT NOT NULL DEFAULT '',
                source_app_name TEXT NOT NULL DEFAULT '',
                source_app_icon TEXT NOT NULL DEFAULT '',
                image_width INTEGER NOT NULL DEFAULT 0,
                image_height INTEGER NOT NULL DEFAULT 0,
                size INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_hash ON clipboard_items(content_hash);
            CREATE INDEX IF NOT EXISTS idx_updated ON clipboard_items(updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_created ON clipboard_items(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_content_type ON clipboard_items(content_type);",
        )?;
        // --- Tags tables ---
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tags (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                uid TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL UNIQUE,
                color TEXT NOT NULL DEFAULT '',
                updated_at TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS item_tags (
                tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
                used_at TEXT NOT NULL,
                PRIMARY KEY (tag_id, item_id)
            );
            CREATE INDEX IF NOT EXISTS idx_item_tags_item ON item_tags(item_id);
            CREATE INDEX IF NOT EXISTS idx_item_tags_tag ON item_tags(tag_id);",
        )?;
        // Tombstone tables for sync deletion propagation
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS deleted_items (
                content_hash INTEGER NOT NULL,
                deleted_at TEXT NOT NULL,
                device_name TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_del_items_hash ON deleted_items(content_hash);
            CREATE INDEX IF NOT EXISTS idx_del_items_at ON deleted_items(deleted_at);
            CREATE TABLE IF NOT EXISTS deleted_tags (
                uid TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                deleted_at TEXT NOT NULL,
                device_name TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_del_tags_name ON deleted_tags(name);
            CREATE INDEX IF NOT EXISTS idx_del_tags_at ON deleted_tags(deleted_at);
            CREATE TABLE IF NOT EXISTS unfavorited_items (
                content_hash INTEGER NOT NULL,
                unfavorited_at TEXT NOT NULL,
                device_name TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_uf_items_hash ON unfavorited_items(content_hash);
            CREATE INDEX IF NOT EXISTS idx_uf_items_at ON unfavorited_items(unfavorited_at);",
        )?;

        // Local-only stale-item observation state (never synced).
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS stale_item_observations (
                item_id INTEGER PRIMARY KEY REFERENCES clipboard_items(id) ON DELETE CASCADE,
                content_hash INTEGER NOT NULL,
                item_updated_at TEXT NOT NULL,
                first_missing_at TEXT NOT NULL DEFAULT '',
                last_checked_at TEXT NOT NULL DEFAULT '',
                consecutive_missing_count INTEGER NOT NULL DEFAULT 0,
                last_status TEXT NOT NULL DEFAULT '',
                last_reason TEXT NOT NULL DEFAULT ''
            );",
        )?;

        crate::core::migration::run_db_migrations(&self.conn)?;
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_source_app ON clipboard_items(source_app_name);",
        )?;
        Ok(())
    }

    fn prune_oversized_source_icons(&self) -> SqlResult<()> {
        // Most startups have nothing to clean. The UPDATE would still open a
        // write transaction for every launch; probe first, then write only
        // when a matching row exists. The probe is a cheap scan (partial index
        // material is not worth a schema change), the write is not.
        let has_oversized: i64 = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM clipboard_items
                           WHERE length(source_app_icon) > ?1 LIMIT 1)",
            params![SOURCE_APP_ICON_INLINE_LIMIT as i64],
            |row| row.get(0),
        )?;
        if has_oversized == 0 {
            return Ok(());
        }
        let changed = self.conn.execute(
            "UPDATE clipboard_items SET source_app_icon = ''
             WHERE length(source_app_icon) > ?1",
            params![SOURCE_APP_ICON_INLINE_LIMIT as i64],
        )?;
        if changed > 0 {
            log::info!("Cleared {changed} oversized source app icon(s)");
        }
        Ok(())
    }

    pub fn upsert(&self, item: &ClipboardItem) -> SqlResult<()> {
        // A local clipboard capture always ends any sync-pending state: the
        // item now exists locally with a real captured path. (Sync merge uses
        // insert_sync_item_raw / update_sync_item instead and is unaffected.)
        //
        // One statement, not UPDATE-then-INSERT: `content_hash` is unique
        // since v14, so ON CONFLICT removes the window where two writers both
        // saw "no row" and inserted duplicates.
        let (list_preview, list_preview_len) = list_preview_columns(&item.rich_data);
        self.conn.execute(
            "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, image_path, rich_data, file_data, source_app_name, source_app_icon, image_width, image_height, size, meta_type, existence_observed_at, list_preview, list_preview_len)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(content_hash) WHERE meta_type != 'transfer' DO UPDATE SET
                 updated_at = excluded.updated_at,
                 content_type = excluded.content_type,
                 image_path = excluded.image_path,
                 rich_data = excluded.rich_data,
                 file_data = excluded.file_data,
                 image_width = excluded.image_width,
                 image_height = excluded.image_height,
                 size = excluded.size,
                 meta_type = excluded.meta_type,
                 existence_observed_at = CASE WHEN excluded.existence_observed_at = ''
                                              THEN clipboard_items.existence_observed_at
                                              ELSE excluded.existence_observed_at END,
                 sync_pending = 0,
                 list_preview = excluded.list_preview,
                 list_preview_len = excluded.list_preview_len",
            params![
                item.content_type.as_str(),
                item.full_text,
                item.content_hash as i64,
                item.created_at.to_rfc3339(),
                item.updated_at.to_rfc3339(),
                item.image_path,
                item.rich_data,
                item.file_data,
                item.source_app_name,
                item.source_app_icon,
                item.image_width as i64,
                item.image_height as i64,
                item.size,
                item.meta_type,
                item.existence_observed_at,
                list_preview,
                list_preview_len,
            ],
        )?;
        Ok(())
    }

    pub fn update_link_detection(&self, item: &ClipboardItem, has_links: bool) -> SqlResult<()> {
        // The optimistic `rich_data = ?` guard stays: it proves the row is the
        // exact payload the analysis ran on. `json_set` (not a Rust
        // round-trip) is kept so fields this build does not know about survive.
        let changed = self.conn.execute(
            "UPDATE clipboard_items SET rich_data = json_set(CASE WHEN json_valid(rich_data) THEN rich_data ELSE '{}' END, '$.has_links', json(?1)) WHERE id = ?2 AND content_hash = ?3 AND full_text = ?4 AND rich_data = ?5",
            params![if has_links { "true" } else { "false" }, item.id, item.content_hash as i64, item.full_text, item.rich_data],
        )?;
        if changed > 0 {
            // Refresh the preview from the payload JSON just wrote. The stamp is
            // recomputed from that payload, so a concurrent write between the
            // two statements leaves a mismatch and the projection falls back to
            // the SQL expression instead of trusting a stale preview.
            self.refresh_list_preview(item.id)?;
        }
        Ok(())
    }

    /// Recompute `list_preview` / `list_preview_len` from the stored payload.
    fn refresh_list_preview(&self, id: i64) -> SqlResult<()> {
        let rich_data: Option<String> = self
            .conn
            .query_row(
                "SELECT rich_data FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(rich_data) = rich_data else {
            return Ok(());
        };
        let (list_preview, list_preview_len) = list_preview_columns(&rich_data);
        self.conn.execute(
            "UPDATE clipboard_items SET list_preview = ?1, list_preview_len = ?2 WHERE id = ?3",
            params![list_preview, list_preview_len, id],
        )?;
        Ok(())
    }

    /// Update `rich_data` only while the row still matches the snapshot the
    /// caller read.
    ///
    /// Enrichment jobs (page title, OCR, QR, drive label) read an entry, do
    /// slow work, then write back. If the user edited the entry meanwhile, the
    /// hash or payload changed and the stale result must be dropped instead of
    /// clobbering the newer content. `updated_at` is deliberately untouched:
    /// metadata is not a user edit.
    pub fn update_rich_data_checked(
        &self,
        id: i64,
        content_hash: u64,
        expected_rich_data: &str,
        rich_data: &str,
    ) -> SqlResult<bool> {
        let (list_preview, list_preview_len) = list_preview_columns(rich_data);
        let changed = self.conn.execute(
            "UPDATE clipboard_items SET rich_data = ?1, list_preview = ?2, list_preview_len = ?3 \
             WHERE id = ?4 AND content_hash = ?5 AND rich_data = ?6",
            params![
                rich_data,
                list_preview,
                list_preview_len,
                id,
                content_hash as i64,
                expected_rich_data
            ],
        )?;
        Ok(changed > 0)
    }

    /// Unconditional rich_data write, kept for tests that inject payloads.
    #[cfg(test)]
    pub fn update_rich_data(&self, id: i64, rich_data: &str) -> SqlResult<()> {
        let (list_preview, list_preview_len) = list_preview_columns(rich_data);
        self.conn.execute(
            "UPDATE clipboard_items SET rich_data = ?1, list_preview = ?2, list_preview_len = ?3 WHERE id = ?4",
            params![rich_data, list_preview, list_preview_len, id],
        )?;
        Ok(())
    }

    /// Whitelist allowed sort columns to prevent SQL injection through `order_by`.
    /// Falls back to `updated_at` for unknown values and logs a warning.
    fn validate_order_by(order_by: &str) -> &str {
        const ALLOWED: &[&str] = &[
            "created_at",
            "updated_at",
            "content_type",
            "is_favorite",
            "image_width",
            "image_height",
            "size",
        ];
        if ALLOWED.contains(&order_by) {
            order_by
        } else {
            log::warn!("[db] unexpected order_by value {order_by:?}, falling back to updated_at");
            "updated_at"
        }
    }

    /// Revision of this connection's view of the database contents.
    ///
    /// Any write through this connection bumps `total_changes()`; a commit from
    /// another connection (sync, cleanup, imports) bumps `PRAGMA data_version`.
    /// Reads bump neither. Values derived purely from table contents can
    /// therefore be cached for as long as this pair is unchanged — and only
    /// for that long, since every path that can change the contents moves it.
    fn change_revision(&self) -> SqlResult<(u64, i64)> {
        Ok((
            self.conn.total_changes(),
            self.conn
                .pragma_query_value(None, "data_version", |row| row.get(0))?,
        ))
    }

    fn source_apps(&self) -> SqlResult<Arc<SourceApps>> {
        let revision = self.change_revision()?;
        if let Some(cache) = self.source_app_cache.borrow().as_ref() {
            if cache.revision == revision {
                return Ok(cache.apps.clone());
            }
        }
        let mut statement = self.conn.prepare(
            "SELECT app.source_app_name, COALESCE((
                 SELECT icon.source_app_icon FROM clipboard_items AS icon
                 WHERE icon.source_app_name = app.source_app_name
                   AND length(icon.source_app_icon) BETWEEN 1 AND ?1
                 ORDER BY icon.id DESC LIMIT 1
             ), '')
             FROM clipboard_items AS app WHERE trim(app.source_app_name) <> ''
             GROUP BY app.source_app_name
             ORDER BY COUNT(*) DESC, app.source_app_name COLLATE NOCASE, app.source_app_name",
        )?;
        let rows = statement.query_map([SOURCE_APP_ICON_INLINE_LIMIT as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut apps = SourceApps::default();
        for row in rows {
            let (name, icon) = row?;
            if let Some(path) = crate::core::paths::cache_app_icon(&name, &icon) {
                apps.icons.insert(name.clone(), path);
            }
            apps.names.push(name);
        }
        let apps = Arc::new(apps);
        *self.source_app_cache.borrow_mut() = Some(SourceAppCache {
            revision,
            apps: apps.clone(),
        });
        Ok(apps)
    }

    /// Source choices are independent of active filters and list paging.
    pub fn source_app_icon_paths(&self) -> SqlResult<HashMap<String, std::path::PathBuf>> {
        Ok(self.source_apps()?.icons.clone())
    }

    pub fn source_app_names(&self) -> SqlResult<Vec<String>> {
        Ok(self.source_apps()?.names.clone())
    }

    /// Load items with unified AND filters and a validated sort column.
    pub fn load_filtered(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        self.load_filtered_inner(filters, Some(limit), order_by)
    }

    pub fn load_filtered_list(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        self.load_filtered_inner_with_columns(
            filters,
            Some(limit),
            order_by,
            &list_item_select_columns(),
        )
    }

    fn load_filtered_inner(
        &self,
        filters: &ClipboardFilters,
        limit: Option<usize>,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        self.load_filtered_inner_with_columns(filters, limit, order_by, &item_select_columns())
    }

    fn load_filtered_inner_with_columns(
        &self,
        filters: &ClipboardFilters,
        limit: Option<usize>,
        order_by: &str,
        columns: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let order_col = Self::validate_order_by(order_by);
        let (where_clause, mut filter_params) = filters.db_where();
        let limit_clause = if limit.is_some() { " LIMIT ?" } else { "" };
        // Pinned rows always lead; the chosen sort column only orders the rest.
        // The prefix has to stay inside SQL rather than a post-load Rust sort so
        // that `limit`/`offset` paging and keyword scan pages agree on it.
        let query = format!(
            "SELECT {columns}
             FROM clipboard_items {} ORDER BY pinned DESC, {} DESC{}",
            where_clause, order_col, limit_clause
        );
        if let Some(limit) = limit {
            filter_params.push((limit as i64).into());
        }
        let mut stmt = self.conn.prepare(&query)?;
        let items = stmt.query_map(rusqlite::params_from_iter(filter_params), row_to_item)?;
        items.collect()
    }

    fn load_filtered_page_with_columns(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        offset: usize,
        order_by: &str,
        columns: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let order_col = Self::validate_order_by(order_by);
        let (where_clause, mut filter_params) = filters.db_where();
        let query = format!(
            "SELECT {columns}
             FROM clipboard_items {} ORDER BY pinned DESC, {} DESC LIMIT ? OFFSET ?",
            where_clause, order_col
        );
        filter_params.push((limit as i64).into());
        filter_params.push((offset as i64).into());
        // Keyword paging re-runs this exact statement once per page, so the
        // compiled form is worth keeping: re-preparing it per page costs a
        // parse on every keystroke.
        let mut stmt = self.conn.prepare_cached(&query)?;
        let items = stmt.query_map(rusqlite::params_from_iter(filter_params), row_to_item)?;
        items.collect()
    }

    pub fn get_by_id(&self, id: i64) -> SqlResult<Option<ClipboardItem>> {
        let query = format!(
            "SELECT {} FROM clipboard_items WHERE id = ?1",
            item_select_columns()
        );
        let mut stmt = self.conn.prepare(&query)?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row_to_item(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn get_by_hash(&self, hash: u64) -> SqlResult<Option<ClipboardItem>> {
        // A hidden transfer backing row may share the hash of the visible
        // history item it belongs to. Callers looking up history must get the
        // ordinary row; transfer rows are read through `get_transfer_items`.
        let query = format!(
            "SELECT {} FROM clipboard_items WHERE content_hash = ?1 \
             ORDER BY (meta_type = 'transfer') ASC, id ASC LIMIT 1",
            item_select_columns()
        );
        let mut stmt = self.conn.prepare(&query)?;
        let mut rows = stmt.query(params![hash as i64])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row_to_item(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn toggle_favorite(&self, id: i64) -> SqlResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE clipboard_items SET is_favorite = CASE WHEN is_favorite = 0 THEN 1 ELSE 0 END, updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// Set favorite status explicitly (used in sync merge).
    pub fn set_favorite(&self, id: i64, value: bool) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET is_favorite = ?2 WHERE id = ?1",
            params![id, value as i32],
        )?;
        Ok(())
    }

    /// Pin or unpin one item.
    ///
    /// `updated_at` is deliberately left alone: pinning must not make an old
    /// entry look recently used, and the row keeps its place inside the pinned
    /// group instead of jumping to the top.
    pub fn set_pinned(&self, id: i64, value: bool) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET pinned = ?2 WHERE id = ?1",
            params![id, value as i32],
        )?;
        Ok(())
    }

    /// Pin or unpin a batch of items in one transaction.
    pub fn set_pinned_many(&self, ids: &[i64], value: bool) -> SqlResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE clipboard_items SET pinned = ?2 WHERE id = ?1")?;
            for id in ids {
                stmt.execute(params![id, value as i32])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_item(&self, id: i64) -> SqlResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM stale_item_observations WHERE item_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_note(&self, id: i64, note: &str) -> SqlResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE clipboard_items SET note = ?1, updated_at = ?2 WHERE id = ?3",
            params![note, now, id],
        )?;
        Ok(())
    }

    pub fn set_item_hotkey(&self, id: i64, hotkey: &str, format: &str) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET custom_hotkey = ?1, custom_hotkey_format = ?2 WHERE id = ?3",
            params![hotkey, format, id],
        )?;
        Ok(())
    }

    pub fn clear_item_hotkey(&self, id: i64) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET custom_hotkey = '', custom_hotkey_format = '' WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Titlebar filter availability + the clearable history count, both derived
    /// from the whole `clipboard_items` table.
    ///
    /// Cached on [`Self::change_revision`]: the result is a pure function of the
    /// table contents, and every way the contents can change moves that key
    /// (writes through this connection bump `total_changes`, commits from other
    /// connections bump `data_version`; reads move neither). `AppState` calls
    /// this from `reload_items()` — i.e. on every keystroke while a keyword is
    /// active — so without the cache each keystroke paid a whole-table
    /// `COUNT`/`MAX` scan.
    ///
    /// The query itself is served by the v12 partial/covering indexes: the two
    /// flags are `EXISTS` probes that stop at the first matching index entry
    /// instead of `MAX(…)` over every row, and the count is a narrow covering
    /// range scan. `COUNT` is the same number as the old
    /// `count_clipboard_items()`; callers read it from here so the refresh path
    /// never pays a second whole-table scan for a value it already has.
    pub fn load_titlebar_stats(&self) -> SqlResult<TitlebarStats> {
        let revision = self.change_revision()?;
        if let Some(cache) = self.titlebar_stats_cache.borrow().as_ref() {
            if cache.revision == revision {
                return Ok(cache.stats);
            }
        }
        // Counted so the cache test can prove a cache hit skipped the query.
        #[cfg(test)]
        TITLEBAR_STATS_QUERIES.with(|count| count.set(count.get() + 1));
        let stats = self.conn.query_row(TITLEBAR_STATS_SQL, [], |row| {
            Ok(TitlebarStats {
                has_hotkey_items: row.get::<_, i64>(0)? != 0,
                has_favorite_items: row.get::<_, i64>(1)? != 0,
                clearable_history_count: row.get::<_, i64>(2)? as u32,
            })
        })?;
        *self.titlebar_stats_cache.borrow_mut() = Some(TitlebarStatsCache { revision, stats });
        Ok(stats)
    }

    /// 库里的剪贴条目总数，不受任何筛选影响。
    ///
    /// 生产路径不再单独查它：这个值与
    /// [`Self::load_titlebar_stats`] 的 `clearable_history_count` 完全相同，
    /// 而后者按 [`Self::change_revision`] 缓存。刷新路径（每次唤出、每次
    /// 防抖按键、每次复制）因此只付一份缓存成本，而不是两次全表聚合。
    /// 保留为测试专用，方便直接断言「中转站行不计入」的语义。
    #[cfg(test)]
    pub fn count_clipboard_items(&self) -> SqlResult<u32> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM clipboard_items WHERE meta_type != 'transfer'",
            [],
            |row| row.get::<_, i64>(0).map(|count| count as u32),
        )
    }

    /// Number of non-transfer rows `clear_clipboard_history` would delete for
    /// the given include flags.
    pub fn count_clearable_history(
        &self,
        include_favorites: bool,
        include_tagged: bool,
        include_noted: bool,
    ) -> SqlResult<u32> {
        self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM clipboard_items WHERE {CLEAR_HISTORY_SELECTION_PREDICATE}"
            ),
            params![include_favorites, include_tagged, include_noted],
            |row| row.get::<_, i64>(0).map(|count| count as u32),
        )
    }

    pub fn get_all_custom_item_hotkeys(&self) -> SqlResult<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, custom_hotkey FROM clipboard_items
             WHERE custom_hotkey <> ''
             ORDER BY updated_at DESC",
        )?;
        let hotkeys = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect();
        hotkeys
    }

    pub fn update_content_with_rich_data(
        &self,
        id: i64,
        text: &str,
        content_type: &str,
        meta_type: &str,
        rich_data: &str,
    ) -> SqlResult<bool> {
        let hash = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&text, &mut hasher);
            std::hash::Hasher::finish(&hasher)
        };
        let now = chrono::Utc::now().to_rfc3339();
        let size = text.chars().count() as i64;
        // Keep the cached list preview in step with the payload; otherwise a
        // same-length rewrite would look "fresh" to the read-side stamp check.
        let (list_preview, list_preview_len) = list_preview_columns(rich_data);
        let updated = self.conn.execute(
            "UPDATE clipboard_items SET full_text = ?1, content_hash = ?2, content_type = ?3, updated_at = ?4, rich_data = ?5, image_path = '', file_data = '', image_width = 0, image_height = 0, size = ?6, meta_type = ?7, list_preview = ?9, list_preview_len = ?10 WHERE id = ?8",
            params![text, hash as i64, content_type, now, rich_data, size, meta_type, id, list_preview, list_preview_len],
        )?;
        Ok(updated > 0)
    }

    // --- ── Tag CRUD ── ---

    pub fn create_tag(&self, name: &str, color: &str) -> SqlResult<i64> {
        let now = chrono::Utc::now().to_rfc3339();
        let uid = new_tag_uid();
        // --- Clear any existing tombstone — the user is recreating a tag ---
        // --- that was previously deleted. Clear by name: the tombstone was ---
        // --- recorded under the old tag's uid, not the fresh one below. ---
        let _ = self
            .conn
            .execute("DELETE FROM deleted_tags WHERE name = ?1", params![name]);
        self.conn.execute(
            "INSERT INTO tags (uid, name, color, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![uid, name, color, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_tag(&mut self, tag_id: i64) -> SqlResult<()> {
        let tx = self.conn.transaction()?;
        // --- Touch affected items before removing the associations ---
        tx.execute(
            "UPDATE clipboard_items SET updated_at = ?1
             WHERE id IN (SELECT item_id FROM item_tags WHERE tag_id = ?2)",
            rusqlite::params![chrono::Utc::now().to_rfc3339(), tag_id],
        )?;
        tx.execute("DELETE FROM item_tags WHERE tag_id = ?1", params![tag_id])?;
        tx.execute("DELETE FROM tags WHERE id = ?1", params![tag_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_tag(&self, tag_id: i64, name: &str, color: &str) -> SqlResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE tags SET name = ?1, color = ?2, updated_at = ?3 WHERE id = ?4",
            params![name, color, now, tag_id],
        )?;
        Ok(())
    }

    pub fn get_all_tags(&self) -> SqlResult<Vec<TagInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, uid, name, color, updated_at FROM tags ORDER BY id DESC")?;
        let rows = stmt.query_map([], |row| {
            let updated_str: String = row.get::<_, String>(4).unwrap_or_default();
            Ok(TagInfo {
                id: row.get(0)?,
                uid: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                updated_at: updated_str,
            })
        })?;
        rows.collect()
    }

    pub fn get_tags_for_item(&self, item_id: i64) -> SqlResult<Vec<TagInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.uid, t.name, t.color, t.updated_at FROM tags t \
             INNER JOIN item_tags it ON t.id = it.tag_id \
             WHERE it.item_id = ?1 ORDER BY it.used_at DESC",
        )?;
        let rows = stmt.query_map(params![item_id], |row| {
            let updated_str: String = row.get::<_, String>(4).unwrap_or_default();
            Ok(TagInfo {
                id: row.get(0)?,
                uid: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                updated_at: updated_str,
            })
        })?;
        rows.collect()
    }

    pub fn get_tags_for_items(
        &self,
        item_ids: &[i64],
    ) -> SqlResult<std::collections::HashMap<i64, Vec<TagInfo>>> {
        self.get_tags_for_items_batched(item_ids, TAG_QUERY_BATCH)
    }

    /// [`Self::get_tags_for_items`] with an explicit batch width.
    ///
    /// The width is a parameter only so tests can exercise the multi-batch path
    /// against a handful of rows.
    fn get_tags_for_items_batched(
        &self,
        item_ids: &[i64],
        batch: usize,
    ) -> SqlResult<std::collections::HashMap<i64, Vec<TagInfo>>> {
        let mut map: std::collections::HashMap<i64, Vec<TagInfo>> =
            std::collections::HashMap::new();
        let batch = batch.max(1);
        for ids in item_ids.chunks(batch) {
            let query = format!(
                "SELECT it.item_id, t.id, t.uid, t.name, t.color, t.updated_at FROM tags t \
                 INNER JOIN item_tags it ON t.id = it.tag_id \
                 WHERE it.item_id IN ({}) ORDER BY it.used_at DESC",
                vec!["?"; ids.len()].join(",")
            );
            // `prepare_cached` keeps one compiled statement per batch width, so
            // a full page pays the compile cost once instead of once per batch.
            let mut stmt = self.conn.prepare_cached(&query)?;
            let params: Vec<rusqlite::types::Value> = ids.iter().map(|&id| (id).into()).collect();
            let rows = stmt.query_map(rusqlite::params_from_iter(params), |row| {
                let updated_str: String = row.get::<_, String>(5).unwrap_or_default();
                Ok((
                    row.get::<_, i64>(0)?,
                    TagInfo {
                        id: row.get(1)?,
                        uid: row.get(2)?,
                        name: row.get(3)?,
                        color: row.get(4)?,
                        updated_at: updated_str,
                    },
                ))
            })?;
            for row in rows {
                let (item_id, tag) = row?;
                map.entry(item_id).or_default().push(tag);
            }
        }
        Ok(map)
    }

    pub fn add_item_tag(&self, item_id: i64, tag_id: i64) -> SqlResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        let changed = self.conn.execute(
            "INSERT OR IGNORE INTO item_tags (tag_id, item_id, used_at) VALUES (?1, ?2, ?3)",
            params![tag_id, item_id, now],
        )?;
        if changed > 0 {
            self.touch_item(item_id)?;
        }
        Ok(())
    }

    pub fn remove_item_tag(&self, item_id: i64, tag_id: i64) -> SqlResult<()> {
        let deleted = self.conn.execute(
            "DELETE FROM item_tags WHERE tag_id = ?1 AND item_id = ?2",
            params![tag_id, item_id],
        )?;
        if deleted > 0 {
            self.touch_item(item_id)?;
        }
        Ok(())
    }

    pub fn clear_item_tags(&self, item_id: i64) -> SqlResult<()> {
        let deleted = self
            .conn
            .execute("DELETE FROM item_tags WHERE item_id = ?1", params![item_id])?;
        if deleted > 0 {
            self.touch_item(item_id)?;
        }
        Ok(())
    }

    pub fn get_tag_by_name(&self, name: &str) -> SqlResult<Option<TagInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, uid, name, color, updated_at FROM tags WHERE name = ?1")?;
        let mut rows = stmt.query(params![name])?;
        if let Some(row) = rows.next()? {
            let updated_str: String = row.get::<_, String>(4).unwrap_or_default();
            Ok(Some(TagInfo {
                id: row.get(0)?,
                uid: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                updated_at: updated_str,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_tag_by_uid(&self, uid: &str) -> SqlResult<Option<TagInfo>> {
        if uid.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT id, uid, name, color, updated_at FROM tags WHERE uid = ?1")?;
        let mut rows = stmt.query(params![uid])?;
        if let Some(row) = rows.next()? {
            let updated_str: String = row.get::<_, String>(4).unwrap_or_default();
            Ok(Some(TagInfo {
                id: row.get(0)?,
                uid: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                updated_at: updated_str,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_tag_by_id(&self, id: i64) -> SqlResult<Option<TagInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, uid, name, color, updated_at FROM tags WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            let updated_str: String = row.get::<_, String>(4).unwrap_or_default();
            Ok(Some(TagInfo {
                id: row.get(0)?,
                uid: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                updated_at: updated_str,
            }))
        } else {
            Ok(None)
        }
    }

    /// Load items with tags pre-filled via batch query
    pub fn load_filtered_with_tags(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let mut items = self.load_filtered(filters, limit, order_by)?;
        self.fill_tags(&mut items)?;
        Ok(items)
    }

    pub fn load_filtered_list_with_tags(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let mut items = self.load_filtered_list(filters, limit, order_by)?;
        self.fill_tags(&mut items)?;
        Ok(items)
    }

    /// Load one page of rows for the keyword scan.
    ///
    /// Predicate, ordering and tags are the same as the list loaders; the only
    /// difference is that the inline source-app icon is left out of the
    /// payload. The scan matches on
    /// text, note and tags and never reads the icon, so carrying it would move
    /// up to [`SOURCE_APP_ICON_INLINE_LIMIT`] of base64 per scanned row through
    /// the UI thread for rows that never reach the screen. Rows that survive
    /// the filter get their icon back via [`Self::fill_source_app_icons`].
    pub fn load_filtered_scan_page_with_tags(
        &self,
        filters: &ClipboardFilters,
        limit: usize,
        offset: usize,
        order_by: &str,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let mut items = self.load_filtered_page_with_columns(
            filters,
            limit,
            offset,
            order_by,
            &item_scan_columns(),
        )?;
        self.fill_tags(&mut items)?;
        Ok(items)
    }

    /// Restore the inline `source_app_icon` on rows read by
    /// [`Self::load_filtered_scan_page_with_tags`].
    ///
    /// One lookup for the whole batch; rows that already carry an icon are left
    /// untouched so the regular display path pays nothing for this.
    pub fn fill_source_app_icons(&self, items: &mut [ClipboardItem]) -> SqlResult<()> {
        let ids: Vec<i64> = items
            .iter()
            .filter(|item| item.source_app_icon.is_empty())
            .map(|item| item.id)
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        let query = format!(
            "SELECT id, CASE WHEN length(source_app_icon) <= {SOURCE_APP_ICON_INLINE_LIMIT} \
             THEN source_app_icon ELSE '' END \
             FROM clipboard_items WHERE id IN ({placeholders})"
        );
        let mut stmt = self.conn.prepare(&query)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut icons: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        for row in rows {
            let (id, icon) = row?;
            if !icon.is_empty() {
                icons.insert(id, icon);
            }
        }
        for item in items.iter_mut() {
            if item.source_app_icon.is_empty() {
                if let Some(icon) = icons.get(&item.id) {
                    item.source_app_icon = icon.clone();
                }
            }
        }
        Ok(())
    }

    fn fill_tags(&self, items: &mut [ClipboardItem]) -> SqlResult<()> {
        if !items.is_empty() {
            let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
            let tag_map = self.get_tags_for_items(&ids)?;
            for item in items {
                item.tags = tag_map.get(&item.id).cloned().unwrap_or_default();
            }
        }
        Ok(())
    }

    pub fn get_by_id_with_tags(&self, id: i64) -> SqlResult<Option<ClipboardItem>> {
        if let Some(mut item) = self.get_by_id(id)? {
            item.tags = self.get_tags_for_item(id)?;
            Ok(Some(item))
        } else {
            Ok(None)
        }
    }

    // --- ── Sync helpers ── ---

    /// Get all items (excluding image and file types) with tags for sync snapshot.
    pub fn get_all_sync_items_with_tags(
        &self,
        include_images: bool,
    ) -> SqlResult<Vec<ClipboardItem>> {
        let exclude = if include_images {
            "'file'"
        } else {
            "'image', 'file'"
        };
        let query = format!(
            "SELECT {}
             FROM clipboard_items
             WHERE content_type NOT IN ({exclude})
             ORDER BY updated_at DESC",
            item_select_columns()
        );
        let mut stmt = self.conn.prepare(&query)?;
        let mut items: Vec<ClipboardItem> = stmt
            .query_map([], row_to_item)?
            .collect::<SqlResult<Vec<_>>>()?;
        if !items.is_empty() {
            let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
            let tag_map = self.get_tags_for_items(&ids)?;
            for item in &mut items {
                item.tags = tag_map.get(&item.id).cloned().unwrap_or_default();
            }
        }
        Ok(items)
    }

    /// Insert a full item row (used during sync merge for new remote items).
    /// Normalizes legacy content_type strings from old peers.
    pub fn insert_sync_item_raw(&self, item: &crate::core::sync::SyncItem) -> SqlResult<i64> {
        let created_at: chrono::DateTime<chrono::Utc> = item
            .created_at
            .parse()
            .unwrap_or_else(|_| chrono::Utc::now());
        let updated_at: chrono::DateTime<chrono::Utc> = item
            .updated_at
            .parse()
            .unwrap_or_else(|_| chrono::Utc::now());

        // Normalize legacy content_type from old peers (link/path/color → plain_text).
        let (content_type, meta_type) = match item.content_type.as_str() {
            "link" => (
                "plain_text",
                if item.meta_type.is_empty() {
                    "link"
                } else {
                    item.meta_type.as_str()
                },
            ),
            "path" => (
                "plain_text",
                if item.meta_type.is_empty() {
                    "path"
                } else {
                    item.meta_type.as_str()
                },
            ),
            "color" => (
                "plain_text",
                if item.meta_type.is_empty() {
                    "color"
                } else {
                    item.meta_type.as_str()
                },
            ),
            _ => (item.content_type.as_str(), item.meta_type.as_str()),
        };

        let is_image = content_type == "image";
        let image_path = if is_image && !item.image_blob.is_empty() {
            crate::core::paths::images_dir()
                .join(&item.image_blob)
                .to_string_lossy()
                .to_string()
        } else if is_image {
            // Fallback: use hash-based filename
            crate::core::paths::images_dir()
                .join(format!("{:016x}.png", item.content_hash))
                .to_string_lossy()
                .to_string()
        } else {
            String::new()
        };

        let (list_preview, list_preview_len) = list_preview_columns(&item.rich_data);
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at,
             rich_data, is_favorite, note, source_app_name, size, meta_type,
             image_path, image_width, image_height, file_data, sync_pending,
             list_preview, list_preview_len)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            rusqlite::params![
                content_type,
                item.full_text,
                item.content_hash as i64,
                created_at.to_rfc3339(),
                updated_at.to_rfc3339(),
                item.rich_data,
                item.is_favorite as i32,
                item.note,
                "", // source_app_name not in sync payload
                item.size,
                meta_type,
                image_path,
                item.image_width,
                item.image_height,
                "", // file_data — not synced yet
                is_image as i32, // sync-owned image: blob may not be downloaded yet
                list_preview,
                list_preview_len,
            ],
        )?;
        if inserted == 0 {
            // A capture won the race between the merge's hash lookup and this
            // insert. Keep that row and reuse its id for tag associations.
            if let Some(existing) = self.get_by_hash(item.content_hash)? {
                return Ok(existing.id);
            }
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(self.conn.last_insert_rowid())
    }

    /// Update an item's fields from a newer remote version (sync merge).
    pub fn update_sync_item(&self, id: i64, item: &crate::core::sync::SyncItem) -> SqlResult<()> {
        let is_image = item.content_type == "image";
        let image_path = if is_image && !item.image_blob.is_empty() {
            crate::core::paths::images_dir()
                .join(&item.image_blob)
                .to_string_lossy()
                .to_string()
        } else if is_image {
            crate::core::paths::images_dir()
                .join(format!("{:016x}.png", item.content_hash))
                .to_string_lossy()
                .to_string()
        } else {
            String::new()
        };

        let (list_preview, list_preview_len) = list_preview_columns(&item.rich_data);
        self.conn.execute(
            "UPDATE clipboard_items SET full_text = ?1, content_type = ?2, updated_at = ?3,
             rich_data = ?4, is_favorite = ?5, note = ?6, size = ?7, meta_type = ?8,
             image_path = ?9, image_width = ?10, image_height = ?11,
             sync_pending = CASE WHEN ?13 = 'image' THEN 1 ELSE sync_pending END,
             list_preview = ?14, list_preview_len = ?15
             WHERE id = ?12",
            rusqlite::params![
                item.full_text,
                item.content_type,
                item.updated_at,
                item.rich_data,
                item.is_favorite as i32,
                item.note,
                item.size,
                item.meta_type,
                image_path,
                item.image_width,
                item.image_height,
                id,
                item.content_type,
                list_preview,
                list_preview_len,
            ],
        )?;
        Ok(())
    }

    /// Bump updated_at on an item (called after tag changes to mark dirty for sync).
    pub fn touch_item(&self, item_id: i64) -> SqlResult<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE clipboard_items SET updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, item_id],
        )?;
        Ok(())
    }

    /// Bump updated_at for multiple items in one transaction, executing
    /// bounded `UPDATE ... WHERE id IN (...)` statements of at most 500 IDs
    /// each. Returns the number of affected rows; an empty id list is a
    /// no-op. The caller supplies the timestamp so the in-memory refresh
    /// stays consistent with the database.
    pub fn touch_items(&self, item_ids: &[i64], now: &str) -> SqlResult<usize> {
        if item_ids.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut affected = 0usize;
        for chunk in item_ids.chunks(500) {
            let placeholders: Vec<String> = chunk.iter().map(|_| "?".to_string()).collect();
            let sql = format!(
                "UPDATE clipboard_items SET updated_at = ?1 WHERE id IN ({})",
                placeholders.join(",")
            );
            let mut params: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(now.to_string())];
            params.extend(chunk.iter().map(|&id| id.into()));
            affected += tx.execute(&sql, rusqlite::params_from_iter(params))?;
        }
        tx.commit()?;
        Ok(affected)
    }

    /// Test-only hook: reject `UPDATE clipboard_items SET updated_at` so the
    /// usage-touch failure path can be exercised. The trigger is permanent
    /// for this connection (tests use in-memory databases).
    #[cfg(test)]
    pub fn reject_updated_at_updates_for_test(&self) {
        self.conn
            .execute_batch(
                "CREATE TRIGGER reject_touch_for_test BEFORE UPDATE OF updated_at ON clipboard_items \
                 BEGIN SELECT RAISE(ABORT, 'reject'); END;",
            )
            .unwrap();
    }

    /// Set updated_at to an explicit value (used after sync merge to preserve
    /// remote timestamp when tag re-application has bumped it to now).
    pub fn set_item_updated_at(&self, item_id: i64, timestamp: &str) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET updated_at = ?1 WHERE id = ?2",
            rusqlite::params![timestamp, item_id],
        )?;
        Ok(())
    }

    // --- ── Transfer station queries ── ---

    /// Get all clipboard items with `meta_type = "transfer"`.
    pub fn get_transfer_items(&self) -> SqlResult<Vec<ClipboardItem>> {
        let query = format!(
            "SELECT {} FROM clipboard_items WHERE content_type = 'file' AND meta_type = 'transfer' ORDER BY updated_at DESC",
            item_select_columns()
        );
        let mut stmt = self.conn.prepare(&query)?;
        let items: Vec<ClipboardItem> = stmt
            .query_map([], row_to_item)?
            .collect::<SqlResult<Vec<_>>>()?;
        Ok(items)
    }

    /// Get ordinary file entries whose transfer marker is derived from the
    /// current remote manifest. Transfer backing records are excluded.
    pub fn get_original_file_items(&self) -> SqlResult<Vec<ClipboardItem>> {
        let query = format!(
            "SELECT {} FROM clipboard_items WHERE content_type = 'file' AND meta_type != 'transfer' ORDER BY updated_at DESC",
            item_select_columns()
        );
        let mut stmt = self.conn.prepare(&query)?;
        let items = stmt
            .query_map([], row_to_item)?
            .collect::<SqlResult<Vec<_>>>()?;
        Ok(items)
    }

    /// Store a transfer hash derived by comparing local file contents with the
    /// current manifest. This value is a local cache, not upload state.
    pub fn set_derived_file_transfer_hash(
        &self,
        item_id: i64,
        remote_hash: Option<&str>,
    ) -> SqlResult<bool> {
        let remote_hash = remote_hash.unwrap_or_default();
        let changed = self.conn.execute(
            "UPDATE clipboard_items
             SET file_data = json_set(file_data, '$.remote_hash', ?1)
             WHERE id = ?2
               AND content_type = 'file'
               AND meta_type != 'transfer'
               AND json_valid(file_data)
               AND COALESCE(json_extract(file_data, '$.remote_hash'), '') != ?1",
            params![remote_hash, item_id],
        )?;
        Ok(changed > 0)
    }

    /// Update the local path of an ordinary file row after its transfer blob
    /// has been downloaded again. Identity and user metadata stay on the
    /// original row; only the local file projection is refreshed.
    pub fn restore_original_transfer_file(
        &self,
        item_id: i64,
        file_data: &str,
        size: i64,
    ) -> SqlResult<bool> {
        let changed = self.conn.execute(
            "UPDATE clipboard_items
             SET file_data = ?1, size = ?2, updated_at = ?3,
                 existence_observed_at = '', sync_pending = 0
             WHERE id = ?4 AND content_type = 'file' AND meta_type != 'transfer'",
            params![file_data, size, chrono::Utc::now().to_rfc3339(), item_id],
        )?;
        Ok(changed > 0)
    }

    /// Insert or refresh the hidden local backing row for a transfer entry.
    /// This is deliberately keyed by `remote_hash`, not `content_hash`: an
    /// ordinary history row may represent the same bytes and must not be
    /// converted into a transfer backing row by the generic upsert path.
    pub fn upsert_transfer_backing(&self, item: &ClipboardItem) -> SqlResult<()> {
        let remote_hash = FileData::from_json(&item.file_data).remote_hash;
        let changed = self.conn.execute(
            "UPDATE clipboard_items
             SET updated_at = ?1, full_text = ?2, content_hash = ?3,
                 file_data = ?4, size = ?5, existence_observed_at = '',
                 sync_pending = 0
             WHERE content_type = 'file' AND meta_type = 'transfer'
               AND json_valid(file_data)
               AND json_extract(file_data, '$.remote_hash') = ?6",
            params![
                item.updated_at.to_rfc3339(),
                item.full_text,
                item.content_hash as i64,
                item.file_data,
                item.size,
                remote_hash
            ],
        )?;
        if changed == 0 {
            self.conn.execute(
                "INSERT INTO clipboard_items
                 (content_type, full_text, content_hash, created_at, updated_at,
                  image_path, rich_data, file_data, source_app_name,
                  source_app_icon, image_width, image_height, size, meta_type,
                  existence_observed_at)
                 VALUES ('file', ?1, ?2, ?3, ?4, '', '', ?5, '', '', 0, 0,
                         ?6, 'transfer', '')",
                params![
                    item.full_text,
                    item.content_hash as i64,
                    item.created_at.to_rfc3339(),
                    item.updated_at.to_rfc3339(),
                    item.file_data,
                    item.size
                ],
            )?;
        }
        Ok(())
    }

    /// Delete a transfer item by its remote_hash (stored in file_data JSON).
    /// Returns true if an item was deleted.
    pub fn delete_transfer_by_hash(&self, remote_hash: &str) -> SqlResult<bool> {
        let mut stmt = self.conn.prepare(
            "DELETE FROM clipboard_items
             WHERE content_type = 'file'
               AND meta_type = 'transfer'
               AND json_valid(file_data)
               AND json_extract(file_data, '$.remote_hash') = ?1",
        )?;
        let deleted = stmt.execute(rusqlite::params![remote_hash])?;
        Ok(deleted > 0)
    }

    /// Convert a downloaded transfer backing row into an ordinary local file row.
    pub fn detach_transfer_item(
        &self,
        item_id: i64,
        content_hash: u64,
        file_data: &str,
    ) -> SqlResult<bool> {
        let ordinary_row_exists: bool = self.conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM clipboard_items
                 WHERE id != ?1 AND content_type = 'file' AND meta_type != 'transfer'
                   AND content_hash = ?2
             )",
            params![item_id, content_hash as i64],
            |row| row.get(0),
        )?;
        if ordinary_row_exists {
            let deleted = self.conn.execute(
                "DELETE FROM clipboard_items WHERE id = ?1 AND meta_type = 'transfer'",
                params![item_id],
            )?;
            return Ok(deleted > 0);
        }
        let changed = self.conn.execute(
            "UPDATE clipboard_items
             SET content_hash = ?1, file_data = ?2, meta_type = '', updated_at = ?3
             WHERE id = ?4 AND content_type = 'file' AND meta_type = 'transfer'",
            params![
                content_hash as i64,
                file_data,
                chrono::Utc::now().to_rfc3339(),
                item_id
            ],
        )?;
        Ok(changed > 0)
    }

    // --- ── Tombstone operations ── ---

    /// Record a deleted item tombstone for sync propagation.
    pub fn record_item_deletion(
        &self,
        content_hash: u64,
        deleted_at: &str,
        device_name: &str,
    ) -> SqlResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO deleted_items (content_hash, deleted_at, device_name) VALUES (?1, ?2, ?3)",
            params![content_hash as i64, deleted_at, device_name],
        )?;
        Ok(())
    }

    /// Record a deleted tag tombstone for sync propagation.
    pub fn record_tag_deletion(
        &self,
        uid: &str,
        name: &str,
        deleted_at: &str,
        device_name: &str,
    ) -> SqlResult<()> {
        self.conn.execute(
            "INSERT INTO deleted_tags (uid, name, deleted_at, device_name)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(uid) WHERE uid != '' DO UPDATE SET
                 name = excluded.name,
                 deleted_at = excluded.deleted_at,
                 device_name = excluded.device_name
             ON CONFLICT(name) WHERE uid = '' DO UPDATE SET
                 deleted_at = excluded.deleted_at,
                 device_name = excluded.device_name",
            params![uid, name, deleted_at, device_name],
        )?;
        Ok(())
    }

    /// Get item tombstones newer than N days for sync snapshot.
    pub fn get_deleted_items_recent(&self, days: i64) -> SqlResult<Vec<(u64, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT content_hash, deleted_at, device_name FROM deleted_items WHERE deleted_at >= strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
        )?;
        let rows = stmt.query_map(params![format!("-{days} days")], |row| {
            Ok((row.get::<_, i64>(0)? as u64, row.get(1)?, row.get(2)?))
        })?;
        rows.collect()
    }

    /// Get tag tombstones newer than N days for sync snapshot.
    pub fn get_deleted_tags_recent(
        &self,
        days: i64,
    ) -> SqlResult<Vec<(String, String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid, name, deleted_at, device_name FROM deleted_tags WHERE deleted_at >= strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
        )?;
        let rows = stmt.query_map(params![format!("-{days} days")], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        rows.collect()
    }

    /// Collect all image content hashes currently referenced in the database.
    pub fn get_all_image_hashes(&self) -> SqlResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT content_hash FROM clipboard_items
             WHERE content_type = 'image' AND image_path != ''",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        Ok(rows
            .flatten()
            .map(|hash| format!("{:016x}", hash as u64))
            .collect())
    }

    /// Update image_path for an item identified by content_hash.
    /// Used after a synced image blob has been confirmed present/downloaded:
    /// clears the sync-pending flag so the image returns to normal managed
    /// cleanup rules (design §9.5).
    pub fn set_item_image_path(&self, content_hash: u64, image_path: &str) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE clipboard_items SET image_path = ?1, sync_pending = 0 WHERE content_hash = ?2",
            rusqlite::params![image_path, content_hash as i64],
        )?;
        Ok(())
    }

    /// Test-only helper: total number of clipboard item rows.
    #[cfg(test)]
    pub(crate) fn count_all_items_for_test(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM clipboard_items", [], |row| row.get(0))
            .unwrap_or(0)
    }

    /// Test-only helper: run an arbitrary SQL batch (e.g. trigger setup).
    #[cfg(test)]
    pub(crate) fn execute_batch_for_test(&self, sql: &str) -> rusqlite::Result<()> {
        self.conn.execute_batch(sql)
    }

    /// Collect icon cache filenames referenced by any clipboard item.
    ///
    /// Returns filenames (not full paths) for:
    /// - Source app icons: `{safe_name}.png` in the `icons/` directory.
    /// - File icons: per-file keys (`exe_<hash>.png`) and extension keys
    ///   (`pdf.png`) in the `file_icons/` directory; `folder.png` for dirs.
    /// - Favicons: `favicon_{domain}.png` in the `icons/` directory.
    pub fn get_all_referenced_icon_keys(&self) -> SqlResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_app_name, file_data, full_text, meta_type
             FROM clipboard_items
             WHERE source_app_name != ''
                OR file_data != ''
                OR (content_type = 'plain_text' AND meta_type = 'link')",
        )?;

        #[allow(clippy::type_complexity)]
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?, // source_app_name
                row.get::<_, String>(1)?, // file_data
                row.get::<_, String>(2)?, // full_text
                row.get::<_, String>(3)?, // meta_type
            ))
        })?;

        let mut keys = Vec::new();

        for row in rows.flatten() {
            let (app_name, file_data, full_text, meta_type) = row;

            // --- source app icon ---
            if let Some(key) = source_app_icon_cache_key(&app_name) {
                keys.push(key);
            }

            // --- file icon(s) ---
            if !file_data.is_empty() {
                if let Ok(fd) = serde_json::from_str::<crate::core::types::FileData>(&file_data) {
                    for fi in &fd.files {
                        keys.push(file_icon_cache_key(&fi.path, fi.is_dir));
                    }
                }
            }

            // --- favicon for link items ---
            if meta_type == "link" && !full_text.is_empty() {
                let domain = crate::core::types::url_to_domain(&full_text);
                if !domain.is_empty() {
                    // Match sanitize_domain in favicon.rs: strip port, allow
                    // only [a-zA-Z0-9._-].
                    let safe: String = domain
                        .split(':')
                        .next()
                        .unwrap_or(&domain)
                        .chars()
                        .map(|c| {
                            if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    keys.push(format!("icons/favicon_{safe}"));
                }
            }
        }

        Ok(keys)
    }

    /// Internal helper: delete clipboard_items and their item_tags in chunks.
    /// Uses a transaction so the delete is atomic. Caller must ensure `ids` are valid.
    fn delete_items_in_chunks(&self, ids: &[i64]) -> SqlResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        for chunk in ids.chunks(500) {
            let placeholders: Vec<String> = chunk.iter().map(|_| "?".to_string()).collect();
            let ph = placeholders.join(",");
            let params: Vec<rusqlite::types::Value> = chunk.iter().map(|&id| (id).into()).collect();
            tx.execute(
                &format!(
                    "DELETE FROM stale_item_observations WHERE item_id IN ({})",
                    ph
                ),
                rusqlite::params_from_iter(params.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM item_tags WHERE item_id IN ({})", ph),
                rusqlite::params_from_iter(params.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM clipboard_items WHERE id IN ({})", ph),
                rusqlite::params_from_iter(params.iter()),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Prune oldest disposable items while their count exceeds max_items.
    /// Returns the ids of deleted items. max_items == 0 means unlimited.
    ///
    /// Only rows matching `MAINTENANCE_DELETABLE_PREDICATE` are counted and
    /// deleted; favorites, tagged items, noted items, and items with a custom
    /// hotkey are kept on top of the limit.
    pub fn prune_items_over_limit(&self, max_items: u32) -> SqlResult<Vec<i64>> {
        self.prune_items_over_limit_preserving(max_items, None)
    }

    /// Preserve the input of an explicit derivation while enforcing the history limit.
    pub fn prune_items_over_limit_preserving(
        &self,
        max_items: u32,
        preserve_id: Option<i64>,
    ) -> SqlResult<Vec<i64>> {
        if max_items == 0 {
            return Ok(Vec::new());
        }
        let deletable_count: i64 =
            self.conn
                .query_row(&prune_deletable_count_sql(), [], |row| row.get(0))?;
        if deletable_count <= max_items as i64 {
            return Ok(Vec::new());
        }
        let excess = (deletable_count - max_items as i64) as usize;
        // Read only the IDs that will actually be deleted instead of loading
        // every eligible row and truncating in memory.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id FROM clipboard_items WHERE {MAINTENANCE_DELETABLE_PREDICATE} AND (?2 IS NULL OR id != ?2) \
             ORDER BY created_at ASC, id ASC LIMIT ?1"
        ))?;
        let pruned_ids: Vec<i64> = stmt
            .query_map(params![excess as i64, preserve_id], |row| row.get(0))?
            .collect::<SqlResult<Vec<_>>>()?;
        if pruned_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.delete_items_in_chunks(&pruned_ids)?;
        Ok(pruned_ids)
    }

    /// Prune items not updated within retention_days.
    /// Returns the deleted items. retention_days == 0 means no limit.
    /// Uses updated_at so frequently re-captured content stays fresh.
    /// Favorites, tagged items, noted items, and items with a custom hotkey
    /// never expire.
    #[cfg(test)]
    pub fn prune_expired_items(&self, retention_days: u32) -> SqlResult<Vec<PrunedClipboardItem>> {
        self.prune_expired_items_with_sync_scope(retention_days, None)
            .map(|(items, _)| items)
    }

    /// Prune expired items and write any required sync tombstones in the same
    /// transaction as the item/tag deletions.
    ///
    /// Only rows matching `MAINTENANCE_DELETABLE_PREDICATE` expire; favorites,
    /// tagged items, noted items, and items with a custom hotkey are always
    /// kept.
    pub fn prune_expired_items_with_sync_scope(
        &self,
        retention_days: u32,
        sync_scope: Option<&CleanupSyncScope>,
    ) -> SqlResult<(Vec<PrunedClipboardItem>, u32)> {
        if retention_days == 0 {
            return Ok((Vec::new(), 0));
        }
        let cutoff = format!("-{} days", retention_days);
        let tx = self.conn.unchecked_transaction()?;
        let mut stmt = tx.prepare(&format!(
            "SELECT id, content_hash, content_type, is_favorite, custom_hotkey, file_data FROM clipboard_items \
             WHERE {MAINTENANCE_DELETABLE_PREDICATE} \
               AND julianday(updated_at) < julianday('now', ?1)"
        ))?;
        let expired_items: Vec<PrunedClipboardItem> = stmt
            .query_map(params![&cutoff], |row| {
                let content_type: String = row.get(2)?;
                let is_favorite: i32 = row.get(3)?;
                Ok(PrunedClipboardItem {
                    id: row.get(0)?,
                    content_hash: row.get::<_, i64>(1)? as u64,
                    content_type: ContentType::from_str(&content_type),
                    is_favorite: is_favorite != 0,
                    custom_hotkey: row.get(4).unwrap_or_default(),
                    file_data: row.get(5).unwrap_or_default(),
                })
            })?
            .collect::<SqlResult<Vec<_>>>()?;
        drop(stmt);

        let mut tombstones_written = 0;
        if let Some(scope) = sync_scope {
            let now = chrono::Utc::now().to_rfc3339();
            for item in &expired_items {
                if crate::core::sync_scope::item_in_sync_scope(
                    item.content_type,
                    item.is_favorite,
                    scope.include_images,
                    scope.favorites_only,
                ) {
                    tx.execute(
                        "INSERT INTO deleted_items (content_hash, deleted_at, device_name) \
                         VALUES (?1, ?2, ?3) \
                         ON CONFLICT(content_hash) DO UPDATE SET \
                           deleted_at = excluded.deleted_at, \
                           device_name = excluded.device_name",
                        params![item.content_hash as i64, &now, &scope.device_name],
                    )?;
                    tombstones_written += 1;
                }
            }
        }

        let expired_ids: Vec<i64> = expired_items.iter().map(|item| item.id).collect();
        for chunk in expired_ids.chunks(500) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            tx.execute(
                &format!("DELETE FROM stale_item_observations WHERE item_id IN ({placeholders})"),
                rusqlite::params_from_iter(chunk.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM item_tags WHERE item_id IN ({placeholders})"),
                rusqlite::params_from_iter(chunk.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM clipboard_items WHERE id IN ({placeholders})"),
                rusqlite::params_from_iter(chunk.iter()),
            )?;
        }
        tx.commit()?;
        Ok((expired_items, tombstones_written))
    }

    /// Clean up tombstones older than N days.
    pub fn cleanup_old_tombstones(&self, days: i64) -> SqlResult<u32> {
        let cutoff = format!("-{days} days");
        let deleted_items = self.conn.execute(
            "DELETE FROM deleted_items WHERE deleted_at < strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
            params![&cutoff],
        )?;
        let deleted_tags = self.conn.execute(
            "DELETE FROM deleted_tags WHERE deleted_at < strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
            params![&cutoff],
        )?;
        let unfavorited_items = self.conn.execute(
            "DELETE FROM unfavorited_items WHERE unfavorited_at < strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
            params![&cutoff],
        )?;
        Ok((deleted_items + deleted_tags + unfavorited_items) as u32)
    }

    /// Remove stale sync markers that have been superseded by newer local data.
    pub fn cleanup_sync_residue(&self) -> SqlResult<u32> {
        let mut removed = 0;

        let item_tombstones: Vec<(u64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT content_hash, deleted_at FROM deleted_items")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
            })?;
            rows.collect::<SqlResult<Vec<_>>>()?
        };
        for (hash, deleted_at) in item_tombstones {
            if let Some(item) = self.get_by_hash(hash)? {
                if rfc3339_newer_str(&item.updated_at.to_rfc3339(), &deleted_at) {
                    removed += self.conn.execute(
                        "DELETE FROM deleted_items WHERE content_hash = ?1",
                        params![hash as i64],
                    )?;
                }
            }
        }

        let unfavorite_markers: Vec<(u64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT content_hash, unfavorited_at FROM unfavorited_items")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
            })?;
            rows.collect::<SqlResult<Vec<_>>>()?
        };
        for (hash, unfavorited_at) in unfavorite_markers {
            let newer_item_refavorite = self.get_by_hash(hash)?.is_some_and(|item| {
                item.is_favorite
                    && rfc3339_newer_str(&item.updated_at.to_rfc3339(), &unfavorited_at)
            });
            let newer_item_delete = self
                .get_item_tombstone_deleted_at(hash)?
                .is_some_and(|deleted_at| rfc3339_newer_or_equal_str(&deleted_at, &unfavorited_at));

            if newer_item_refavorite || newer_item_delete {
                removed += self.conn.execute(
                    "DELETE FROM unfavorited_items WHERE content_hash = ?1",
                    params![hash as i64],
                )?;
            }
        }

        let tag_tombstones: Vec<(String, String, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT uid, name, deleted_at FROM deleted_tags")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<SqlResult<Vec<_>>>()?
        };
        for (uid, name, deleted_at) in tag_tombstones {
            let tag = if uid.is_empty() {
                self.get_tag_by_name(&name)?
            } else {
                self.get_tag_by_uid(&uid)?
            };
            if let Some(tag) = tag {
                if rfc3339_newer_str(&tag.updated_at, &deleted_at) {
                    removed += self.remove_tag_tombstone(&uid, &name)?;
                }
            }
        }

        Ok(removed as u32)
    }

    /// Record an unfavorite marker for sync propagation.
    pub fn record_unfavorite(
        &self,
        content_hash: u64,
        unfavorited_at: &str,
        device_name: &str,
    ) -> SqlResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO unfavorited_items (content_hash, unfavorited_at, device_name) VALUES (?1, ?2, ?3)",
            params![content_hash as i64, unfavorited_at, device_name],
        )?;
        Ok(())
    }

    /// Remove an unfavorite marker (item was re-favorited).
    pub fn remove_unfavorite(&self, content_hash: u64) -> SqlResult<()> {
        self.conn.execute(
            "DELETE FROM unfavorited_items WHERE content_hash = ?1",
            params![content_hash as i64],
        )?;
        Ok(())
    }

    /// Get unfavorited items newer than N days for sync snapshot.
    pub fn get_unfavorited_recent(&self, days: i64) -> SqlResult<Vec<(u64, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT content_hash, unfavorited_at, device_name FROM unfavorited_items WHERE unfavorited_at >= strftime('%Y-%m-%dT%H:%M:%S', 'now', ?1)",
        )?;
        let rows = stmt.query_map(params![format!("-{days} days")], |row| {
            Ok((row.get::<_, i64>(0)? as u64, row.get(1)?, row.get(2)?))
        })?;
        rows.collect()
    }

    /// Check if an item has a local tombstone (prevents re-import after delete).
    pub fn is_item_tombstoned(&self, content_hash: u64) -> SqlResult<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM deleted_items WHERE content_hash = ?1",
            params![content_hash as i64],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Check if an item already has an unfavorite marker.
    pub fn is_item_unfavorited(&self, content_hash: u64) -> SqlResult<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM unfavorited_items WHERE content_hash = ?1",
            params![content_hash as i64],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// Get the most recent unfavorited_at timestamp of an unfavorite marker.
    pub fn get_unfavorite_deleted_at(&self, content_hash: u64) -> SqlResult<Option<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT unfavorited_at FROM unfavorited_items WHERE content_hash = ?1 ORDER BY unfavorited_at DESC LIMIT 1",
        )?;
        let mut rows = stmt.query(params![content_hash as i64])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    /// Check if a tag has a local tombstone.
    pub fn is_tag_tombstoned(&self, uid: &str, name: &str) -> SqlResult<bool> {
        let count: i64 = if uid.is_empty() {
            self.conn.query_row(
                "SELECT COUNT(*) FROM deleted_tags WHERE uid = '' AND name = ?1",
                params![name],
                |row| row.get(0),
            )?
        } else {
            self.conn.query_row(
                "SELECT COUNT(*) FROM deleted_tags WHERE uid = ?1",
                params![uid],
                |row| row.get(0),
            )?
        };
        Ok(count > 0)
    }

    /// Get the most recent deleted_at timestamp of a tag tombstone.
    /// Used during merge to compare with remote tag's updated_at.
    pub fn get_tag_tombstone_deleted_at(&self, uid: &str, name: &str) -> SqlResult<Option<String>> {
        let sql = if uid.is_empty() {
            "SELECT deleted_at FROM deleted_tags WHERE uid = '' AND name = ?1 ORDER BY deleted_at DESC LIMIT 1"
        } else {
            "SELECT deleted_at FROM deleted_tags WHERE uid = ?1 ORDER BY deleted_at DESC LIMIT 1"
        };
        let key = if uid.is_empty() { name } else { uid };
        let mut stmt = self.conn.prepare(sql)?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    /// Check if a tag has a tombstone from a device OTHER than the given one.
    /// Used during merge: if the tombstone is from the same device that sent
    /// the payload, the sender recreated the tag and we should accept it.
    pub fn is_tag_tombstoned_by_other_device(
        &self,
        uid: &str,
        name: &str,
        except_device: &str,
    ) -> SqlResult<bool> {
        let count: i64 = if uid.is_empty() {
            self.conn.query_row(
                "SELECT COUNT(*) FROM deleted_tags WHERE uid = '' AND name = ?1 AND device_name != ?2",
                params![name, except_device],
                |row| row.get(0),
            )?
        } else {
            self.conn.query_row(
                "SELECT COUNT(*) FROM deleted_tags WHERE uid = ?1 AND device_name != ?2",
                params![uid, except_device],
                |row| row.get(0),
            )?
        };
        Ok(count > 0)
    }

    /// Get the most recent deleted_at timestamp of an item tombstone.
    /// Used during merge to compare with remote item's updated_at.
    pub fn get_item_tombstone_deleted_at(&self, content_hash: u64) -> SqlResult<Option<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT deleted_at FROM deleted_items WHERE content_hash = ?1 ORDER BY deleted_at DESC LIMIT 1",
        )?;
        let mut rows = stmt.query(params![content_hash as i64])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    /// Remove an item tombstone (item was recreated/updated after deletion).
    pub fn remove_item_tombstone(&self, content_hash: u64) -> SqlResult<()> {
        self.conn.execute(
            "DELETE FROM deleted_items WHERE content_hash = ?1",
            params![content_hash as i64],
        )?;
        Ok(())
    }

    /// Remove a tag tombstone (tag was recreated).
    pub fn remove_tag_tombstone(&self, uid: &str, name: &str) -> SqlResult<usize> {
        if uid.is_empty() {
            self.conn.execute(
                "DELETE FROM deleted_tags WHERE uid = '' AND name = ?1",
                params![name],
            )
        } else {
            self.conn
                .execute("DELETE FROM deleted_tags WHERE uid = ?1", params![uid])
        }
    }

    /// Delete a local item by content_hash (triggered by remote tombstone).
    ///
    /// Transfer-station backing rows are local bookkeeping and are deliberately
    /// allowed to share a hash with a visible item; a remote tombstone for the
    /// visible content must not take the transfer row (and its cached file)
    /// with it.
    pub fn delete_item_by_hash(&self, content_hash: u64) -> SqlResult<bool> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM stale_item_observations WHERE item_id IN \
             (SELECT id FROM clipboard_items WHERE content_hash = ?1 AND meta_type != 'transfer')",
            params![content_hash as i64],
        )?;
        let affected = tx.execute(
            "DELETE FROM clipboard_items WHERE content_hash = ?1 AND meta_type != 'transfer'",
            params![content_hash as i64],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    /// Delete a local tag by name (triggered by remote tombstone).
    /// Also cleans up item_tags associations and touches affected items.
    pub fn delete_tag_by_name(&mut self, name: &str) -> SqlResult<bool> {
        let tx = self.conn.transaction()?;
        // --- Touch affected items ---
        tx.execute(
            "UPDATE clipboard_items SET updated_at = ?1
             WHERE id IN (SELECT it.item_id FROM item_tags it
                          INNER JOIN tags t ON t.id = it.tag_id
                          WHERE t.name = ?2)",
            rusqlite::params![chrono::Utc::now().to_rfc3339(), name],
        )?;
        // --- Delete item_tags associations ---
        tx.execute(
            "DELETE FROM item_tags WHERE tag_id IN (SELECT id FROM tags WHERE name = ?1)",
            params![name],
        )?;
        // --- Delete the tag ---
        let affected = tx.execute("DELETE FROM tags WHERE name = ?1", params![name])?;
        tx.commit()?;
        Ok(affected > 0)
    }

    /// Delete a local tag by sync uid (triggered by remote tombstone).
    /// Also cleans up item_tags associations and touches affected items.
    pub fn delete_tag_by_uid(&mut self, uid: &str) -> SqlResult<bool> {
        if uid.is_empty() {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE clipboard_items SET updated_at = ?1
             WHERE id IN (SELECT it.item_id FROM item_tags it
                          INNER JOIN tags t ON t.id = it.tag_id
                          WHERE t.uid = ?2)",
            rusqlite::params![chrono::Utc::now().to_rfc3339(), uid],
        )?;
        tx.execute(
            "DELETE FROM item_tags WHERE tag_id IN (SELECT id FROM tags WHERE uid = ?1)",
            params![uid],
        )?;
        let affected = tx.execute("DELETE FROM tags WHERE uid = ?1", params![uid])?;
        tx.commit()?;
        Ok(affected > 0)
    }

    /// Update tag with explicit timestamp (for sync merge).
    pub fn update_tag_with_timestamp(
        &self,
        id: i64,
        name: &str,
        color: &str,
        updated_at: &str,
    ) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE tags SET name = ?1, color = ?2, updated_at = ?3 WHERE id = ?4",
            params![name, color, updated_at, id],
        )?;
        Ok(())
    }

    /// Update tag uid and fields with explicit timestamp (for name fallback during sync merge).
    pub fn update_tag_uid_with_timestamp(
        &self,
        id: i64,
        uid: &str,
        name: &str,
        color: &str,
        updated_at: &str,
    ) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE tags SET uid = ?1, name = ?2, color = ?3, updated_at = ?4 WHERE id = ?5",
            params![uid, name, color, updated_at, id],
        )?;
        Ok(())
    }

    /// Move every item association from one tag onto another.
    ///
    /// Used when a sync rename would collide with a tag created independently
    /// on this device (`tags.name` is UNIQUE). When both tags point at the same
    /// item, the older `used_at` wins so the merged tag keeps its history.
    pub fn merge_tag_associations(&self, from_id: i64, into_id: i64) -> SqlResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO item_tags (tag_id, item_id, used_at)
             SELECT ?1, item_id, used_at FROM item_tags WHERE tag_id = ?2
             ON CONFLICT(tag_id, item_id) DO UPDATE SET used_at = MIN(used_at, excluded.used_at)",
            params![into_id, from_id],
        )?;
        tx.execute("DELETE FROM item_tags WHERE tag_id = ?1", params![from_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Create tag with explicit timestamp (for sync merge).
    /// Caller must ensure the tag does not already exist.
    pub fn create_tag_with_timestamp(
        &self,
        name: &str,
        color: &str,
        updated_at: &str,
    ) -> SqlResult<i64> {
        let uid = legacy_tag_uid(name);
        // --- Clear any existing tombstone — a remote device recreated this tag. ---
        let _ = self
            .conn
            .execute("DELETE FROM deleted_tags WHERE name = ?1", params![name]);
        self.conn.execute(
            "INSERT INTO tags (uid, name, color, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![uid, name, color, updated_at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Create tag with explicit sync uid and timestamp (for sync merge).
    pub fn create_tag_with_uid_and_timestamp(
        &self,
        uid: &str,
        name: &str,
        color: &str,
        updated_at: &str,
    ) -> SqlResult<i64> {
        let uid = if uid.is_empty() {
            legacy_tag_uid(name)
        } else {
            uid.to_string()
        };
        let _ = self.remove_tag_tombstone(&uid, name);
        self.conn.execute(
            "INSERT INTO tags (uid, name, color, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![uid, name, color, updated_at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Merge data from an external database into this one.
    ///
    /// Uses `ATTACH DATABASE` to merge the source database in-process:
    /// - Items are deduplicated by `content_hash` (last-writer-wins on `updated_at`).
    /// - Tags are deduplicated by `name` (last-writer-wins on `updated_at`).
    /// - Tag associations (`item_tags`) are resolved across databases by joining
    ///   on `content_hash` (items) and `name` (tags) to handle differing
    ///   auto-increment IDs.
    /// - Tombstone tables are merged with `INSERT OR IGNORE` (duplicates skipped
    ///   via UNIQUE indexes).
    ///
    /// The source database is never modified. Both databases must have been
    /// through `init_schema()` so that their schemas match (same columns).
    pub fn merge_from(&self, source_path: &Path) -> SqlResult<MergeStats> {
        // Ensure the current WAL is flushed before attaching another DB.
        self.checkpoint()?;

        let source_str = source_path.to_string_lossy();
        self.conn
            .execute("ATTACH DATABASE ?1 AS source", params![source_str.as_ref()])?;

        // Rollback on error: the merge is all-or-nothing, because callers
        // treat a failed merge as "target unchanged". Without this, the six
        // statements below would each auto-commit and leave a half-merged
        // target behind.
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = match self.merge_from_attached() {
            Ok(stats) => match self.conn.execute_batch("COMMIT") {
                Ok(()) => Ok(stats),
                Err(e) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    Err(e)
                }
            },
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        };
        let _ = self.conn.execute("DETACH DATABASE source", params![]);
        self.checkpoint()?;
        result
    }

    /// Inner merge logic — assumes `source` is already attached.
    fn merge_from_attached(&self) -> SqlResult<MergeStats> {
        // ── 1. Items: insert rows whose content_hash doesn't exist locally ──
        // Stale-cleanup protection fields (`existence_observed_at`,
        // `sync_pending`) are copied along: dropping them would either
        // permanently lose the capture-time existence evidence or turn a
        // not-yet-downloaded sync image into a deletable local image.
        let items_added = self.conn.execute(
            "INSERT INTO main.clipboard_items
             (content_type, full_text, content_hash, created_at, updated_at,
              image_path, rich_data, file_data, is_favorite, note,
              source_app_name, source_app_icon, image_width, image_height, size, meta_type,
              existence_observed_at, sync_pending, list_preview, list_preview_len)
             SELECT content_type, full_text, content_hash, created_at, updated_at,
                    image_path, rich_data, file_data, is_favorite, note,
                    source_app_name, source_app_icon, image_width, image_height, size,
                    COALESCE(meta_type, ''), existence_observed_at, sync_pending,
                    list_preview, list_preview_len
             FROM source.clipboard_items s
             WHERE NOT EXISTS (
                 SELECT 1 FROM main.clipboard_items m
                 WHERE m.content_hash = s.content_hash
                   AND (m.meta_type != 'transfer' OR s.meta_type = 'transfer')
             )",
            params![],
        )?;

        // ── 2. Items: update existing rows when source has a newer updated_at ──
        // The winning (newer) source record also wins on `sync_pending`, but
        // `existence_observed_at` follows the same non-empty-evidence rule as
        // `upsert`: an empty source value must not erase target evidence.
        let items_updated = self.conn.execute(
            "UPDATE main.clipboard_items
             SET content_type   = (SELECT s.content_type    FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 full_text      = (SELECT s.full_text       FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 updated_at     = (SELECT s.updated_at      FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 image_path     = (SELECT s.image_path      FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 rich_data      = (SELECT s.rich_data       FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 file_data      = (SELECT s.file_data       FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 is_favorite    = (SELECT s.is_favorite     FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 note           = (SELECT s.note            FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 source_app_name= (SELECT s.source_app_name FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 source_app_icon= (SELECT s.source_app_icon FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 image_width    = (SELECT s.image_width     FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 image_height   = (SELECT s.image_height    FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 size           = (SELECT s.size            FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 meta_type      = (SELECT COALESCE(s.meta_type, '') FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 existence_observed_at = (SELECT CASE WHEN s.existence_observed_at = '' THEN main.clipboard_items.existence_observed_at ELSE s.existence_observed_at END FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 sync_pending   = (SELECT s.sync_pending    FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 list_preview   = (SELECT s.list_preview    FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash),
                 list_preview_len = (SELECT s.list_preview_len FROM source.clipboard_items s WHERE s.content_hash = main.clipboard_items.content_hash)
             WHERE EXISTS (
                 SELECT 1 FROM source.clipboard_items s
                 WHERE s.content_hash = main.clipboard_items.content_hash
                   AND s.meta_type != 'transfer'
                   AND main.clipboard_items.meta_type != 'transfer'
                   AND s.updated_at > main.clipboard_items.updated_at
             )",
            params![],
        )?;

        // ── 3. Tags: insert sync uids that don't exist locally ──
        let tags_added = self.conn.execute(
            "INSERT INTO main.tags (uid, name, color, updated_at)
             SELECT uid, name, color, updated_at FROM source.tags
             WHERE uid NOT IN (SELECT uid FROM main.tags)
               AND name NOT IN (SELECT name FROM main.tags)",
            params![],
        )?;

        // ── 4. Tags: update existing rows when source has a newer updated_at ──
        let tags_updated = self.conn.execute(
            "UPDATE main.tags
             SET name       = (SELECT s.name       FROM source.tags s WHERE s.uid = main.tags.uid),
                 color      = (SELECT s.color      FROM source.tags s WHERE s.uid = main.tags.uid),
                 updated_at = (SELECT s.updated_at FROM source.tags s WHERE s.uid = main.tags.uid)
             WHERE EXISTS (
                 SELECT 1 FROM source.tags s
                 WHERE s.uid = main.tags.uid
                   AND s.updated_at > main.tags.updated_at
              )",
            params![],
        )?;

        // ── 5. Item-tag associations: resolve IDs across databases ──
        // source.item_tags → source.items (by id → content_hash) → main.items (by content_hash → id)
        // source.item_tags → source.tags  (by id → uid)          → main.tags  (by uid → id)
        self.conn.execute(
            "INSERT OR IGNORE INTO main.item_tags (tag_id, item_id, used_at)
             SELECT mt.id, mi.id, sit.used_at
             FROM source.item_tags sit
             JOIN source.tags            st  ON st.id  = sit.tag_id
             JOIN source.clipboard_items sci ON sci.id = sit.item_id
             JOIN main.clipboard_items   mi  ON mi.content_hash = sci.content_hash
                 AND ((sci.meta_type = 'transfer' AND mi.meta_type = 'transfer')
                   OR (sci.meta_type != 'transfer' AND mi.meta_type != 'transfer'))
             JOIN main.tags              mt  ON mt.uid          = st.uid",
            params![],
        )?;

        // ── 6. Tombstones: INSERT OR IGNORE (UNIQUE indexes prevent duplicates) ──
        self.conn.execute(
            "INSERT OR IGNORE INTO main.deleted_items (content_hash, deleted_at, device_name)
             SELECT content_hash, deleted_at, device_name FROM source.deleted_items",
            params![],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO main.deleted_tags (uid, name, deleted_at, device_name)
             SELECT uid, name, deleted_at, device_name FROM source.deleted_tags",
            params![],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO main.unfavorited_items (content_hash, unfavorited_at, device_name)
             SELECT content_hash, unfavorited_at, device_name FROM source.unfavorited_items",
            params![],
        )?;

        Ok(MergeStats {
            items_added,
            items_updated,
            tags_added,
            tags_updated,
        })
    }

    /// Rewrite cached absolute paths after the data directory moved.
    ///
    /// Copying a database to a new data directory (storage migration) keeps
    /// `image_path`, image `full_text` and `file_data` pointing at the old
    /// `<data>/images` / `<data>/file_cache` trees. Callers copy the files and
    /// then call this so previews and file entries keep working. Returns the
    /// number of rows that changed.
    pub fn remap_cached_paths(&self, old_data_dir: &Path, new_data_dir: &Path) -> SqlResult<usize> {
        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, image_path, full_text, file_data FROM clipboard_items \
                 WHERE image_path != '' OR file_data != ''",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            rows.collect::<SqlResult<Vec<_>>>()?
        };
        if rows.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = 0;
        for (id, image_path, full_text, file_data) in rows {
            let new_image =
                crate::core::paths::remap_cached_path(&image_path, old_data_dir, new_data_dir);
            let image_changed = new_image != image_path;
            let text_is_image_path =
                image_changed && !image_path.is_empty() && full_text == image_path;
            let new_text = if text_is_image_path {
                new_image.clone()
            } else {
                full_text
            };
            let (new_file_data, file_changed) = if file_data.is_empty() {
                (file_data, false)
            } else {
                match serde_json::from_str::<serde_json::Value>(&file_data) {
                    Ok(mut json) => {
                        crate::core::paths::remap_cached_paths_json(
                            &mut json,
                            old_data_dir,
                            new_data_dir,
                        );
                        let updated = json.to_string();
                        let changed = updated != file_data;
                        (updated, changed)
                    }
                    // Leave malformed payloads untouched rather than dropping them.
                    Err(_) => (file_data, false),
                }
            };
            if !image_changed && !text_is_image_path && !file_changed {
                continue;
            }
            tx.execute(
                "UPDATE clipboard_items SET image_path = ?1, full_text = ?2, file_data = ?3 \
                 WHERE id = ?4",
                params![new_image, new_text, new_file_data, id],
            )?;
            changed += 1;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Find clipboard items that are candidates for stale-item cleanup.
    /// Returns transfer-free file, native-path, and locally captured image
    /// items, together with their current observation state.
    ///
    /// The shared maintenance predicate keeps every user-curated row out, so
    /// favorites, tagged, noted and custom-hotkey items are never candidates.
    ///
    /// Rows whose `updated_at` cannot be parsed are counted and skipped
    /// instead of failing the whole batch, so one corrupt row cannot disable
    /// stale cleanup for every other item (see design §5.11).
    pub fn find_stale_item_candidates(&self) -> SqlResult<(Vec<StaleItemCandidate>, u32)> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT clipboard_items.id, clipboard_items.content_hash, \
                    clipboard_items.updated_at, clipboard_items.content_type, \
                    clipboard_items.full_text, clipboard_items.image_path, \
                    clipboard_items.file_data, clipboard_items.meta_type, \
                    clipboard_items.is_favorite, clipboard_items.existence_observed_at, \
                    clipboard_items.sync_pending, \
                    obs.content_hash, obs.item_updated_at, obs.first_missing_at, \
                    obs.last_checked_at, obs.consecutive_missing_count, obs.last_status, \
                    obs.last_reason \
             FROM clipboard_items \
             LEFT JOIN stale_item_observations obs ON obs.item_id = clipboard_items.id \
             WHERE {MAINTENANCE_DELETABLE_PREDICATE} \
               AND (clipboard_items.content_type = 'file' \
                    OR clipboard_items.content_type = 'image' \
                    OR clipboard_items.meta_type = 'path') \
             ORDER BY clipboard_items.id",
        ))?;

        let mut skipped: u32 = 0;
        let candidates: Vec<StaleItemCandidate> = stmt
            .query_map([], |row| {
                let content_type_str: String = row.get(3)?;
                let is_favorite_int: i32 = row.get(8)?;
                let observation = match row.get::<_, Option<String>>(13)? {
                    Some(first_missing_raw) => {
                        // A corrupt timestamp or an out-of-range missing count
                        // must not be treated as "long ago / huge count" (that
                        // would bypass the grace period). Treat the whole
                        // observation as absent so the counter restarts.
                        let first_missing_at = first_missing_raw
                            .parse::<chrono::DateTime<chrono::Utc>>()
                            .ok();
                        let item_updated_at = row
                            .get::<_, Option<String>>(12)?
                            .unwrap_or_default()
                            .parse::<chrono::DateTime<chrono::Utc>>()
                            .ok();
                        let count_raw = row.get::<_, Option<i64>>(15)?.unwrap_or(0);
                        let count_ok = (0..=STALE_OBSERVATION_COUNT_MAX).contains(&count_raw);
                        match (first_missing_at, item_updated_at, count_ok) {
                            (Some(first_missing_at), Some(item_updated_at), true) => {
                                Some(crate::core::cache_cleanup::StaleObservation {
                                    item_id: row.get(0)?,
                                    content_hash: row.get::<_, Option<i64>>(11)?.unwrap_or(0)
                                        as u64,
                                    item_updated_at,
                                    first_missing_at,
                                    last_checked_at: row
                                        .get::<_, Option<String>>(14)?
                                        .unwrap_or_default()
                                        .parse::<chrono::DateTime<chrono::Utc>>()
                                        .unwrap_or(chrono::DateTime::UNIX_EPOCH),
                                    consecutive_missing_count: count_raw as u32,
                                    last_status: row.get(16).unwrap_or_default(),
                                    last_reason: row.get(17).unwrap_or_default(),
                                })
                            }
                            _ => None,
                        }
                    }
                    None => None,
                };
                Ok(StaleItemCandidate {
                    id: row.get(0)?,
                    content_hash: row.get::<_, i64>(1)? as u64,
                    updated_at: {
                        let s: String = row.get(2)?;
                        s.parse::<chrono::DateTime<chrono::Utc>>()
                            .map_err(|error| {
                                rusqlite::Error::FromSqlConversionFailure(
                                    2,
                                    rusqlite::types::Type::Text,
                                    Box::new(error),
                                )
                            })?
                    },
                    content_type: crate::core::types::ContentType::from_str(&content_type_str),
                    full_text: row.get(4).unwrap_or_default(),
                    image_path: row.get(5).unwrap_or_default(),
                    file_data: row.get(6).unwrap_or_default(),
                    meta_type: row.get(7).unwrap_or_default(),
                    is_favorite: is_favorite_int != 0,
                    existence_observed_at: row.get(9).unwrap_or_default(),
                    sync_pending: row.get::<_, Option<i64>>(10)?.unwrap_or(0) != 0,
                    observation,
                })
            })?
            .filter_map(|result| match result {
                Ok(candidate) => Some(candidate),
                Err(error) => {
                    log::warn!("find_stale_item_candidates: skipping row: {error}");
                    skipped += 1;
                    None
                }
            })
            .collect();

        Ok((candidates, skipped))
    }

    /// Delete confirmed-stale items in a transaction with identity re-check.
    ///
    /// Each candidate is re-checked within the transaction using
    /// `id + content_hash + updated_at` to ensure the record hasn't changed
    /// since the filesystem scan, and must still match the shared maintenance
    /// predicate so an item curated after the scan is kept. Sync tombstones are
    /// written for items within the sync scope.
    pub fn delete_stale_items(
        &self,
        confirmed: &[ConfirmedStaleItem],
        sync_scope: Option<&CleanupSyncScope>,
    ) -> SqlResult<DeleteItemsResult> {
        use crate::core::types::ContentType;

        type StaleDeleteRow = (String, String, String, String);

        if confirmed.is_empty() {
            return Ok(DeleteItemsResult::default());
        }

        let now = chrono::Utc::now().to_rfc3339();
        let device_name = sync_scope.map(|s| s.device_name.as_str()).unwrap_or("");
        let mut deleted: u32 = 0;
        let mut tombstones_written: u32 = 0;
        let mut hotkey_ids: Vec<i64> = Vec::new();
        let mut deleted_file_paths: Vec<String> = Vec::new();

        // Process in batches of 100.
        for chunk in confirmed.chunks(100) {
            let tx = self.conn.unchecked_transaction()?;

            for item in chunk {
                // Re-check database identity + invariant safety guards and read
                // the fields needed for deletion. Filesystem validity has
                // already been established by the stale scan; repeating that
                // classification here can make an eligible item impossible to
                // clean when an external application's temporary file changes
                // between the scan and this transaction.
                let mut stmt = tx.prepare(&format!(
                    "SELECT updated_at, content_type, file_data, custom_hotkey \
                     FROM clipboard_items \
                     WHERE id = ?1 AND content_hash = ?2 \
                       AND {MAINTENANCE_DELETABLE_PREDICATE}",
                ))?;

                let row: Option<StaleDeleteRow> = stmt
                    .query_row(params![item.id, item.content_hash as i64], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2).unwrap_or_default(),
                            row.get(3).unwrap_or_default(),
                        ))
                    })
                    .optional()?;

                let Some((updated_at_str, content_type_str, file_data, custom_hotkey)) = row else {
                    continue; // Record changed — skip this item.
                };
                drop(stmt);

                let Ok(updated_at) = updated_at_str.parse::<chrono::DateTime<chrono::Utc>>() else {
                    continue;
                };
                if updated_at != item.expected_updated_at {
                    continue;
                }

                let content_type = ContentType::from_str(&content_type_str);
                if !custom_hotkey.is_empty() {
                    hotkey_ids.push(item.id);
                }

                // Write sync tombstone if applicable.
                if let Some(scope) = sync_scope {
                    if crate::core::sync_scope::item_in_sync_scope(
                        content_type,
                        false, // is_favorite is always 0 here
                        scope.include_images,
                        scope.favorites_only,
                    ) {
                        tx.execute(
                            "INSERT INTO deleted_items (content_hash, deleted_at, device_name) \
                             VALUES (?1, ?2, ?3) \
                             ON CONFLICT(content_hash) DO UPDATE SET \
                               deleted_at = excluded.deleted_at, \
                               device_name = excluded.device_name",
                            params![item.content_hash as i64, &now, device_name],
                        )?;
                        tombstones_written += 1;
                    }
                }

                if content_type == ContentType::File {
                    deleted_file_paths.extend(
                        FileData::from_json(&file_data)
                            .files
                            .into_iter()
                            .map(|file| file.path),
                    );
                }

                // Delete observation, item_tags and the item itself.
                tx.execute(
                    "DELETE FROM stale_item_observations WHERE item_id = ?1",
                    params![item.id],
                )?;
                tx.execute("DELETE FROM item_tags WHERE item_id = ?1", params![item.id])?;
                tx.execute(
                    "DELETE FROM clipboard_items WHERE id = ?1",
                    params![item.id],
                )?;
                deleted += 1;
            }

            tx.commit()?;
        }

        Ok(DeleteItemsResult {
            deleted_items: deleted,
            deleted_hotkey_item_ids: hotkey_ids,
            deleted_file_paths,
            tombstones_written,
        })
    }

    /// Clear all non-transfer clipboard history in a single transaction.
    ///
    /// Items that are favorites, tagged, or noted are retained unless their
    /// matching `include_*` flag is set. An item carrying several of those
    /// markers is deleted only when all of its matching flags are enabled.
    ///
    /// Writes deletion tombstones for all protocol-syncable content types
    /// (text, rich_text, image) to prevent history from flowing back from
    /// other devices. File items are excluded from tombstones but still
    /// deleted locally.
    pub fn clear_clipboard_history(
        &self,
        device_name: &str,
        include_favorites: bool,
        include_tagged: bool,
        include_noted: bool,
    ) -> SqlResult<ClearClipboardResult> {
        let now = chrono::Utc::now().to_rfc3339();

        let tx = self.conn.unchecked_transaction()?;

        // Read all non-transfer items before deletion. Categorized items are
        // protected unless the user explicitly opts into deleting them.
        let mut stmt = tx.prepare(&format!(
            "SELECT id, content_hash, content_type, is_favorite, custom_hotkey, file_data \
             FROM clipboard_items \
             WHERE {CLEAR_HISTORY_SELECTION_PREDICATE}"
        ))?;

        struct ItemRow {
            id: i64,
            content_hash: i64,
            content_type: String,
            is_favorite: bool,
            custom_hotkey: String,
            file_data: String,
        }

        let rows: Vec<ItemRow> = stmt
            .query_map(
                params![include_favorites, include_tagged, include_noted],
                |row| {
                    let is_fav: i32 = row.get(3)?;
                    Ok(ItemRow {
                        id: row.get(0)?,
                        content_hash: row.get(1)?,
                        content_type: row.get(2)?,
                        is_favorite: is_fav != 0,
                        custom_hotkey: row.get(4).unwrap_or_default(),
                        file_data: row.get(5).unwrap_or_default(),
                    })
                },
            )?
            .collect::<SqlResult<Vec<_>>>()?;
        drop(stmt);

        if rows.is_empty() {
            tx.commit()?;
            return Ok(ClearClipboardResult::default());
        }

        let mut deleted_items: u32 = 0;
        let mut deleted_favorites: u32 = 0;
        let mut tombstones_written: u32 = 0;
        let mut hotkey_ids: Vec<i64> = Vec::new();
        let mut deleted_file_paths: Vec<String> = Vec::new();

        // Write tombstones for all protocol-syncable types.
        let syncable_types = ["plain_text", "rich_text", "image"];
        for row in &rows {
            if syncable_types.contains(&row.content_type.as_str()) {
                tx.execute(
                    "INSERT INTO deleted_items (content_hash, deleted_at, device_name) \
                     VALUES (?1, ?2, ?3) \
                     ON CONFLICT(content_hash) DO UPDATE SET \
                       deleted_at = excluded.deleted_at, \
                       device_name = excluded.device_name",
                    params![row.content_hash, &now, device_name],
                )?;
                tombstones_written += 1;
            }

            if row.content_type == ContentType::File.as_str() {
                deleted_file_paths.extend(
                    FileData::from_json(&row.file_data)
                        .files
                        .into_iter()
                        .map(|file| file.path),
                );
            }

            if row.is_favorite {
                deleted_favorites += 1;
            }

            if !row.custom_hotkey.is_empty() {
                hotkey_ids.push(row.id);
            }

            deleted_items += 1;
        }

        // Delete all item_tags and stale observations for these items.
        let item_ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        for chunk in item_ids.chunks(100) {
            let placeholders: Vec<String> = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect();
            let sql = format!(
                "DELETE FROM item_tags WHERE item_id IN ({})",
                placeholders.join(",")
            );
            let params_refs: Vec<&dyn rusqlite::types::ToSql> = chunk
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            tx.execute(&sql, params_refs.as_slice())?;
        }
        for chunk in item_ids.chunks(100) {
            let placeholders: Vec<String> = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect();
            let sql = format!(
                "DELETE FROM stale_item_observations WHERE item_id IN ({})",
                placeholders.join(",")
            );
            let params_refs: Vec<&dyn rusqlite::types::ToSql> = chunk
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            tx.execute(&sql, params_refs.as_slice())?;
        }

        // Delete all clipboard_items.
        for chunk in item_ids.chunks(100) {
            let placeholders: Vec<String> = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect();
            let sql = format!(
                "DELETE FROM clipboard_items WHERE id IN ({})",
                placeholders.join(",")
            );
            let params_refs: Vec<&dyn rusqlite::types::ToSql> = chunk
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            tx.execute(&sql, params_refs.as_slice())?;
        }

        tx.commit()?;

        Ok(ClearClipboardResult {
            deleted_items,
            deleted_favorites,
            deleted_hotkey_item_ids: hotkey_ids,
            deleted_file_paths,
            tombstones_written,
        })
    }
}

fn rfc3339_newer_str(a: &str, b: &str) -> bool {
    match (
        a.parse::<chrono::DateTime<chrono::Utc>>(),
        b.parse::<chrono::DateTime<chrono::Utc>>(),
    ) {
        (Ok(a), Ok(b)) => a > b,
        _ => a > b,
    }
}

fn rfc3339_newer_or_equal_str(a: &str, b: &str) -> bool {
    match (
        a.parse::<chrono::DateTime<chrono::Utc>>(),
        b.parse::<chrono::DateTime<chrono::Utc>>(),
    ) {
        (Ok(a), Ok(b)) => a >= b,
        _ => a >= b,
    }
}

fn row_to_item(row: &rusqlite::Row<'_>) -> SqlResult<ClipboardItem> {
    let ct_str: String = row.get(1)?;
    // Lazy reclassification: if migration v4 hasn't been applied yet (legacy DB),
    // normalize link/path/color content_type to plain_text with the corresponding
    // meta_type. Only sets meta_type when it's empty to avoid overwriting.
    let (ct_str, lazy_meta) = match ct_str.as_str() {
        "link" => ("plain_text".to_string(), Some("link")),
        "path" => ("plain_text".to_string(), Some("path")),
        "color" => ("plain_text".to_string(), Some("color")),
        _ => (ct_str, None),
    };
    let created_str: String = row.get(4)?;
    let updated_str: String = row.get(5)?;
    let image_path: String = row.get(6).unwrap_or_default();
    let rich_data: String = row.get(7).unwrap_or_default();
    let file_data: String = row.get(8).unwrap_or_default();
    let is_favorite: i32 = row.get(9).unwrap_or(0);
    let note: String = row.get(10).unwrap_or_default();
    let source_app_name: String = row.get(11).unwrap_or_default();
    let source_app_icon: String = row.get(12).unwrap_or_default();
    let image_width: i32 = row.get(13).unwrap_or(0);
    let image_height: i32 = row.get(14).unwrap_or(0);
    let size: i64 = row.get(15).unwrap_or(0);
    let meta_type: String = row.get(16).unwrap_or_default();
    let meta_type = if meta_type.is_empty() {
        lazy_meta.map(|s| s.to_string()).unwrap_or(meta_type)
    } else {
        meta_type
    };
    Ok(ClipboardItem {
        id: row.get(0)?,
        content_type: ContentType::from_str(&ct_str),
        full_text: row.get(2)?,
        content_hash: row.get::<_, i64>(3)? as u64,
        created_at: created_str.parse().unwrap_or_else(|_| {
            log::warn!("[db] unparseable created_at timestamp: {created_str:?}");
            chrono::DateTime::UNIX_EPOCH
        }),
        updated_at: updated_str.parse().unwrap_or_else(|_| {
            log::warn!("[db] unparseable updated_at timestamp: {updated_str:?}");
            chrono::DateTime::UNIX_EPOCH
        }),
        image_path,
        image_width: image_width as u32,
        image_height: image_height as u32,
        rich_data,
        file_data,
        is_favorite: is_favorite != 0,
        note,
        source_app_name,
        source_app_icon,
        size,
        tags: Vec::new(), // filled later via batch query
        meta_type,
        custom_hotkey: row.get(17).unwrap_or_default(),
        custom_hotkey_format: row.get(18).unwrap_or_default(),
        existence_observed_at: row.get(19).unwrap_or_default(),
        pinned: row.get::<_, i32>(20).unwrap_or(0) != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::RichData;

    #[test]
    fn source_choices_reuse_cached_metadata_until_database_changes() {
        let db = Database::open(":memory:").unwrap();
        insert_item(&db, 1, "one", "2026-01-01T00:00:00Z");
        insert_item(&db, 2, "two", "2026-01-01T00:00:00Z");
        db.conn
            .execute("UPDATE clipboard_items SET source_app_name = 'Editor'", [])
            .unwrap();
        let first = db.source_apps().unwrap();
        assert_eq!(first.names, ["Editor"]);
        db.load_filtered(&ClipboardFilters::default(), 200, "updated_at")
            .unwrap();
        assert!(Arc::ptr_eq(&first, &db.source_apps().unwrap()));
        db.conn
            .execute(
                "UPDATE clipboard_items SET source_app_name = 'Browser' WHERE content_hash = 1",
                [],
            )
            .unwrap();
        let changed = db.source_apps().unwrap();
        assert!(!Arc::ptr_eq(&first, &changed));
        assert_eq!(changed.names, ["Browser", "Editor"]);
        db.conn
            .execute("DELETE FROM clipboard_items WHERE content_hash = 1", [])
            .unwrap();
        assert_eq!(db.source_app_names().unwrap(), ["Editor"]);
    }

    #[test]
    fn source_choices_refresh_after_another_connection_commits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sources.db");
        let db = Database::open(path.to_str().unwrap()).unwrap();
        insert_item(&db, 1, "one", "2026-01-01T00:00:00Z");
        db.conn
            .execute("UPDATE clipboard_items SET source_app_name = 'Editor'", [])
            .unwrap();
        let first = db.source_apps().unwrap();
        let other = Connection::open(&path).unwrap();
        other
            .execute("UPDATE clipboard_items SET source_app_name = 'Browser'", [])
            .unwrap();
        let changed = db.source_apps().unwrap();
        assert!(!Arc::ptr_eq(&first, &changed));
        assert_eq!(changed.names, ["Browser"]);
    }

    static TEMP_DB_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_db(name: &str) -> (std::path::PathBuf, Database) {
        let counter = TEMP_DB_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "clippi-merge-test-{}-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            counter
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("clippi.db");
        // Remove stale file if present.
        let _ = std::fs::remove_file(&path);
        let db = Database::open(&path.to_string_lossy()).unwrap();
        (path, db)
    }

    fn insert_item(db: &Database, hash: u64, text: &str, updated: &str) {
        db.conn.execute(
            "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
             VALUES ('plain_text', ?1, ?2, ?3, ?4, '')",
            rusqlite::params![text, hash as i64, updated, updated],
        )
        .unwrap();
    }

    /// 一页 id 全绑进一条 `IN (?,…)` 会超过 SQLite 的变量上限（32766）；
    /// 标签查询必须分批，且分批之后一行标签都不能漏。
    #[test]
    fn tags_for_a_large_page_are_fetched_in_batches() {
        let db = Database::open(":memory:").unwrap();
        let tag_id = db.create_tag("work", "#FF0000").unwrap();
        let mut ids = Vec::new();
        for hash in 1..=5u64 {
            insert_item(&db, hash, "text", "2026-01-01T00:00:00Z");
            let id = db.get_by_hash(hash).unwrap().unwrap().id;
            db.add_item_tag(id, tag_id).unwrap();
            ids.push(id);
        }
        // batch=2 强制拆成三次查询，等价于真实页面的分批路径。
        let map = db.get_tags_for_items_batched(&ids, 2).unwrap();
        assert_eq!(map.len(), ids.len());
        for id in &ids {
            let tags = &map[id];
            assert_eq!(tags.len(), 1);
            assert_eq!(tags[0].name, "work");
        }
        assert!(db.get_tags_for_items(&[]).unwrap().is_empty());
    }

    #[test]
    fn clipboard_item_count_ignores_transfer_rows() {
        let db = Database::open(":memory:").unwrap();
        insert_item(&db, 1, "first", "2026-01-01T00:00:00Z");
        insert_item(&db, 2, "second", "2026-01-02T00:00:00Z");
        assert_eq!(db.count_clipboard_items().unwrap(), 2);

        // 中转站条目是文件清单，不算剪贴数据。
        db.conn
            .execute(
                "UPDATE clipboard_items SET meta_type = 'transfer' WHERE content_hash = 2",
                [],
            )
            .unwrap();
        assert_eq!(db.count_clipboard_items().unwrap(), 1);
    }

    #[test]
    fn keyword_scan_page_omits_inline_icon_until_backfilled() {
        let (_path, db) = temp_db("scan-icon");
        insert_item(&db, 1, "alpha", "2026-01-01T00:00:00Z");
        insert_item(&db, 2, "beta", "2026-01-02T00:00:00Z");
        db.conn
            .execute(
                "UPDATE clipboard_items SET source_app_name = 'Editor', source_app_icon = 'QUJD'",
                [],
            )
            .unwrap();

        let filters = ClipboardFilters::default();
        let mut page = db
            .load_filtered_scan_page_with_tags(&filters, 10, 0, "updated_at")
            .unwrap();
        assert_eq!(page.len(), 2);
        assert!(page.iter().all(|item| item.source_app_name == "Editor"));
        assert!(
            page.iter().all(|item| item.source_app_icon.is_empty()),
            "the scan payload must not carry the inline icon"
        );

        db.fill_source_app_icons(&mut page).unwrap();
        assert!(page.iter().all(|item| item.source_app_icon == "QUJD"));

        // The other read paths keep the icon inline: only the scan payload is
        // trimmed, so display behaviour is unchanged.
        let full = db.get_by_id(page[0].id).unwrap().unwrap();
        assert_eq!(full.source_app_icon, "QUJD");
    }

    #[test]
    fn migration_checkpoint_rejects_busy_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let db = Database::open(path.to_str().unwrap()).unwrap();
        db.conn
            .busy_timeout(std::time::Duration::from_millis(50))
            .unwrap();
        insert_item(&db, 1, "first", "2026-01-01T00:00:00Z");
        let reader = rusqlite::Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let _: i64 = reader
            .query_row("SELECT count(*) FROM clipboard_items", [], |row| row.get(0))
            .unwrap();
        insert_item(&db, 2, "second", "2026-01-02T00:00:00Z");
        assert!(db.checkpoint_for_migration().is_err());
        reader.execute_batch("COMMIT").unwrap();
        db.checkpoint_for_migration().unwrap();
    }

    fn insert_tag(db: &Database, name: &str, color: &str, updated: &str) -> i64 {
        let uid = legacy_tag_uid(name);
        db.conn
            .execute(
                "INSERT INTO tags (uid, name, color, updated_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![uid, name, color, updated],
            )
            .unwrap();
        db.conn.last_insert_rowid()
    }

    fn tag_item(db: &Database, item_id: i64, tag_id: i64) {
        db.conn
            .execute(
                "INSERT INTO item_tags (tag_id, item_id, used_at) VALUES (?1, ?2, datetime('now'))",
                rusqlite::params![tag_id, item_id],
            )
            .unwrap();
    }

    fn count_items(db: &Database) -> usize {
        db.conn
            .query_row("SELECT COUNT(*) FROM clipboard_items", [], |r| {
                r.get::<_, usize>(0)
            })
            .unwrap()
    }

    fn item_id(db: &Database, hash: u64) -> i64 {
        db.conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = ?1",
                rusqlite::params![hash as i64],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn remaining_texts(db: &Database) -> Vec<String> {
        db.conn
            .prepare("SELECT full_text FROM clipboard_items ORDER BY created_at ASC")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    fn count_tags(db: &Database) -> usize {
        db.conn
            .query_row("SELECT COUNT(*) FROM tags", [], |r| r.get::<_, usize>(0))
            .unwrap()
    }

    #[test]
    fn deleting_an_item_cascades_its_tag_links() {
        let db = Database::open(":memory:").unwrap();
        insert_item(&db, 1, "tagged", "2026-01-01T00:00:00Z");
        let id = item_id(&db, 1);
        let tag_id = db.create_tag("work", "#FF0000").unwrap();
        db.add_item_tag(id, tag_id).unwrap();

        db.delete_item(id).unwrap();

        let links: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM item_tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(links, 0, "item_tags must not outlive their item");
        assert_eq!(count_tags(&db), 1, "the tag itself must survive");
    }

    #[test]
    fn merging_tag_associations_moves_links_and_keeps_earliest_use() {
        let db = Database::open(":memory:").unwrap();
        insert_item(&db, 1, "one", "2026-01-01T00:00:00Z");
        insert_item(&db, 2, "two", "2026-01-01T00:00:00Z");
        let from = db.create_tag("from", "#111111").unwrap();
        let into = db.create_tag("into", "#222222").unwrap();
        let one = item_id(&db, 1);
        let two = item_id(&db, 2);
        db.conn
            .execute(
                "INSERT INTO item_tags (tag_id, item_id, used_at) VALUES
                 (?1, ?2, '2026-01-02T00:00:00Z'),
                 (?1, ?3, '2026-01-05T00:00:00Z'),
                 (?4, ?3, '2026-01-01T00:00:00Z')",
                rusqlite::params![from, one, two, into],
            )
            .unwrap();

        db.merge_tag_associations(from, into).unwrap();

        let links: Vec<(i64, i64, String)> = db
            .conn
            .prepare("SELECT tag_id, item_id, used_at FROM item_tags ORDER BY item_id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(links.len(), 2);
        assert!(links.iter().all(|(tag_id, _, _)| *tag_id == into));
        assert_eq!(links[0].2, "2026-01-02T00:00:00Z");
        assert_eq!(links[1].2, "2026-01-01T00:00:00Z");
    }

    #[test]
    fn create_tag_clears_a_tombstone_recorded_under_the_old_uid() {
        let db = Database::open(":memory:").unwrap();
        db.record_tag_deletion("old-uid", "work", "2026-01-01T00:00:00Z", "a")
            .unwrap();

        db.create_tag("work", "#FF0000").unwrap();

        let remaining: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM deleted_tags WHERE name = 'work'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0, "recreating a tag must clear its tombstone");
    }

    #[test]
    fn record_tag_deletion_upserts_by_uid() {
        let (_path, db) = temp_db("tag-tombstone-upsert");
        db.record_tag_deletion("tag-1", "old", "2026-01-01T00:00:00Z", "a")
            .unwrap();
        db.record_tag_deletion("tag-1", "new", "2026-01-02T00:00:00Z", "b")
            .unwrap();

        let row: (String, String, String, String) = db
            .conn
            .query_row(
                "SELECT uid, name, deleted_at, device_name FROM deleted_tags",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(row.0, "tag-1");
        assert_eq!(row.1, "new");
        assert_eq!(row.2, "2026-01-02T00:00:00Z");
        assert_eq!(row.3, "b");
    }

    // ── merge_from tests ──

    #[test]
    fn merge_adds_new_items() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        insert_item(&src, 100, "hello", "2025-01-01T00:00:00Z");
        // Target has different item
        insert_item(&tgt, 200, "world", "2025-01-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.items_added, 1);
        assert_eq!(stats.items_updated, 0);
        assert_eq!(count_items(&tgt), 2); // both items present
    }

    #[test]
    fn merge_rolls_back_when_a_later_statement_fails() {
        let (src_path, src) = temp_db("src-rollback");
        let (_tgt_path, tgt) = temp_db("tgt-rollback");

        insert_item(&src, 100, "hello", "2025-01-01T00:00:00Z");
        insert_item(&tgt, 200, "world", "2025-01-01T00:00:00Z");

        // Step 1 would insert the source item, step 5 then fails on the
        // missing table. The merge must leave the target untouched.
        src.conn.execute_batch("DROP TABLE item_tags").unwrap();
        assert!(tgt.merge_from(&src_path).is_err());
        assert_eq!(count_items(&tgt), 1);
    }

    #[test]
    fn remap_cached_paths_rewrites_image_and_file_data_paths() {
        let (_path, db) = temp_db("remap");
        let old = std::env::temp_dir().join("clippi-remap-old");
        let new = std::env::temp_dir().join("clippi-remap-new");
        let image = old.join("images").join("a.png");
        let cached = old.join("file_cache").join("doc.txt");
        let file_data =
            serde_json::json!({"files": [{"name": "doc.txt", "path": cached}]}).to_string();
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, file_data) \
                 VALUES ('image', ?1, 9001, '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z', ?1, ?2)",
                rusqlite::params![image.to_string_lossy(), file_data],
            )
            .unwrap();

        assert_eq!(db.remap_cached_paths(&old, &new).unwrap(), 1);

        let (image_path, full_text, file_data): (String, String, String) = db
            .conn
            .query_row(
                "SELECT image_path, full_text, file_data FROM clipboard_items \
                 WHERE content_hash = 9001",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            image_path,
            new.join("images").join("a.png").to_string_lossy()
        );
        assert_eq!(full_text, image_path);
        let json: serde_json::Value = serde_json::from_str(&file_data).unwrap();
        assert_eq!(
            json["files"][0]["path"].as_str().unwrap(),
            new.join("file_cache").join("doc.txt").to_string_lossy()
        );

        // A second pass has nothing left to rewrite.
        assert_eq!(db.remap_cached_paths(&old, &new).unwrap(), 0);
    }

    #[test]
    fn merge_keeps_transfer_backing_rows_separate_from_ordinary_items() {
        let (src_path, src) = temp_db("src-transfer-merge");
        let (_tgt_path, tgt) = temp_db("tgt-transfer-merge");

        // Source has the visible history row; the target only has the hidden
        // transfer backing row, which deliberately shares its content hash.
        insert_item(&src, 100, "file.bin", "2026-02-01T00:00:00Z");
        tgt.conn
            .execute(
                "INSERT INTO clipboard_items
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('file', 'file.bin', 100, '2026-01-01T00:00:00Z',
                         '2026-01-01T00:00:00Z', 'transfer')",
                [],
            )
            .unwrap();

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.items_added, 1, "the ordinary row must be added");
        assert_eq!(count_items(&tgt), 2);

        let transfer: i64 = tgt
            .conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items
                 WHERE content_hash = 100 AND meta_type = 'transfer'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let ordinary: i64 = tgt
            .conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items
                 WHERE content_hash = 100 AND meta_type != 'transfer'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!((ordinary, transfer), (1, 1));

        // A newer source row updates the ordinary row only; the transfer
        // backing row must not be rewritten or trip the unique index.
        src.conn
            .execute(
                "UPDATE clipboard_items SET updated_at = '2026-03-01T00:00:00Z'
                 WHERE content_hash = 100",
                [],
            )
            .unwrap();
        tgt.merge_from(&src_path).unwrap();
        assert_eq!(count_items(&tgt), 2);
        let transfer_meta: String = tgt
            .conn
            .query_row(
                "SELECT meta_type FROM clipboard_items
                 WHERE content_hash = 100 AND meta_type = 'transfer'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(transfer_meta, "transfer");
    }

    #[test]
    fn hash_lookup_prefers_the_ordinary_row_over_transfer_backing() {
        let db = Database::open(":memory:").unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('file', 'file.bin', 77, '2026-01-01T00:00:00Z',
                         '2026-01-01T00:00:00Z', 'transfer')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'file.bin', 77, '2026-01-02T00:00:00Z',
                         '2026-01-02T00:00:00Z', '')",
                [],
            )
            .unwrap();

        let item = db.get_by_hash(77).unwrap().unwrap();
        assert_ne!(item.meta_type, "transfer");
        assert_eq!(item.content_type, ContentType::PlainText);
    }

    #[test]
    fn hash_deletion_leaves_transfer_backing_rows_alone() {
        let db = Database::open(":memory:").unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('file', 'file.bin', 88, '2026-01-01T00:00:00Z',
                         '2026-01-01T00:00:00Z', 'transfer')",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'file.bin', 88, '2026-01-02T00:00:00Z',
                         '2026-01-02T00:00:00Z', '')",
                [],
            )
            .unwrap();

        assert!(db.delete_item_by_hash(88).unwrap());
        let remaining = db.get_by_hash(88).unwrap().unwrap();
        assert_eq!(remaining.meta_type, "transfer");
        assert_eq!(db.get_transfer_items().unwrap().len(), 1);
    }

    #[test]
    fn merge_skips_duplicate_by_hash() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        insert_item(&src, 100, "hello", "2025-01-01T00:00:00Z");
        insert_item(&tgt, 100, "hello-old", "2024-06-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.items_added, 0);
        // Source is newer → should update
        assert_eq!(stats.items_updated, 1);
        assert_eq!(count_items(&tgt), 1);
    }

    #[test]
    fn merge_preserves_newer_target_item() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        // Source has older version
        insert_item(&src, 100, "hello-old", "2024-06-01T00:00:00Z");
        // Target has newer version
        insert_item(&tgt, 100, "hello-new", "2025-01-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.items_added, 0);
        assert_eq!(stats.items_updated, 0); // source is older, no update
        assert_eq!(count_items(&tgt), 1);

        // Verify target text wasn't changed.
        let text: String = tgt
            .conn
            .query_row(
                "SELECT full_text FROM clipboard_items WHERE content_hash = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(text, "hello-new");
    }

    #[test]
    fn merge_preserves_cleanup_protection_fields() {
        // Stale-cleanup protection fields must survive a database merge:
        // 100 is a new row (INSERT path), 101 is updated by a newer source
        // row, 102 is updated by a source row without existence evidence.
        let (src_path, src) = temp_db("src-protect");
        let (_tgt_path, tgt) = temp_db("tgt-protect");

        // 100: only in source — carry over evidence + pending flag.
        src.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at, sync_pending) \
                 VALUES ('image', '', 100, '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z', \
                         '/tmp/src/100.png', 'Sync', 'icon', '2025-01-01T00:00:00Z', 1)",
                [],
            )
            .unwrap();

        // 101: target is older and locally captured (pending=0); the newer
        // source row points at a not-yet-downloaded sync blob (pending=1).
        // The winning source record must win on sync_pending, otherwise the
        // merged row pairs a missing blob path with an unprotected state.
        tgt.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at, sync_pending) \
                 VALUES ('image', '', 101, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', \
                         '/tmp/tgt/101.png', 'Local App', 'icon', '2024-01-01T00:00:00Z', 0)",
                [],
            )
            .unwrap();
        src.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at, sync_pending) \
                 VALUES ('image', '', 101, '2024-01-01T00:00:00Z', '2025-01-01T00:00:00Z', \
                         '/tmp/src/101.png', '', '', '2025-01-01T00:00:00Z', 1)",
                [],
            )
            .unwrap();

        // 102: target has capture evidence, the newer source row has none —
        // the non-empty evidence rule must keep the target value.
        tgt.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at, sync_pending) \
                 VALUES ('image', '', 102, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', \
                         '/tmp/tgt/102.png', 'Local App', 'icon', '2024-01-01T00:00:00Z', 0)",
                [],
            )
            .unwrap();
        src.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at, sync_pending) \
                 VALUES ('image', '', 102, '2024-01-01T00:00:00Z', '2025-01-01T00:00:00Z', \
                         '/tmp/src/102.png', '', '', '', 0)",
                [],
            )
            .unwrap();

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.items_added, 1);
        assert_eq!(stats.items_updated, 2);

        let row = |hash: i64| -> (String, i64) {
            tgt.conn
                .query_row(
                    "SELECT existence_observed_at, sync_pending FROM clipboard_items \
                     WHERE content_hash = ?1",
                    [hash],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap()
        };

        // 100: new row keeps both protection fields.
        assert_eq!(row(100), ("2025-01-01T00:00:00Z".to_string(), 1));
        // 101: newer source record wins on sync_pending and evidence.
        assert_eq!(row(101), ("2025-01-01T00:00:00Z".to_string(), 1));
        // 102: empty source evidence must not erase target evidence.
        assert_eq!(row(102), ("2024-01-01T00:00:00Z".to_string(), 0));
    }

    #[test]
    fn merge_adds_new_tags() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        insert_tag(&src, "rust", "#FF0000", "2025-01-01T00:00:00Z");
        insert_tag(&tgt, "golang", "#00FF00", "2025-01-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.tags_added, 1);
        assert_eq!(stats.tags_updated, 0);
        assert_eq!(count_tags(&tgt), 2);
    }

    #[test]
    fn merge_updates_tag_when_source_newer() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        insert_tag(&src, "rust", "#FF0000", "2025-06-01T00:00:00Z");
        insert_tag(&tgt, "rust", "#0000FF", "2024-01-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats.tags_added, 0);
        assert_eq!(stats.tags_updated, 1);

        let color: String = tgt
            .conn
            .query_row("SELECT color FROM tags WHERE name = 'rust'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(color, "#FF0000");
    }

    #[test]
    fn merge_resolves_tag_associations_across_ids() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        // Source: item hash=100 tagged "rust"
        insert_item(&src, 100, "hello", "2025-01-01T00:00:00Z");
        let src_tag = insert_tag(&src, "rust", "#FF0000", "2025-01-01T00:00:00Z");
        let src_item_id: i64 = src
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        tag_item(&src, src_item_id, src_tag);

        // Target: item hash=100 already exists (will be updated by source),
        // tag "rust" NOT yet in target.
        insert_item(&tgt, 100, "hello-old", "2024-06-01T00:00:00Z");

        let stats = tgt.merge_from(&src_path).unwrap();
        assert!(stats.items_updated >= 1);
        assert!(stats.tags_added >= 1);

        // Verify tag association was carried over.
        let tag_count: usize = tgt
            .conn
            .query_row(
                "SELECT COUNT(*) FROM item_tags it
                 JOIN tags t ON t.id = it.tag_id
                 JOIN clipboard_items ci ON ci.id = it.item_id
                 WHERE t.name = 'rust' AND ci.content_hash = 100",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tag_count, 1);
    }

    #[test]
    fn merge_tombstones_are_inserted() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        // Insert a deleted item tombstone in source.
        src.conn
            .execute(
                "INSERT INTO deleted_items (content_hash, deleted_at, device_name) VALUES (999, '2025-01-01T00:00:00Z', 'test')",
                [],
            )
            .unwrap();

        let stats = tgt.merge_from(&src_path).unwrap();

        let tombstones: usize = tgt
            .conn
            .query_row("SELECT COUNT(*) FROM deleted_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tombstones, 1);
        // Stats don't track tombstones separately.
        assert_eq!(stats.items_added + stats.items_updated, 0);
    }

    #[test]
    fn merge_idempotent() {
        let (src_path, src) = temp_db("src");
        let (_tgt_path, tgt) = temp_db("tgt");

        insert_item(&src, 100, "hello", "2025-01-01T00:00:00Z");
        insert_tag(&src, "rust", "#FF0000", "2025-01-01T00:00:00Z");

        // First merge.
        let stats1 = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats1.items_added, 1);
        assert_eq!(stats1.tags_added, 1);

        // Second merge — nothing new to add.
        let stats2 = tgt.merge_from(&src_path).unwrap();
        assert_eq!(stats2.items_added, 0);
        assert_eq!(stats2.items_updated, 0);
        assert_eq!(stats2.tags_added, 0);
        assert_eq!(stats2.tags_updated, 0);
        assert_eq!(count_items(&tgt), 1);
        assert_eq!(count_tags(&tgt), 1);
    }

    #[test]
    fn merge_both_directions_same_result() {
        // Merging A→B should produce the same item count as B→A (union).
        let (a_path, a) = temp_db("a");
        let (_b_path, b) = temp_db("b");
        let (c_path, c) = temp_db("c"); // copy of B for reverse merge

        insert_item(&a, 100, "hello", "2025-01-01T00:00:00Z");
        insert_item(&b, 200, "world", "2025-01-01T00:00:00Z");
        insert_item(&c, 200, "world", "2025-01-01T00:00:00Z");

        // A → B
        b.merge_from(&a_path).unwrap();
        // B (now merged) ← A (reverse)
        a.merge_from(&c_path).unwrap();

        assert_eq!(count_items(&a), 2);
        assert_eq!(count_items(&b), 2);
    }

    // ── prune_items_over_limit ──────────────────────────────────────────

    #[test]
    fn prune_excess_max_items_zero_does_nothing() {
        let (_path, db) = temp_db("prune-max-zero");
        insert_item(&db, 1, "a", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "b", "2025-01-01T00:00:00Z");
        assert_eq!(count_items(&db), 2);
        let removed = db.prune_items_over_limit(0).unwrap();
        assert!(removed.is_empty());
        assert_eq!(count_items(&db), 2);
    }

    #[test]
    fn transfer_backing_rows_do_not_consume_history_limits_or_expire() {
        let (_path, db) = temp_db("prune-transfer-backing");
        insert_item(&db, 1, "ordinary", "2025-01-01T00:00:00Z");
        db.conn
            .execute(
                "INSERT INTO clipboard_items
                 (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('file', 'transfer.bin', 2, '2020-01-01T00:00:00Z',
                         '2020-01-01T00:00:00Z', 'transfer')",
                [],
            )
            .unwrap();

        assert!(db.prune_items_over_limit(1).unwrap().is_empty());
        assert_eq!(db.prune_expired_items(1).unwrap().len(), 1);
        assert_eq!(count_items(&db), 1);
        let remaining_meta: String = db
            .conn
            .query_row("SELECT meta_type FROM clipboard_items", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(remaining_meta, "transfer");
    }

    #[test]
    fn prune_excess_removes_oldest_non_favorites() {
        let (_path, db) = temp_db("prune-max-excess");
        insert_item(&db, 1, "oldest", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "middle", "2025-01-02T00:00:00Z");
        insert_item(&db, 3, "newest", "2025-01-03T00:00:00Z");
        assert_eq!(count_items(&db), 3);

        let removed = db.prune_items_over_limit(2).unwrap();
        assert_eq!(removed.len(), 1);
        // Oldest should be removed.
        let remaining: Vec<String> = db
            .conn
            .prepare("SELECT full_text FROM clipboard_items ORDER BY created_at ASC")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(remaining, vec!["middle".to_string(), "newest".to_string()]);
    }

    #[test]
    fn prune_excess_keeps_favorites() {
        let (_path, db) = temp_db("prune-max-fav");
        // Insert 3 non-fav items.
        insert_item(&db, 1, "a", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "b", "2025-01-01T00:00:00Z");
        insert_item(&db, 3, "c", "2025-01-01T00:00:00Z");
        // Make item 'a' a favorite.
        db.conn
            .execute(
                "UPDATE clipboard_items SET is_favorite = 1 WHERE full_text = 'a'",
                [],
            )
            .unwrap();
        assert_eq!(count_items(&db), 3);

        // Only 2 non-fav items, limit = 1 → should remove oldest non-fav.
        let removed = db.prune_items_over_limit(1).unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(count_items(&db), 2);

        // Remaining: the favorite + 1 non-fav.
        let remaining: Vec<String> = db
            .conn
            .prepare("SELECT full_text FROM clipboard_items ORDER BY created_at ASC")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        // 'a' is fav, 'b' was oldest non-fav, so 'c' remains as non-fav.
        assert!(remaining.contains(&"a".to_string()));
        assert!(remaining.contains(&"c".to_string()));
    }

    #[test]
    fn prune_excess_does_not_over_prune() {
        let (_path, db) = temp_db("prune-max-exact");
        insert_item(&db, 1, "a", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "b", "2025-01-01T00:00:00Z");
        assert_eq!(count_items(&db), 2);
        let removed = db.prune_items_over_limit(2).unwrap();
        assert!(removed.is_empty());
        assert_eq!(count_items(&db), 2);
    }

    #[test]
    fn prune_limit_keeps_curated_items() {
        let (_path, db) = temp_db("prune-max-protected");
        insert_item(&db, 1, "tagged", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "hotkey", "2025-01-02T00:00:00Z");
        insert_item(&db, 3, "noted", "2025-01-03T00:00:00Z");
        insert_item(&db, 4, "plain_old", "2025-01-04T00:00:00Z");
        insert_item(&db, 5, "plain_new", "2025-01-05T00:00:00Z");
        let tag_id = insert_tag(&db, "keep-me", "#FF0000", "2025-01-01T00:00:00Z");
        let plain_old_id = item_id(&db, 4);
        tag_item(&db, item_id(&db, 1), tag_id);
        db.set_item_hotkey(item_id(&db, 2), "Ctrl+Alt+1", "")
            .unwrap();
        db.update_note(item_id(&db, 3), "keep this").unwrap();

        // Curated rows are kept on top of the limit, so the two disposable
        // rows are not pruned at all by a limit of 2.
        assert!(db.prune_items_over_limit(2).unwrap().is_empty());
        assert_eq!(count_items(&db), 5);

        let removed = db.prune_items_over_limit(1).unwrap();
        assert_eq!(removed, vec![plain_old_id]);
        assert_eq!(
            remaining_texts(&db),
            vec![
                "tagged".to_string(),
                "hotkey".to_string(),
                "noted".to_string(),
                "plain_new".to_string()
            ]
        );
    }

    // ── prune_expired_items ─────────────────────────────────────────────

    #[test]
    fn prune_expired_retention_zero_does_nothing() {
        let (_path, db) = temp_db("prune-exp-zero");
        insert_item(&db, 1, "old", "2020-01-01T00:00:00Z");
        assert_eq!(count_items(&db), 1);
        let removed = db.prune_expired_items(0).unwrap();
        assert!(removed.is_empty());
        assert_eq!(count_items(&db), 1);
    }

    #[test]
    fn prune_expired_removes_old_items() {
        let (_path, db) = temp_db("prune-exp-old");
        // Insert an item with very old updated_at.
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'old_item', 1, '2020-01-01T00:00:00Z', '2020-01-01T00:00:00Z', '')",
                [],
            )
            .unwrap();
        // Insert a recent item.
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'recent_item', 2, datetime('now'), datetime('now'), '')",
                [],
            )
            .unwrap();
        assert_eq!(count_items(&db), 2);

        // With 30-day retention, only the old item should be removed.
        let removed = db.prune_expired_items(30).unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].content_hash, 1);
        assert_eq!(removed[0].content_type, ContentType::PlainText);
        assert_eq!(count_items(&db), 1);

        let remaining: String = db
            .conn
            .query_row("SELECT full_text FROM clipboard_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, "recent_item");
    }

    #[test]
    fn prune_expired_writes_sync_tombstones_atomically() {
        let (_path, db) = temp_db("prune-exp-sync");
        insert_item(&db, 77, "old", "2020-01-01T00:00:00Z");
        let scope = CleanupSyncScope {
            include_images: true,
            favorites_only: false,
            device_name: "test-device".to_string(),
        };

        let (removed, tombstones) = db
            .prune_expired_items_with_sync_scope(30, Some(&scope))
            .unwrap();

        assert_eq!(removed.len(), 1);
        assert_eq!(tombstones, 1);
        assert_eq!(count_items(&db), 0);
        assert!(db.is_item_tombstoned(77).unwrap());
    }

    #[test]
    fn prune_expired_rolls_back_when_tombstone_write_fails() {
        let (_path, db) = temp_db("prune-exp-sync-rollback");
        insert_item(&db, 78, "old", "2020-01-01T00:00:00Z");
        db.conn
            .execute_batch(
                "CREATE TRIGGER reject_expiry_tombstone \
                 BEFORE INSERT ON deleted_items \
                 BEGIN SELECT RAISE(ABORT, 'reject tombstone'); END;",
            )
            .unwrap();
        let scope = CleanupSyncScope {
            include_images: true,
            favorites_only: false,
            device_name: "test-device".to_string(),
        };

        assert!(db
            .prune_expired_items_with_sync_scope(30, Some(&scope))
            .is_err());
        assert_eq!(count_items(&db), 1);
        assert!(!db.is_item_tombstoned(78).unwrap());
    }

    #[test]
    fn prune_expired_compares_rfc3339_timestamps_by_time_value() {
        let (_path, db) = temp_db("prune-exp-rfc3339");
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES (
                     'plain_text',
                     'older_than_one_day',
                     1,
                     strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-25 hours'),
                     strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-25 hours'),
                     ''
                 )",
                [],
            )
            .unwrap();

        let removed = db.prune_expired_items(1).unwrap();

        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].content_hash, 1);
        assert_eq!(count_items(&db), 0);
    }

    #[test]
    fn prune_expired_keeps_favorites() {
        let (_path, db) = temp_db("prune-exp-fav");
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type, is_favorite)
                 VALUES ('plain_text', 'fav_old', 1, '2020-01-01T00:00:00Z', '2020-01-01T00:00:00Z', '', 1)",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'nonfav_old', 2, '2020-01-01T00:00:00Z', '2020-01-01T00:00:00Z', '')",
                [],
            )
            .unwrap();
        assert_eq!(count_items(&db), 2);

        let removed = db.prune_expired_items(30).unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(count_items(&db), 1);

        let remaining: String = db
            .conn
            .query_row("SELECT full_text FROM clipboard_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, "fav_old");
    }

    #[test]
    fn prune_expired_keeps_hotkey_items() {
        let (_path, db) = temp_db("prune-exp-hotkey");
        insert_item(&db, 1, "hotkey_old", "2020-01-01T00:00:00Z");
        db.set_item_hotkey(item_id(&db, 1), "Ctrl+Alt+1", "")
            .unwrap();

        let removed = db.prune_expired_items(30).unwrap();

        assert!(removed.is_empty());
        assert_eq!(remaining_texts(&db), vec!["hotkey_old".to_string()]);
    }

    #[test]
    fn prune_expired_keeps_tagged_items() {
        let (_path, db) = temp_db("prune-exp-tagged");
        insert_item(&db, 1, "tagged_old", "2020-01-01T00:00:00Z");
        insert_item(&db, 2, "plain_old", "2020-01-01T00:00:00Z");
        let tag_id = insert_tag(&db, "keep-me", "#FF0000", "2020-01-01T00:00:00Z");
        tag_item(&db, item_id(&db, 1), tag_id);

        let removed = db.prune_expired_items(30).unwrap();

        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].content_hash, 2);
        assert_eq!(remaining_texts(&db), vec!["tagged_old".to_string()]);
    }

    #[test]
    fn prune_expired_keeps_noted_items() {
        let (_path, db) = temp_db("prune-exp-noted");
        insert_item(&db, 1, "noted_old", "2020-01-01T00:00:00Z");
        db.update_note(item_id(&db, 1), "remember this").unwrap();
        // update_note refreshes updated_at; reset it so only the note itself
        // can keep the row alive.
        db.conn
            .execute(
                "UPDATE clipboard_items SET updated_at = '2020-01-01T00:00:00Z'",
                [],
            )
            .unwrap();
        insert_item(&db, 2, "plain_old", "2020-01-01T00:00:00Z");

        let removed = db.prune_expired_items(30).unwrap();

        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].content_hash, 2);
        assert_eq!(remaining_texts(&db), vec!["noted_old".to_string()]);
    }

    #[test]
    fn untagging_releases_an_item_to_the_item_limit() {
        let (_path, db) = temp_db("prune-max-untagged");
        insert_item(&db, 1, "was_tagged", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "plain", "2025-01-02T00:00:00Z");
        let tag_id = insert_tag(&db, "temporary", "#FF0000", "2025-01-01T00:00:00Z");
        let tagged_id = item_id(&db, 1);
        tag_item(&db, tagged_id, tag_id);

        // The tagged row is kept on top of the limit.
        assert!(db.prune_items_over_limit(1).unwrap().is_empty());

        db.clear_item_tags(tagged_id).unwrap();
        let removed = db.prune_items_over_limit(1).unwrap();

        assert_eq!(removed, vec![tagged_id]);
        assert_eq!(remaining_texts(&db), vec!["plain".to_string()]);
    }

    #[test]
    fn prune_expired_recent_items_not_removed() {
        let (_path, db) = temp_db("prune-exp-recent");
        db.conn
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'today', 1, datetime('now'), datetime('now'), '')",
                [],
            )
            .unwrap();
        assert_eq!(count_items(&db), 1);

        // With 7-day retention, a brand-new item should stay.
        let removed = db.prune_expired_items(7).unwrap();
        assert!(removed.is_empty());
        assert_eq!(count_items(&db), 1);
    }

    #[test]
    fn get_all_custom_item_hotkeys_reads_beyond_loaded_item_pages() {
        let (_path, db) = temp_db("all-hotkeys");
        insert_item(&db, 1, "plain", "2025-01-01T00:00:00Z");
        insert_item(&db, 2, "hotkey", "2025-01-02T00:00:00Z");
        let hotkey_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 2",
                [],
                |row| row.get(0),
            )
            .unwrap();
        db.set_item_hotkey(hotkey_id, "Ctrl+Alt+2", "").unwrap();

        let hotkeys = db.get_all_custom_item_hotkeys().unwrap();

        assert_eq!(hotkeys, vec![(hotkey_id, "Ctrl+Alt+2".to_string())]);
    }

    #[test]
    fn titlebar_stats_are_zero_for_an_empty_database() {
        let (_path, db) = temp_db("empty-titlebar-stats");

        let stats = db.load_titlebar_stats().unwrap();

        assert!(!stats.has_hotkey_items);
        assert!(!stats.has_favorite_items);
        assert_eq!(stats.clearable_history_count, 0);
    }

    #[test]
    fn titlebar_stats_reuse_the_revision_cache_until_a_write_lands() {
        let (path, db) = temp_db("titlebar-stats-cache");
        TITLEBAR_STATS_QUERIES.with(|count| count.set(0));
        let query_count = || TITLEBAR_STATS_QUERIES.with(|count| count.get());

        let empty = db.load_titlebar_stats().unwrap();
        assert_eq!(empty.clearable_history_count, 0);
        assert_eq!(query_count(), 1, "first read must query");

        // A read (here: the list load that precedes every keystroke) does not
        // move the revision, so the aggregate stays cached.
        db.load_filtered(&ClipboardFilters::default(), 200, "updated_at")
            .unwrap();
        assert_eq!(db.load_titlebar_stats().unwrap().clearable_history_count, 0);
        assert_eq!(query_count(), 1, "a read must be served from the cache");

        // A write on this connection bumps `total_changes` and must invalidate.
        insert_item(&db, 1, "one", "2026-01-01T00:00:00Z");
        assert_eq!(db.load_titlebar_stats().unwrap().clearable_history_count, 1);
        assert_eq!(query_count(), 2, "a write must invalidate the cache");

        // Favorite and hotkey flags are part of the same aggregate.
        db.set_favorite(item_id(&db, 1), true).unwrap();
        let favorited = db.load_titlebar_stats().unwrap();
        assert!(favorited.has_favorite_items);
        assert_eq!(favorited.clearable_history_count, 1);
        assert_eq!(query_count(), 3);

        db.set_item_hotkey(item_id(&db, 1), "Ctrl+Alt+1", "text")
            .unwrap();
        assert!(db.load_titlebar_stats().unwrap().has_hotkey_items);
        assert_eq!(query_count(), 4);

        // A commit from another connection (sync, cleanup, import) moves
        // `PRAGMA data_version` and must invalidate as well.
        let other = Connection::open(&path).unwrap();
        other
            .execute(
                "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, meta_type)
                 VALUES ('plain_text', 'two', 2, '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z', '')",
                [],
            )
            .unwrap();
        assert_eq!(db.load_titlebar_stats().unwrap().clearable_history_count, 2);
        assert_eq!(
            query_count(),
            5,
            "a commit from another connection must invalidate the cache"
        );
    }

    /// 文件库的读路径走 mmap 窗口；内存库无法映射，跳过。
    #[test]
    fn file_connections_use_the_mapped_read_window() {
        let (_path, db) = temp_db("mmap-window");
        let mapped: i64 = db
            .conn
            .query_row("PRAGMA mmap_size", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            mapped, 268_435_456,
            "mmap_size must be applied to file connections"
        );
    }

    /// 捕获/刷新路径上的聚合必须走索引。
    ///
    /// 这三个查询原先各自全表扫一遍（2 万条历史上单次 50–100 ms），而它们
    /// 分别跑在每次唤出、每次防抖按键和每次复制上。这里用执行计划把「有人
    /// 改了查询或索引名、悄悄退回全表扫描」挡在测试里。
    #[test]
    fn capture_aggregates_are_index_served() {
        let db = Database::open(":memory:").unwrap();
        for i in 0..2_000u64 {
            insert_item(&db, i, "row", "2026-01-01T00:00:00Z");
        }
        // Model the real row width (text + inline icon). The planner only
        // prefers a narrow index over the table when the table is actually
        // wider than it; a fixture of tiny rows can legitimately choose the
        // table scan that production must not use.
        //
        // Deliberately no ANALYZE: the app never runs it, and on this schema
        // `sqlite_stat1` makes SQLite flip back to full table scans for these
        // aggregates (measured), so the no-stats plan is the production plan.
        db.conn
            .execute(
                "UPDATE clipboard_items SET full_text = ?1, source_app_icon = ?2",
                rusqlite::params!["x".repeat(2_048), "A".repeat(2_400)],
            )
            .unwrap();
        let cases: [(&str, String, &[&str]); 3] = [
            (
                "titlebar stats",
                TITLEBAR_STATS_SQL.to_string(),
                &["idx_non_transfer"],
            ),
            (
                "prune count",
                prune_deletable_count_sql(),
                // Either narrow index is fine; what matters is that the wide
                // table is not scanned.
                &["idx_deletable", "idx_pinned_created"],
            ),
            (
                "favorites page",
                "SELECT id FROM clipboard_items WHERE is_favorite = 1 \
                 ORDER BY pinned DESC, updated_at DESC LIMIT 200"
                    .to_string(),
                &["idx_fav_sort"],
            ),
        ];
        for (name, sql, expected_indexes) in cases {
            let mut stmt = db
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let plan: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .map(|row| row.unwrap())
                .collect();
            assert!(
                !plan.iter().any(|step| step.contains("TEMP B-TREE")),
                "{name} sorts in memory: {plan:?}"
            );
            assert!(
                !plan
                    .iter()
                    .any(|step| step.starts_with("SCAN clipboard_items") && !step.contains("USING")),
                "{name} scans the whole table: {plan:?}"
            );
            assert!(
                expected_indexes
                    .iter()
                    .any(|index| plan.iter().any(|step| step.contains(index))),
                "{name} must be served by one of {expected_indexes:?}: {plan:?}"
            );
        }
    }

    /// 筛选后的列表页（来源应用 / 收藏 + 两种时间排序）必须走复合索引，
    /// 不能把命中行塞进临时 B 树排序。审计实测 2 万条时来源筛选一页 14.7 ms，
    /// 主要成本就是每次翻页都重排整个筛选集。
    #[test]
    fn filtered_list_orders_are_index_served() {
        let db = Database::open(":memory:").unwrap();
        for i in 0..2_000u64 {
            insert_item(&db, i, "row", "2026-01-01T00:00:00Z");
        }
        // Widen rows and spread values so the planner sees realistic
        // selectivity (see `capture_aggregates_are_index_served`).
        db.conn
            .execute(
                "UPDATE clipboard_items SET
                     full_text = ?1,
                     source_app_icon = ?2,
                     source_app_name = 'App' || (id % 8),
                     is_favorite = (id % 5 = 0)",
                rusqlite::params!["x".repeat(2_048), "A".repeat(2_400)],
            )
            .unwrap();
        let cases: [(&str, String, &[&str]); 3] = [
            (
                "source app + updated_at",
                "SELECT id FROM clipboard_items WHERE source_app_name = 'App3' \
                 ORDER BY pinned DESC, updated_at DESC LIMIT 200"
                    .to_string(),
                &["idx_source_pinned_updated"],
            ),
            (
                "source app + created_at",
                "SELECT id FROM clipboard_items WHERE source_app_name = 'App3' \
                 ORDER BY pinned DESC, created_at DESC LIMIT 200"
                    .to_string(),
                &["idx_source_pinned_created"],
            ),
            (
                "favorites + created_at",
                "SELECT id FROM clipboard_items WHERE is_favorite = 1 \
                 ORDER BY pinned DESC, created_at DESC LIMIT 200"
                    .to_string(),
                &["idx_fav_created"],
            ),
        ];
        for (name, sql, expected_indexes) in cases {
            let mut stmt = db
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let plan: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .map(|row| row.unwrap())
                .collect();
            assert!(
                !plan.iter().any(|step| step.contains("TEMP B-TREE")),
                "{name} sorts in memory: {plan:?}"
            );
            assert!(
                !plan
                    .iter()
                    .any(|step| step.starts_with("SCAN clipboard_items") && !step.contains("USING")),
                "{name} scans the whole table: {plan:?}"
            );
            assert!(
                expected_indexes
                    .iter()
                    .any(|index| plan.iter().any(|step| step.contains(index))),
                "{name} must be served by one of {expected_indexes:?}: {plan:?}"
            );
        }
    }

    /// 列表预览在写入时算好；预览里的每个字段都被截到与 SQL 投影相同的上限，
    /// 戳是「源 payload 的字节长度」。
    #[test]
    fn upsert_writes_the_list_preview_and_its_stamp() {
        let (_path, db) = temp_db("list-preview-write");
        let rich = RichData {
            html: Some(format!(
                "<html><body><!--StartFragment-->{}</body></html>",
                "字".repeat(5_000)
            )),
            rtf: Some("r".repeat(5_000)),
            ocr_text: Some("o".repeat(3_000)),
            ..Default::default()
        };
        let item = ClipboardItem::new_text(1, "text", ContentType::RichText, None, Some(&rich));
        db.upsert(&item).unwrap();

        let (preview, stamp): (String, i64) = db
            .conn
            .query_row(
                "SELECT list_preview, list_preview_len FROM clipboard_items WHERE content_hash = ?1",
                params![item.content_hash as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            stamp,
            item.rich_data.len() as i64,
            "stamp is the payload length"
        );
        let parsed: RichData = serde_json::from_str(&preview).unwrap();
        assert_eq!(
            parsed.html.as_deref().unwrap().chars().count(),
            LIST_RICH_HTML_LIMIT
        );
        assert_eq!(
            parsed.rtf.as_deref().unwrap().chars().count(),
            LIST_RICH_HTML_LIMIT
        );
        assert_eq!(
            parsed.ocr_text.as_deref().unwrap().chars().count(),
            LIST_RICH_AUX_LIMIT
        );
    }

    /// 快路径（写时预览）与慢路径（SQL 投影）必须给出同一份预览；行里没有戳
    /// 的旧数据仍然能正常显示。
    #[test]
    fn list_projection_matches_the_sql_preview_for_both_paths() {
        let (_path, db) = temp_db("list-preview-parity");
        let rich = RichData {
            has_links: Some(true),
            html: Some(format!(
                "<html><head><style>p{{}}</style></head><body><!--StartFragment-->{}</body></html>",
                "文".repeat(6_000)
            )),
            rtf: Some("{\\rtf1 ".to_string() + &"x".repeat(5_000)),
            page_title: Some("标题".into()),
            ..Default::default()
        };
        let mut fast = ClipboardItem::new_text(1, "one", ContentType::RichText, None, Some(&rich));
        fast.updated_at = chrono::Utc::now();
        db.upsert(&fast).unwrap();

        // 同 payload 的旧行：没有写时预览，只能走 SQL 兜底。
        let mut slow = ClipboardItem::new_text(2, "two", ContentType::RichText, None, Some(&rich));
        slow.updated_at = fast.updated_at - chrono::Duration::seconds(1);
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, rich_data, meta_type) \
                 VALUES ('rich_text', 'two', ?1, ?2, ?2, ?3, '')",
                params![
                    slow.content_hash as i64,
                    slow.updated_at.to_rfc3339(),
                    slow.rich_data
                ],
            )
            .unwrap();

        let page = db
            .load_filtered_list(&ClipboardFilters::default(), 10, "updated_at")
            .unwrap();
        let by_hash = |hash: u64| {
            page.iter()
                .find(|item| item.content_hash == hash)
                .expect("both rows are on the page")
        };
        assert_eq!(
            normalized_json(&by_hash(fast.content_hash).rich_data),
            normalized_json(&by_hash(slow.content_hash).rich_data),
            "write-time preview and SQL fallback must describe the same payload"
        );
    }

    /// 戳对不上时（写路径漏更新、旧数据、并发写），列表必须回到 SQL 投影，
    /// 而不是把过期预览显示出来。
    #[test]
    fn a_stale_preview_falls_back_to_the_payload() {
        let (_path, db) = temp_db("list-preview-stale");
        let old = RichData {
            html: Some("<p>old preview</p>".into()),
            ..Default::default()
        };
        let mut item = ClipboardItem::new_text(1, "text", ContentType::RichText, None, Some(&old));
        item.updated_at = chrono::Utc::now();
        db.upsert(&item).unwrap();

        // 绕过写路径直接改 payload（等价于「某个未来路径忘了刷新预览」）。
        let new = RichData {
            html: Some("<p>fresh payload that is longer</p>".into()),
            ..Default::default()
        }
        .to_json();
        db.conn
            .execute(
                "UPDATE clipboard_items SET rich_data = ?1 WHERE content_hash = ?2",
                params![new, item.content_hash as i64],
            )
            .unwrap();

        let page = db
            .load_filtered_list(&ClipboardFilters::default(), 10, "updated_at")
            .unwrap();
        let shown = &page[0].rich_data;
        let parsed: RichData = serde_json::from_str(shown).unwrap();
        assert_eq!(
            parsed.html.as_deref(),
            Some("<p>fresh payload that is longer</p>"),
            "the stale preview must not win over the stored payload"
        );
    }

    /// 链接检测与 `update_rich_data` 都会改 payload，两者都必须刷新预览和戳。
    #[test]
    fn later_rich_data_writes_refresh_the_preview() {
        let (_path, db) = temp_db("list-preview-refresh");
        let mut rich = RichData {
            html: Some("<p>has a link</p>".into()),
            ..Default::default()
        };
        let mut item = ClipboardItem::new_text(1, "text", ContentType::RichText, None, Some(&rich));
        item.updated_at = chrono::Utc::now();
        db.upsert(&item).unwrap();
        let id = item_id(&db, item.content_hash);

        db.update_link_detection(&item, true).unwrap();
        let (preview, stamp, payload_len): (String, i64, i64) = db
            .conn
            .query_row(
                "SELECT list_preview, list_preview_len, length(cast(rich_data AS BLOB)) \
                 FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        let parsed: RichData = serde_json::from_str(&preview).unwrap();
        assert_eq!(parsed.has_links, Some(true));
        assert_eq!(
            stamp, payload_len,
            "link detection must restamp the preview"
        );

        rich.page_title = Some("页面标题".into());
        db.update_rich_data(id, &rich.to_json()).unwrap();
        let (preview, stamp, payload_len): (String, i64, i64) = db
            .conn
            .query_row(
                "SELECT list_preview, list_preview_len, length(cast(rich_data AS BLOB)) \
                 FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        let parsed: RichData = serde_json::from_str(&preview).unwrap();
        assert_eq!(parsed.page_title.as_deref(), Some("页面标题"));
        assert_eq!(
            stamp, payload_len,
            "update_rich_data must restamp the preview"
        );
    }

    #[test]
    fn background_rich_data_writes_keep_the_item_timestamp() {
        let (_path, db) = temp_db("rich-data-keeps-updated-at");
        let item = ClipboardItem::new_text(1, "text", ContentType::PlainText, None, None);
        db.upsert(&item).unwrap();
        let id = item_id(&db, item.content_hash);
        let before: String = db
            .conn
            .query_row(
                "SELECT updated_at FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();

        let rich = RichData {
            page_title: Some("title".into()),
            ..Default::default()
        };
        db.update_rich_data(id, &rich.to_json()).unwrap();

        let after: String = db
            .conn
            .query_row(
                "SELECT updated_at FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            before, after,
            "background enrichment must not count as a user edit"
        );
    }

    #[test]
    fn checked_rich_data_write_is_dropped_when_the_entry_changed() {
        let (_path, db) = temp_db("rich-data-guard");
        let item = ClipboardItem::new_text(1, "text", ContentType::PlainText, None, None);
        db.upsert(&item).unwrap();
        let id = item_id(&db, item.content_hash);
        let rich = RichData {
            page_title: Some("title".into()),
            ..Default::default()
        };

        assert!(db
            .update_rich_data_checked(id, item.content_hash, &item.rich_data, &rich.to_json())
            .unwrap());
        let enriched = db.get_by_id(id).unwrap().unwrap().rich_data;
        assert_ne!(enriched, item.rich_data);

        // A second writer still holding the pre-enrichment snapshot loses.
        assert!(!db
            .update_rich_data_checked(id, item.content_hash, &item.rich_data, &rich.to_json())
            .unwrap());

        // A content edit invalidates even a writer that read the enriched payload.
        db.update_content_with_rich_data(id, "edited", "plain_text", "", "{}")
            .unwrap();
        assert!(!db
            .update_rich_data_checked(id, item.content_hash, &enriched, &rich.to_json())
            .unwrap());
        assert_eq!(db.get_by_id(id).unwrap().unwrap().rich_data, "{}");
    }

    #[test]
    fn content_edits_keep_the_list_preview_stamp_current() {
        let (_path, db) = temp_db("content-edit-preview");
        let before = RichData {
            html: Some("<p>before</p>".into()),
            ..Default::default()
        };
        let item = ClipboardItem::new_text(1, "before", ContentType::RichText, None, Some(&before));
        db.upsert(&item).unwrap();
        let id = item_id(&db, item.content_hash);

        let after = RichData {
            html: Some("<p>after</p>".into()),
            ..Default::default()
        };
        db.update_content_with_rich_data(id, "after", "rich_text", "html", &after.to_json())
            .unwrap();

        let (preview, stamp, payload_len): (String, i64, i64) = db
            .conn
            .query_row(
                "SELECT list_preview, list_preview_len, length(cast(rich_data AS BLOB)) \
                 FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(stamp, payload_len, "the cached preview must be current");
        assert!(preview.contains("after"));
    }

    /// 比较两份预览 JSON 的语义：读侧走 `from_json`，缺键与 null 等价。
    fn normalized_json(json: &str) -> serde_json::Value {
        let mut value: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        if let Some(map) = value.as_object_mut() {
            map.retain(|_, entry| !entry.is_null());
        }
        value
    }

    #[test]
    fn clear_clipboard_history_is_atomic_and_preserves_transfer_rows_and_tags() {
        let (path, db) = temp_db("clear-history");
        let missing_file = path.parent().unwrap().join("missing-file.txt");
        let file_data = FileData {
            files: vec![crate::core::types::FileInfo {
                name: "missing-file.txt".into(),
                path: missing_file.to_string_lossy().into_owned(),
                is_dir: false,
            }],
            transfer: false,
            remote_hash: String::new(),
        }
        .to_json();

        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, \
                  is_favorite, custom_hotkey, file_data, meta_type) VALUES \
                 ('plain_text', 'text', 101, ?1, ?1, 0, 'Ctrl+Alt+1', '', ''), \
                 ('image', 'image', 102, ?1, ?1, 1, '', '', ''), \
                 ('file', 'missing-file.txt', 103, ?1, ?1, 0, '', ?2, ''), \
                 ('file', 'transfer', 104, ?1, ?1, 0, '', '', 'transfer')",
                params!["2026-07-28T00:00:00Z", file_data],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "keep-tag", "#FF0000", "2026-07-28T00:00:00Z");
        let text_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 101",
                [],
                |row| row.get(0),
            )
            .unwrap();
        tag_item(&db, text_id, tag_id);
        db.conn
            .execute(
                "INSERT INTO deleted_items (content_hash, deleted_at, device_name) \
                 VALUES (101, '2025-01-01T00:00:00Z', 'old-device')",
                [],
            )
            .unwrap();

        let stats = db.load_titlebar_stats().unwrap();
        assert_eq!(stats.clearable_history_count, 3);
        assert!(stats.has_hotkey_items);
        assert!(stats.has_favorite_items);
        let result = db
            .clear_clipboard_history("test-device", true, true, true)
            .unwrap();

        assert_eq!(result.deleted_items, 3);
        assert_eq!(result.deleted_favorites, 1);
        assert_eq!(result.deleted_hotkey_item_ids, vec![text_id]);
        assert_eq!(
            result.deleted_file_paths,
            vec![missing_file.to_string_lossy().into_owned()]
        );
        assert_eq!(result.tombstones_written, 2);
        assert_eq!(count_items(&db), 1);
        assert_eq!(count_tags(&db), 1);
        let associations: u32 = db
            .conn
            .query_row("SELECT COUNT(*) FROM item_tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(associations, 0);
        let tombstones: u32 = db
            .conn
            .query_row("SELECT COUNT(*) FROM deleted_items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(tombstones, 2);
        let tombstone_device: String = db
            .conn
            .query_row(
                "SELECT device_name FROM deleted_items WHERE content_hash = 101",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tombstone_device, "test-device");
    }

    #[test]
    fn stale_delete_rechecks_identity_and_returns_deleted_file_paths() {
        let (path, db) = temp_db("stale-identity");
        let missing_file = path.parent().unwrap().join("missing.txt");
        let file_data = FileData {
            files: vec![crate::core::types::FileInfo {
                name: "missing.txt".into(),
                path: missing_file.to_string_lossy().into_owned(),
                is_dir: false,
            }],
            transfer: false,
            remote_hash: String::new(),
        }
        .to_json();
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, file_data, \
                  meta_type, existence_observed_at) \
                 VALUES ('file', 'missing.txt', 201, ?1, ?1, ?2, '', ?3)",
                params!["2026-07-28T00:00:00Z", file_data, "2026-07-28T00:00:00Z"],
            )
            .unwrap();

        let t0 = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();

        // The record changes after classification but before deletion: the
        // in-transaction identity re-check must skip it.
        let confirmed = vec![crate::core::cache_cleanup::ConfirmedStaleItem {
            id: db.get_by_hash(201).unwrap().unwrap().id,
            content_hash: 201,
            expected_updated_at: t0,
        }];
        db.conn
            .execute(
                "UPDATE clipboard_items SET updated_at = ?1 WHERE content_hash = 201",
                params!["2026-07-28T00:00:01Z"],
            )
            .unwrap();
        let skipped = db.delete_stale_items(&confirmed, None).unwrap();
        assert_eq!(skipped.deleted_items, 0);
        assert_eq!(count_items(&db), 1);

        // The next unified classification sees the current row as stale and
        // deletes it immediately, reporting paths for transfer refresh.
        let mut stats = crate::core::cache_cleanup::CleanupStats::default();
        crate::core::cache_cleanup::run_stale_scan(
            &db,
            t0 + chrono::Duration::seconds(1),
            None,
            &mut stats,
        );
        assert_eq!(stats.stale_eligible, 1);
        assert_eq!(stats.stale_items, 1);
        assert_eq!(
            stats.deleted_file_paths,
            vec![missing_file.to_string_lossy().into_owned()]
        );
        assert_eq!(count_items(&db), 0);
    }

    #[test]
    fn stale_delete_trusts_scan_result_without_reclassifying_filesystem() {
        let (path, db) = temp_db("stale-no-reclassify");
        let temporary_file = path.parent().unwrap().join("screenshot-temp.png");
        let file_data = FileData {
            files: vec![crate::core::types::FileInfo {
                name: "screenshot-temp.png".into(),
                path: temporary_file.to_string_lossy().into_owned(),
                is_dir: false,
            }],
            transfer: false,
            remote_hash: String::new(),
        }
        .to_json();
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, file_data, \
                  meta_type, existence_observed_at) \
                 VALUES ('file', 'screenshot-temp.png', 202, ?1, ?1, ?2, '', ?3)",
                params!["2026-07-28T00:00:00Z", file_data, "2026-07-28T00:00:00Z"],
            )
            .unwrap();

        let updated_at = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let confirmed = vec![crate::core::cache_cleanup::ConfirmedStaleItem {
            id: db.get_by_hash(202).unwrap().unwrap().id,
            content_hash: 202,
            expected_updated_at: updated_at,
        }];

        // The scan owns validity classification. Even if filesystem state
        // changes before the transaction, deletion only checks that the same
        // database row still matches the maintenance predicate.
        std::fs::write(&temporary_file, b"temporary screenshot").unwrap();
        let result = db.delete_stale_items(&confirmed, None).unwrap();

        assert_eq!(result.deleted_items, 1);
        assert!(db.get_by_hash(202).unwrap().is_none());
        std::fs::remove_file(temporary_file).unwrap();
    }

    #[test]
    fn pinned_items_lead_every_list_query_regardless_of_sort_column() {
        let (_path, db) = temp_db("pinned-order");
        insert_item(&db, 1, "oldest", "2026-01-01T00:00:00Z");
        insert_item(&db, 2, "middle", "2026-02-01T00:00:00Z");
        insert_item(&db, 3, "newest", "2026-03-01T00:00:00Z");
        let oldest = db.get_by_hash(1).unwrap().unwrap();
        assert!(!oldest.pinned);
        db.set_pinned(oldest.id, true).unwrap();

        for order_by in ["updated_at", "created_at"] {
            let items = db
                .load_filtered(&ClipboardFilters::default(), 10, order_by)
                .unwrap();
            assert_eq!(
                items.iter().map(|i| i.content_hash).collect::<Vec<_>>(),
                [1, 3, 2],
                "pinned row must lead ORDER BY {order_by}"
            );
        }

        // Paging keeps the same prefix, so page 2 starts after the pinned row.
        let first_page = db
            .load_filtered_scan_page_with_tags(&ClipboardFilters::default(), 2, 0, "updated_at")
            .unwrap();
        assert_eq!(
            first_page
                .iter()
                .map(|i| i.content_hash)
                .collect::<Vec<_>>(),
            [1, 3]
        );
        let second_page = db
            .load_filtered_scan_page_with_tags(&ClipboardFilters::default(), 2, 2, "updated_at")
            .unwrap();
        assert_eq!(second_page.len(), 1);
        assert_eq!(second_page[0].content_hash, 2);

        db.set_pinned_many(&[oldest.id], false).unwrap();
        assert!(!db.get_by_hash(1).unwrap().unwrap().pinned);
    }

    #[test]
    fn pinned_items_are_exempt_from_maintenance_and_clear_history() {
        let (_path, db) = temp_db("pinned-protected");
        insert_item(&db, 11, "pinned", "2026-01-01T00:00:00Z");
        insert_item(&db, 12, "regular-old", "2026-01-02T00:00:00Z");
        insert_item(&db, 13, "regular-new", "2026-01-03T00:00:00Z");
        let pinned = db.get_by_hash(11).unwrap().unwrap();
        db.set_pinned(pinned.id, true).unwrap();

        // The item limit only counts deletable rows, so the pinned row survives
        // and the oldest *unpinned* row is the one trimmed.
        let removed = db.prune_items_over_limit(1).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(db.get_by_hash(12).unwrap().is_none());
        assert!(db.get_by_hash(11).unwrap().is_some());
        assert!(db.get_by_hash(13).unwrap().is_some());

        // Retention pruning skips it too.
        let expired = db.prune_expired_items(1).unwrap();
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].content_hash, 13);
        assert!(db.get_by_hash(11).unwrap().is_some());

        // Clearing history with every opt-in still keeps pinned rows.
        insert_item(&db, 14, "regular-later", "2026-01-04T00:00:00Z");
        let result = db
            .clear_clipboard_history("test-device", true, true, true)
            .unwrap();
        assert_eq!(result.deleted_items, 1);
        assert!(db.get_by_hash(14).unwrap().is_none());
        assert!(db.get_by_hash(11).unwrap().is_some());
    }

    #[test]
    fn clear_clipboard_history_preserves_favorites_by_default() {
        let (_path, db) = temp_db("clear-preserve-favorites");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, is_favorite) \
                 VALUES ('plain_text', 'normal', 401, ?1, ?1, 0), \
                        ('plain_text', 'favorite', 402, ?1, ?1, 1)",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();

        let result = db
            .clear_clipboard_history("test-device", false, false, false)
            .unwrap();

        assert_eq!(result.deleted_items, 1);
        assert_eq!(result.deleted_favorites, 0);
        assert!(db.get_by_hash(401).unwrap().is_none());
        assert!(db.get_by_hash(402).unwrap().is_some());
    }

    #[test]
    fn clear_clipboard_history_preserves_tagged_items_by_default() {
        let (_path, db) = temp_db("clear-preserve-tagged");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, is_favorite) \
                 VALUES ('plain_text', 'plain', 501, ?1, ?1, 0), \
                        ('plain_text', 'tagged', 502, ?1, ?1, 0), \
                        ('plain_text', 'favorite', 503, ?1, ?1, 1)",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "protected", "#FF0000", "2026-07-28T00:00:00Z");
        let tagged_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 502",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let favorite_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 503",
                [],
                |row| row.get(0),
            )
            .unwrap();
        tag_item(&db, tagged_id, tag_id);
        tag_item(&db, favorite_id, tag_id);

        let result = db
            .clear_clipboard_history("test-device", false, false, false)
            .unwrap();

        assert_eq!(result.deleted_items, 1);
        assert_eq!(result.deleted_favorites, 0);
        assert!(db.get_by_hash(501).unwrap().is_none());
        assert!(db.get_by_hash(502).unwrap().is_some());
        assert!(db.get_by_hash(503).unwrap().is_some());
    }

    #[test]
    fn clear_clipboard_history_include_tagged_deletes_tagged_items() {
        let (_path, db) = temp_db("clear-include-tagged");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, is_favorite) \
                 VALUES ('plain_text', 'plain', 601, ?1, ?1, 0), \
                        ('plain_text', 'tagged', 602, ?1, ?1, 0), \
                        ('plain_text', 'favorite', 603, ?1, ?1, 1)",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "included", "#FF0000", "2026-07-28T00:00:00Z");
        let tagged_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 602",
                [],
                |row| row.get(0),
            )
            .unwrap();
        tag_item(&db, tagged_id, tag_id);

        // Include tagged items but not favorites: tagged non-favorite is
        // deleted while the untagged favorite stays.
        let result = db
            .clear_clipboard_history("test-device", false, true, false)
            .unwrap();

        assert_eq!(result.deleted_items, 2);
        assert_eq!(result.deleted_favorites, 0);
        assert!(db.get_by_hash(601).unwrap().is_none());
        assert!(db.get_by_hash(602).unwrap().is_none());
        assert!(db.get_by_hash(603).unwrap().is_some());
    }

    #[test]
    fn clear_clipboard_history_preserves_noted_items_by_default() {
        let (_path, db) = temp_db("clear-preserve-noted");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, note) \
                 VALUES ('plain_text', 'plain', 801, ?1, ?1, ''), \
                        ('plain_text', 'noted', 802, ?1, ?1, 'remember this')",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();

        let result = db
            .clear_clipboard_history("test-device", false, false, false)
            .unwrap();

        assert_eq!(result.deleted_items, 1);
        assert!(db.get_by_hash(801).unwrap().is_none());
        assert!(db.get_by_hash(802).unwrap().is_some());
    }

    #[test]
    fn clear_clipboard_history_include_noted_does_not_override_other_protections() {
        let (_path, db) = temp_db("clear-include-noted");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, note, is_favorite) \
                 VALUES ('plain_text', 'plain', 901, ?1, ?1, '', 0), \
                        ('plain_text', 'noted-favorite', 902, ?1, ?1, 'keep', 1), \
                        ('plain_text', 'noted', 903, ?1, ?1, 'remember this', 0)",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();

        // Noted items are included, but the favorite among them stays because
        // favorites were not included.
        let result = db
            .clear_clipboard_history("test-device", false, false, true)
            .unwrap();

        assert_eq!(result.deleted_items, 2);
        assert_eq!(result.deleted_favorites, 0);
        assert!(db.get_by_hash(901).unwrap().is_none());
        assert!(db.get_by_hash(902).unwrap().is_some());
        assert!(db.get_by_hash(903).unwrap().is_none());
    }

    #[test]
    fn count_clearable_history_matches_the_deleted_set() {
        let (_path, db) = temp_db("count-clearable");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, is_favorite, note) \
                 VALUES ('plain_text', 'plain', 1001, ?1, ?1, 0, ''), \
                        ('plain_text', 'noted', 1002, ?1, ?1, 0, 'note'), \
                        ('plain_text', 'tagged', 1003, ?1, ?1, 0, ''), \
                        ('plain_text', 'favorite', 1004, ?1, ?1, 1, ''), \
                        ('file', 'transfer backing', 1005, ?1, ?1, 0, '')",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "counted", "#FF0000", "2026-07-28T00:00:00Z");
        tag_item(&db, item_id(&db, 1003), tag_id);
        db.conn
            .execute(
                "UPDATE clipboard_items SET meta_type = 'transfer' WHERE content_hash = 1005",
                [],
            )
            .unwrap();

        let counts = |favorites, tagged, noted| {
            db.count_clearable_history(favorites, tagged, noted)
                .unwrap()
        };

        // Only the unmarked non-transfer row is deletable by default.
        assert_eq!(counts(false, false, false), 1);
        assert_eq!(counts(false, false, true), 2);
        assert_eq!(counts(false, true, false), 2);
        assert_eq!(counts(true, false, false), 2);
        assert_eq!(counts(false, true, true), 3);
        assert_eq!(counts(true, true, false), 3);
        assert_eq!(counts(true, true, true), 4);
    }

    #[test]
    fn clear_clipboard_history_include_favorites_does_not_override_tag_protection() {
        let (_path, db) = temp_db("clear-fav-does-not-remove-tagged");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, is_favorite) \
                 VALUES ('plain_text', 'normal', 701, ?1, ?1, 0), \
                        ('plain_text', 'tagged-favorite', 702, ?1, ?1, 1), \
                        ('plain_text', 'favorite', 703, ?1, ?1, 1)",
                params!["2026-07-28T00:00:00Z"],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "fav-tag", "#FF0000", "2026-07-28T00:00:00Z");
        let tagged_favorite_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = 702",
                [],
                |row| row.get(0),
            )
            .unwrap();
        tag_item(&db, tagged_favorite_id, tag_id);

        // Favorites may be included while tagged items remain protected.
        // A favorite that is also tagged therefore must stay.
        let result = db
            .clear_clipboard_history("test-device", true, false, false)
            .unwrap();

        assert_eq!(result.deleted_items, 2);
        assert_eq!(result.deleted_favorites, 1);
        assert!(db.get_by_hash(701).unwrap().is_none());
        assert!(db.get_by_hash(702).unwrap().is_some());
        assert!(db.get_by_hash(703).unwrap().is_none());
    }

    #[test]
    fn update_sync_item_image_marks_sync_pending_and_keeps_source_metadata() {
        let (_path, db) = temp_db("sync-item-pending");
        let images_dir = crate::core::paths::images_dir();
        let local_path = images_dir.join(format!(
            "local-captured-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, source_app_icon, existence_observed_at) \
                 VALUES ('image', '', 601, ?1, ?1, ?2, 'Local App', 'icon', ?3)",
                params![
                    "2026-07-28T00:00:00Z",
                    local_path.to_string_lossy(),
                    "2026-07-28T00:00:00Z"
                ],
            )
            .unwrap();

        // A newer remote version points at a sync blob that may not be
        // downloaded yet (e.g. failed download).
        let remote = crate::core::sync::SyncItem {
            content_type: "image".to_string(),
            full_text: String::new(),
            content_hash: 601,
            created_at: "2026-07-28T00:00:00Z".to_string(),
            updated_at: "2026-07-28T01:00:00Z".to_string(),
            rich_data: String::new(),
            is_favorite: false,
            note: String::new(),
            size: 0,
            tags: Vec::new(),
            meta_type: String::new(),
            image_width: 100,
            image_height: 100,
            image_blob: "0000000000000259.jpg".to_string(),
        };
        let id = db.get_by_hash(601).unwrap().unwrap().id;
        db.update_sync_item(id, &remote).unwrap();

        // Local display metadata is preserved; the sync-pending flag marks
        // the item as sync-owned so the classifier protects it while the
        // blob is missing.
        let item = db.get_by_hash(601).unwrap().unwrap();
        assert_eq!(item.source_app_name, "Local App");
        assert_eq!(item.source_app_icon, "icon");
        assert!(item.image_path.ends_with("0000000000000259.jpg"));

        let candidates = db.find_stale_item_candidates().unwrap().0;
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].sync_pending);
        assert_eq!(
            crate::core::cache_cleanup::classify_item_status(&candidates[0]),
            crate::core::cache_cleanup::ItemStatus::Protected {
                reason: crate::core::types::PathStatusReason::PendingSync
            }
        );

        // Blob download completes → path recorded and pending cleared.
        let blob = images_dir.join("0000000000000259.jpg");
        std::fs::write(&blob, b"jpg").unwrap();
        db.set_item_image_path(601, &blob.to_string_lossy())
            .unwrap();
        let candidates = db.find_stale_item_candidates().unwrap().0;
        assert!(!candidates[0].sync_pending);
        assert_eq!(
            crate::core::cache_cleanup::classify_item_status(&candidates[0]),
            crate::core::cache_cleanup::ItemStatus::Present
        );
        std::fs::remove_file(&blob).unwrap();
    }

    #[test]
    fn obsolete_observation_timestamps_do_not_gate_stale_cleanup() {
        let (_path, db) = temp_db("stale-corrupt-obs");
        let images_dir = crate::core::paths::images_dir();
        let missing = images_dir.join(format!(
            "missing-local-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name) \
                 VALUES ('image', '', 701, ?1, ?1, ?2, 'Local App')",
                params!["2026-07-28T00:00:00Z", missing.to_string_lossy()],
            )
            .unwrap();
        // A corrupt observation: count already at 1, but timestamps are
        // garbage. If parsed as UNIX_EPOCH the grace period would appear
        // satisfied and one more scan would delete the item.
        db.conn
            .execute(
                "INSERT INTO stale_item_observations \
                 (item_id, content_hash, item_updated_at, first_missing_at, last_checked_at, \
                  consecutive_missing_count, last_status, last_reason) \
                 SELECT id, content_hash, 'garbage', 'garbage', 'garbage', 1, 'missing', '' \
                 FROM clipboard_items WHERE content_hash = 701",
                [],
            )
            .unwrap();

        // Observation history is ignored by validity and cleanup.
        let candidates = db.find_stale_item_candidates().unwrap().0;
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].observation.is_none());

        let t0 = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let mut stats = crate::core::cache_cleanup::CleanupStats {
            scan_complete: true,
            ..crate::core::cache_cleanup::CleanupStats::default()
        };
        crate::core::cache_cleanup::run_stale_scan(&db, t0, None, &mut stats);
        assert_eq!(stats.stale_eligible, 1);
        assert_eq!(stats.stale_items, 1);
        assert_eq!(count_items(&db), 0);
    }

    #[test]
    fn obsolete_observation_count_does_not_gate_stale_cleanup() {
        let (_path, db) = temp_db("stale-corrupt-count");
        let images_dir = crate::core::paths::images_dir();
        let missing = images_dir.join(format!(
            "missing-local-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name) \
                 VALUES ('image', '', 702, ?1, ?1, ?2, 'Local App')",
                params!["2026-07-28T00:00:00Z", missing.to_string_lossy()],
            )
            .unwrap();
        // Valid timestamps (already past the grace period) but a corrupt
        // negative count. Cast to u32 would make it huge and instantly
        // satisfy the delete threshold.
        db.conn
            .execute(
                "INSERT INTO stale_item_observations \
                 (item_id, content_hash, item_updated_at, first_missing_at, last_checked_at, \
                  consecutive_missing_count, last_status, last_reason) \
                 SELECT id, content_hash, '2026-07-20T00:00:00Z', '2026-07-20T00:00:00Z', \
                        '2026-07-28T00:00:00Z', -5, 'missing', '' \
                 FROM clipboard_items WHERE content_hash = 702",
                [],
            )
            .unwrap();

        // Legacy observation data has no effect on the shared status.
        let candidates = db.find_stale_item_candidates().unwrap().0;
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].observation.is_none());

        let t0 = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let mut stats = crate::core::cache_cleanup::CleanupStats {
            scan_complete: true,
            ..crate::core::cache_cleanup::CleanupStats::default()
        };
        crate::core::cache_cleanup::run_stale_scan(&db, t0, None, &mut stats);
        assert_eq!(stats.stale_eligible, 1);
        assert_eq!(stats.stale_items, 1);
        assert_eq!(count_items(&db), 0);
    }

    #[test]
    fn local_upsert_clears_sync_pending() {
        let (_path, db) = temp_db("upsert-clears-pending");
        let images_dir = crate::core::paths::images_dir();
        let blob = images_dir.join("0000000000000259.jpg");
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, sync_pending) \
                 VALUES ('image', '', 801, ?1, ?1, ?2, 'Local App', 1)",
                params!["2026-07-28T00:00:00Z", blob.to_string_lossy()],
            )
            .unwrap();

        // A local clipboard capture of the same content (same hash) ends the
        // sync-pending state: the item is locally managed again.
        let mut item = ClipboardItem::new_image(0, &blob.to_string_lossy(), 801, 100, 100, None);
        item.source_app_name = "Local App".to_string();
        item.existence_observed_at = "2026-07-28T01:00:00Z".to_string();
        item.updated_at = "2026-07-28T01:00:00Z".parse().unwrap();
        db.upsert(&item).unwrap();

        let pending: i64 = db
            .conn
            .query_row(
                "SELECT sync_pending FROM clipboard_items WHERE content_hash = 801",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pending, 0);
    }

    #[test]
    fn stale_candidates_skip_rows_with_unparseable_timestamps() {
        let (_path, db) = temp_db("stale-tolerant");
        let images_dir = crate::core::paths::images_dir();
        let missing = images_dir.join(format!(
            "missing-local-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        // A normal candidate with evidence.
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, existence_observed_at) \
                 VALUES ('image', '', 401, ?1, ?1, ?2, 'Local App', ?3)",
                params![
                    "2026-07-28T00:00:00Z",
                    missing.to_string_lossy(),
                    "2026-07-28T00:00:00Z"
                ],
            )
            .unwrap();
        // A corrupt row whose updated_at cannot be parsed.
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name) \
                 VALUES ('image', '', 402, ?1, 'not-a-timestamp', ?2, 'Local App')",
                params!["2026-07-28T00:00:00Z", missing.to_string_lossy()],
            )
            .unwrap();

        let (candidates, skipped) = db.find_stale_item_candidates().unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(skipped, 1);
        assert_eq!(candidates[0].content_hash, 401);
    }

    #[test]
    fn stale_cleanup_deletes_missing_local_image_but_keeps_pending_sync_image() {
        let (_path, db) = temp_db("stale-images");
        let images_dir = crate::core::paths::images_dir();
        let local_image = images_dir.join(format!(
            "missing-local-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let synced_image = images_dir.join(format!(
            "missing-synced-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        assert!(!local_image.exists());
        assert!(!synced_image.exists());

        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, meta_type) \
                 VALUES ('image', '', 301, ?1, ?1, ?2, 'Local App', '')",
                params![
                    "2026-07-28T00:00:00Z",
                    local_image.to_string_lossy().as_ref()
                ],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                  source_app_name, meta_type, sync_pending) \
                 VALUES ('image', '', 302, ?1, ?1, ?2, '', '', 1)",
                params![
                    "2026-07-28T00:00:00Z",
                    synced_image.to_string_lossy().as_ref()
                ],
            )
            .unwrap();

        let (candidates, skipped) = db.find_stale_item_candidates().unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(skipped, 0);

        let t0 = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();

        // The local image is stale and deleted immediately; the synced image
        // is protected (PendingSync) and survives.
        let mut stats = crate::core::cache_cleanup::CleanupStats::default();
        crate::core::cache_cleanup::run_stale_scan(&db, t0, None, &mut stats);
        assert_eq!(stats.stale_scanned, 2);
        assert_eq!(stats.stale_protected, 1);
        assert_eq!(stats.stale_items, 1);
        assert!(db.get_by_hash(301).unwrap().is_none());
        assert!(db.get_by_hash(302).unwrap().is_some());
    }

    #[test]
    fn stale_cleanup_protects_curated_items_like_retention_does() {
        let (_path, db) = temp_db("stale-curated");
        let images_dir = crate::core::paths::images_dir();
        let missing = |kind: &str, hash: u64| {
            images_dir.join(format!(
                "missing-{kind}-{hash}-{}-{}.png",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
            ))
        };

        // One row per curation kind, each pointing at a missing managed image
        // that the shared classifier reports as DefinitelyMissing.
        for (kind, hash) in [
            ("plain", 801u64),
            ("favorite", 802),
            ("tagged", 803),
            ("noted", 804),
            ("hotkey", 805),
        ] {
            let image_path = missing(kind, hash).to_string_lossy().into_owned();
            db.conn
                .execute(
                    "INSERT INTO clipboard_items \
                     (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                      source_app_name) \
                     VALUES ('image', '', ?1, ?2, ?2, ?3, 'Local App')",
                    params![hash as i64, "2026-07-28T00:00:00Z", image_path],
                )
                .unwrap();
        }
        let tag_id = insert_tag(&db, "curated", "#FF0000", "2026-07-28T00:00:00Z");
        tag_item(&db, item_id(&db, 803), tag_id);
        db.conn
            .execute(
                "UPDATE clipboard_items SET is_favorite = 1 WHERE content_hash = 802",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "UPDATE clipboard_items SET note = 'keep' WHERE content_hash = 804",
                [],
            )
            .unwrap();
        db.conn
            .execute(
                "UPDATE clipboard_items SET custom_hotkey = 'Ctrl+Alt+1' WHERE content_hash = 805",
                [],
            )
            .unwrap();

        // Only the plain row is a candidate: curation is what makes an item
        // permanent, for the item limit, the retention window and stale
        // cleanup alike.
        let (candidates, skipped) = db.find_stale_item_candidates().unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].content_hash, 801);

        let t0 = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let mut stats = crate::core::cache_cleanup::CleanupStats::default();
        crate::core::cache_cleanup::run_stale_scan(&db, t0, None, &mut stats);
        assert_eq!(stats.stale_scanned, 1);
        assert_eq!(stats.stale_items, 1);
        assert!(db.get_by_hash(801).unwrap().is_none());
        for hash in [802u64, 803, 804, 805] {
            assert!(
                db.get_by_hash(hash).unwrap().is_some(),
                "curated item {hash} must survive stale cleanup"
            );
        }
        // The protected tagged row keeps its tag association too.
        let associations: u32 = db
            .conn
            .query_row("SELECT COUNT(*) FROM item_tags", [], |row| row.get(0))
            .unwrap();
        assert_eq!(associations, 1);
    }

    #[test]
    fn stale_delete_skips_items_curated_after_the_scan() {
        let (_path, db) = temp_db("stale-curated-recheck");
        let images_dir = crate::core::paths::images_dir();
        for hash in [811u64, 812] {
            let image_path = images_dir
                .join(format!(
                    "missing-recheck-{hash}-{}-{}.png",
                    std::process::id(),
                    chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
                ))
                .to_string_lossy()
                .into_owned();
            db.conn
                .execute(
                    "INSERT INTO clipboard_items \
                     (content_type, full_text, content_hash, created_at, updated_at, image_path, \
                      source_app_name) \
                     VALUES ('image', '', ?1, ?2, ?2, ?3, 'Local App')",
                    params![hash as i64, "2026-07-28T00:00:00Z", image_path],
                )
                .unwrap();
        }

        let updated_at = "2026-07-28T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let confirmed: Vec<crate::core::cache_cleanup::ConfirmedStaleItem> = [811u64, 812]
            .into_iter()
            .map(|hash| crate::core::cache_cleanup::ConfirmedStaleItem {
                id: item_id(&db, hash),
                content_hash: hash,
                expected_updated_at: updated_at,
            })
            .collect();

        // The user notes one item and tags the other between the scan and the
        // deletion transaction. Identity and filesystem state still match, so
        // only the shared predicate can stop them.
        db.conn
            .execute(
                "UPDATE clipboard_items SET note = 'keep me' WHERE content_hash = 811",
                [],
            )
            .unwrap();
        let tag_id = insert_tag(&db, "late-tag", "#FF0000", "2026-07-28T00:00:00Z");
        tag_item(&db, item_id(&db, 812), tag_id);

        let result = db.delete_stale_items(&confirmed, None).unwrap();
        assert_eq!(result.deleted_items, 0);
        assert_eq!(count_items(&db), 2);
    }

    // ── touch_items (batch usage-time updates) ──────────────────────

    #[test]
    fn touch_items_updates_all_ids_across_chunk_boundaries() {
        let db = Database::open(":memory:").unwrap();
        let old = "2020-01-01T00:00:00Z";
        let mut ids = Vec::with_capacity(1001);
        for i in 0..1001i64 {
            db.conn
                .execute(
                    "INSERT INTO clipboard_items \
                     (content_type, full_text, content_hash, created_at, updated_at, meta_type) \
                     VALUES ('plain_text', ?1, ?2, ?3, ?3, '')",
                    params![format!("item {i}"), i, old],
                )
                .unwrap();
            ids.push(db.conn.last_insert_rowid());
        }

        let now = "2026-08-10T00:00:00Z";
        let affected = db.touch_items(&ids, now).unwrap();
        assert_eq!(affected, 1001);

        let count: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items WHERE updated_at = ?1",
                params![now],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1001);
    }

    #[test]
    fn touch_items_is_atomic_on_failure() {
        let db = Database::open(":memory:").unwrap();
        db.conn
            .execute(
                "INSERT INTO clipboard_items \
                 (content_type, full_text, content_hash, created_at, updated_at, meta_type) \
                 VALUES ('plain_text', 'a', 1, ?1, ?1, ''), \
                        ('plain_text', 'b', 2, ?1, ?1, '')",
                params!["2020-01-01T00:00:00Z"],
            )
            .unwrap();
        db.conn
            .execute_batch(
                "CREATE TRIGGER reject_touch BEFORE UPDATE OF updated_at ON clipboard_items \
                 BEGIN SELECT RAISE(ABORT, 'reject'); END;",
            )
            .unwrap();

        let ids: Vec<i64> = db
            .conn
            .prepare("SELECT id FROM clipboard_items ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(db.touch_items(&ids, "2026-08-10T00:00:00Z").is_err());

        // No partial update: both rows keep the old timestamp.
        let count: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items \
                 WHERE updated_at = '2020-01-01T00:00:00Z'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn touch_items_empty_is_noop() {
        let db = Database::open(":memory:").unwrap();
        assert_eq!(db.touch_items(&[], "2026-08-10T00:00:00Z").unwrap(), 0);
    }

    /// The list projection and `html_text::preview_html` must cut the preview at
    /// the same place. The rule is "past half the budget", and `instr` is
    /// 1-based, so a head of exactly half the budget has to stay put on both
    /// sides or a keyword page and the list disagree about the same payload.
    #[test]
    fn list_projection_agrees_with_preview_html_at_the_head_reserve() {
        let (_path, db) = temp_db("list-html-preview-lockstep");
        let limit = LIST_RICH_HTML_LIMIT;
        let sql = format!(
            "SELECT {} FROM clipboard_items WHERE content_hash = ?1",
            list_item_select_columns()
        );

        for head in [limit / 2 - 1, limit / 2, limit / 2 + 1, limit / 2 + 200] {
            let html = format!(
                "{}<!--StartFragment--><p>{}</p>",
                "x".repeat(head),
                "y".repeat(limit)
            );
            db.conn
                .execute(
                    "INSERT INTO clipboard_items (content_type, full_text, content_hash, created_at, updated_at, rich_data) \
                     VALUES ('rich_text', 'body', ?1, '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z', ?2)",
                    rusqlite::params![head as i64, serde_json::json!({ "html": html }).to_string()],
                )
                .unwrap();

            let projected: String = db
                .conn
                .query_row(&sql, rusqlite::params![head as i64], |row| row.get(7))
                .unwrap();
            let projected = serde_json::from_str::<serde_json::Value>(&projected)
                .unwrap()
                .get("html")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();

            assert_eq!(
                projected,
                crate::core::html_text::preview_html(&html, limit),
                "head of {head} characters"
            );
        }
    }

    #[test]
    fn startup_prune_clears_only_oversized_icons() {
        let db = Database::open(":memory:").unwrap();
        let mut huge = ClipboardItem::new_text(
            0,
            "huge icon",
            crate::core::types::ContentType::PlainText,
            None,
            None,
        );
        huge.source_app_icon = "x".repeat(super::SOURCE_APP_ICON_INLINE_LIMIT + 1);
        db.upsert(&huge).unwrap();
        let mut small = ClipboardItem::new_text(
            0,
            "small icon",
            crate::core::types::ContentType::PlainText,
            None,
            None,
        );
        small.source_app_icon = "x".repeat(16);
        db.upsert(&small).unwrap();

        db.prune_oversized_source_icons().unwrap();

        let huge_icon: String = db
            .conn
            .query_row(
                "SELECT source_app_icon FROM clipboard_items WHERE full_text = 'huge icon'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let small_icon: String = db
            .conn
            .query_row(
                "SELECT source_app_icon FROM clipboard_items WHERE full_text = 'small icon'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(huge_icon.is_empty());
        assert_eq!(small_icon.len(), 16);
    }
}
