use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use av_core_types::{
    AvError, AvResult, CoverageState, MediaFingerprint, SubtitleSegment, SubtitleStatus,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

/// Cached media session state loaded from SQLite on reopen.
#[derive(Debug, Clone, Default)]
pub struct CachedSession {
    pub last_position_ms: u64,
    pub chunk_states: HashMap<u32, CoverageState>,
    pub chunk_bounds: HashMap<u32, (u64, u64)>,
    pub segments: Vec<SubtitleSegment>,
}

/// SQLite-backed persistence for subtitle segments, chunk readiness states, and resume positions.
pub struct SubtitleCache {
    conn: Mutex<Connection>,
}

impl SubtitleCache {
    /// Opens or creates the SQLite cache database at `db_path`.
    pub fn open(db_path: &Path) -> AvResult<Self> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(db_path).map_err(sqlite_err)?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Opens an ephemeral in-memory SQLite cache (useful for tests or incognito-only instances).
    pub fn open_in_memory() -> AvResult<Self> {
        let conn = Connection::open_in_memory().map_err(sqlite_err)?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn init_schema(conn: &Connection) -> AvResult<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS media_sessions (
                fingerprint TEXT PRIMARY KEY,
                last_path TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                last_position_ms INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS chunk_states (
                fingerprint TEXT NOT NULL,
                chunk_index INTEGER NOT NULL,
                state TEXT NOT NULL,
                start_ms INTEGER,
                end_ms INTEGER,
                PRIMARY KEY (fingerprint, chunk_index)
            );
            CREATE TABLE IF NOT EXISTS subtitle_segments (
                id TEXT PRIMARY KEY,
                fingerprint TEXT NOT NULL,
                chunk_index INTEGER NOT NULL,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                ja_text TEXT NOT NULL,
                zh_text TEXT,
                avg_logprob REAL NOT NULL,
                no_speech_prob REAL NOT NULL,
                status TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_subtitle_segments_fp_time
                ON subtitle_segments (fingerprint, start_ms, end_ms);
            CREATE INDEX IF NOT EXISTS idx_subtitle_segments_fp_chunk
                ON subtitle_segments (fingerprint, chunk_index);",
        )
        .map_err(sqlite_err)?;

        for alter_sql in [
            "ALTER TABLE chunk_states ADD COLUMN start_ms INTEGER",
            "ALTER TABLE chunk_states ADD COLUMN end_ms INTEGER",
        ] {
            if let Err(err) = conn.execute(alter_sql, []) {
                if !err.to_string().to_lowercase().contains("duplicate column name") {
                    return Err(sqlite_err(err));
                }
            }
        }
        Ok(())
    }

    /// Inserts or refreshes a media session header while preserving `last_position_ms`.
    pub fn upsert_session(
        &self,
        fp: &MediaFingerprint,
        last_path: &str,
        duration_ms: u64,
    ) -> AvResult<()> {
        let conn = self.conn.lock().map_err(lock_err)?;
        let now = Utc::now().timestamp();
        conn.execute(
            "INSERT INTO media_sessions (fingerprint, last_path, duration_ms, last_position_ms, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4)
             ON CONFLICT(fingerprint) DO UPDATE SET
                last_path = excluded.last_path,
                duration_ms = excluded.duration_ms,
                updated_at = excluded.updated_at",
            params![fp.as_str(), last_path, duration_ms as i64, now],
        )
        .map_err(sqlite_err)?;
        Ok(())
    }

    /// Loads cached playback position, chunk states, and subtitle segments for `fp`.
    pub fn load_session_cache(&self, fp: &MediaFingerprint) -> AvResult<CachedSession> {
        let conn = self.conn.lock().map_err(lock_err)?;

        let last_position_ms = conn
            .query_row(
                "SELECT last_position_ms FROM media_sessions WHERE fingerprint = ?1",
                params![fp.as_str()],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(sqlite_err)?
            .map(|v| v.max(0) as u64)
            .unwrap_or(0);

        let mut chunk_states = HashMap::new();
        let mut chunk_bounds = HashMap::new();
        {
            let mut stmt = conn
                .prepare(
                    "SELECT chunk_index, state, start_ms, end_ms FROM chunk_states WHERE fingerprint = ?1",
                )
                .map_err(sqlite_err)?;
            let rows = stmt
                .query_map(params![fp.as_str()], |row| {
                    let idx: i64 = row.get(0)?;
                    let state_str: String = row.get(1)?;
                    let start_ms: Option<i64> = row.get(2)?;
                    let end_ms: Option<i64> = row.get(3)?;
                    Ok((idx, state_str, start_ms, end_ms))
                })
                .map_err(sqlite_err)?;

            for row in rows {
                let (idx, state_str, start_ms, end_ms) = row.map_err(sqlite_err)?;
                if idx >= 0 {
                    let chunk_idx = idx as u32;
                    chunk_states.insert(chunk_idx, decode_coverage_state(&state_str));
                    if let (Some(start), Some(end)) = (start_ms, end_ms) {
                        if start >= 0 && end > start {
                            chunk_bounds.insert(chunk_idx, (start as u64, end as u64));
                        }
                    }
                }
            }
        }

        let mut segments = Vec::new();
        {
            let mut stmt = conn
                .prepare(
                    "SELECT id, chunk_index, start_ms, end_ms, ja_text, zh_text, avg_logprob, no_speech_prob, status
                     FROM subtitle_segments
                     WHERE fingerprint = ?1
                     ORDER BY start_ms ASC, end_ms ASC",
                )
                .map_err(sqlite_err)?;

            let rows = stmt
                .query_map(params![fp.as_str()], |row| {
                    let id: String = row.get(0)?;
                    let chunk_index: i64 = row.get(1)?;
                    let start_ms: i64 = row.get(2)?;
                    let end_ms: i64 = row.get(3)?;
                    let ja_text: String = row.get(4)?;
                    let zh_text: Option<String> = row.get(5)?;
                    let avg_logprob: f64 = row.get(6)?;
                    let no_speech_prob: f64 = row.get(7)?;
                    let status_str: String = row.get(8)?;
                    Ok(SubtitleSegment {
                        id,
                        chunk_index: chunk_index.max(0) as u32,
                        start_ms: start_ms.max(0) as u64,
                        end_ms: end_ms.max(0) as u64,
                        ja_text,
                        zh_text,
                        avg_logprob: avg_logprob as f32,
                        no_speech_prob: no_speech_prob as f32,
                        status: decode_subtitle_status(&status_str),
                    })
                })
                .map_err(sqlite_err)?;

            for row in rows {
                segments.push(row.map_err(sqlite_err)?);
            }
        }

        Ok(CachedSession {
            last_position_ms,
            chunk_states,
            chunk_bounds,
            segments,
        })
    }

    /// Atomically saves a chunk's completion state and replaces all segments belonging to that chunk.
    pub fn save_chunk_result(
        &self,
        fp: &MediaFingerprint,
        chunk_index: u32,
        state: CoverageState,
        segments: &[SubtitleSegment],
    ) -> AvResult<()> {
        self.save_chunk_result_inner(fp, chunk_index, state, None, segments)
    }

    /// Atomically saves a chunk's completion state, adaptive `(start_ms, end_ms)` bounds,
    /// and replaces all segments belonging to that chunk.
    pub fn save_chunk_result_with_bounds(
        &self,
        fp: &MediaFingerprint,
        chunk_index: u32,
        state: CoverageState,
        start_ms: u64,
        end_ms: u64,
        segments: &[SubtitleSegment],
    ) -> AvResult<()> {
        self.save_chunk_result_inner(fp, chunk_index, state, Some((start_ms, end_ms)), segments)
    }

    fn save_chunk_result_inner(
        &self,
        fp: &MediaFingerprint,
        chunk_index: u32,
        state: CoverageState,
        bounds: Option<(u64, u64)>,
        segments: &[SubtitleSegment],
    ) -> AvResult<()> {
        let mut conn = self.conn.lock().map_err(lock_err)?;
        let tx = conn.transaction().map_err(sqlite_err)?;

        let (start_col, end_col): (Option<i64>, Option<i64>) = match bounds {
            Some((start_ms, end_ms)) => (Some(start_ms as i64), Some(end_ms as i64)),
            None => (None, None),
        };

        tx.execute(
            "INSERT OR REPLACE INTO chunk_states (fingerprint, chunk_index, state, start_ms, end_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                fp.as_str(),
                chunk_index as i64,
                encode_coverage_state(state),
                start_col,
                end_col,
            ],
        )
        .map_err(sqlite_err)?;

        tx.execute(
            "DELETE FROM subtitle_segments WHERE fingerprint = ?1 AND chunk_index = ?2",
            params![fp.as_str(), chunk_index as i64],
        )
        .map_err(sqlite_err)?;

        {
            let mut insert_stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO subtitle_segments
                     (id, fingerprint, chunk_index, start_ms, end_ms, ja_text, zh_text, avg_logprob, no_speech_prob, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(sqlite_err)?;

            for seg in segments {
                insert_stmt
                    .execute(params![
                        seg.id,
                        fp.as_str(),
                        chunk_index as i64,
                        seg.start_ms as i64,
                        seg.end_ms as i64,
                        seg.ja_text,
                        seg.zh_text,
                        seg.avg_logprob as f64,
                        seg.no_speech_prob as f64,
                        encode_subtitle_status(seg.status),
                    ])
                    .map_err(sqlite_err)?;
            }
        }

        tx.commit().map_err(sqlite_err)?;
        Ok(())
    }

    /// Updates a manually edited subtitle segment and marks its status as `Edited`.
    pub fn update_segment(
        &self,
        fp: &MediaFingerprint,
        segment_id: &str,
        ja_text: &str,
        zh_text: Option<&str>,
    ) -> AvResult<bool> {
        let conn = self.conn.lock().map_err(lock_err)?;
        let changed = conn
            .execute(
                "UPDATE subtitle_segments
                 SET ja_text = ?1, zh_text = ?2, status = ?3
                 WHERE fingerprint = ?4 AND id = ?5",
                params![
                    ja_text,
                    zh_text,
                    encode_subtitle_status(SubtitleStatus::Edited),
                    fp.as_str(),
                    segment_id,
                ],
            )
            .map_err(sqlite_err)?;
        Ok(changed > 0)
    }

    /// Persists the user's latest playback position for instant resume on reopen.
    pub fn save_playback_position(&self, fp: &MediaFingerprint, pos_ms: u64) -> AvResult<()> {
        let conn = self.conn.lock().map_err(lock_err)?;
        let now = Utc::now().timestamp();
        conn.execute(
            "UPDATE media_sessions
             SET last_position_ms = ?1, updated_at = ?2
             WHERE fingerprint = ?3",
            params![pos_ms as i64, now, fp.as_str()],
        )
        .map_err(sqlite_err)?;
        Ok(())
    }

    /// Deletes all cached session data, chunk states, and subtitle segments for `fp`.
    pub fn clear_session(&self, fp: &MediaFingerprint) -> AvResult<()> {
        let mut conn = self.conn.lock().map_err(lock_err)?;
        let tx = conn.transaction().map_err(sqlite_err)?;

        tx.execute(
            "DELETE FROM subtitle_segments WHERE fingerprint = ?1",
            params![fp.as_str()],
        )
        .map_err(sqlite_err)?;
        tx.execute(
            "DELETE FROM chunk_states WHERE fingerprint = ?1",
            params![fp.as_str()],
        )
        .map_err(sqlite_err)?;
        tx.execute(
            "DELETE FROM media_sessions WHERE fingerprint = ?1",
            params![fp.as_str()],
        )
        .map_err(sqlite_err)?;

        tx.commit().map_err(sqlite_err)?;
        Ok(())
    }
}

fn encode_coverage_state(state: CoverageState) -> &'static str {
    match state {
        CoverageState::Pending => "pending",
        CoverageState::Processing => "processing",
        CoverageState::Ready => "ready",
        CoverageState::NoSpeech => "no_speech",
        CoverageState::Failed => "failed",
    }
}

fn decode_coverage_state(s: &str) -> CoverageState {
    match s {
        "pending" => CoverageState::Pending,
        "processing" => CoverageState::Processing,
        "ready" => CoverageState::Ready,
        "no_speech" => CoverageState::NoSpeech,
        "failed" => CoverageState::Failed,
        _ => CoverageState::Pending,
    }
}

fn encode_subtitle_status(status: SubtitleStatus) -> &'static str {
    match status {
        SubtitleStatus::Transcribed => "transcribed",
        SubtitleStatus::Translated => "translated",
        SubtitleStatus::Edited => "edited",
        SubtitleStatus::FallbackRaw => "fallback_raw",
    }
}

fn decode_subtitle_status(s: &str) -> SubtitleStatus {
    match s {
        "transcribed" => SubtitleStatus::Transcribed,
        "translated" => SubtitleStatus::Translated,
        "edited" => SubtitleStatus::Edited,
        "fallback_raw" => SubtitleStatus::FallbackRaw,
        _ => SubtitleStatus::Transcribed,
    }
}

fn sqlite_err(err: rusqlite::Error) -> AvError {
    AvError::Storage(err.to_string())
}

fn lock_err<T>(err: std::sync::PoisonError<T>) -> AvError {
    AvError::Storage(format!("SQLite mutex poisoned: {err}"))
}
