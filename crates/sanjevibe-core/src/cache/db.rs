use crate::error::{CoreError, Result};
use crate::models::{
    AudioMode, BackupPlaylistRecord, BackupTrackRecord, DownloadRecord, EqBandConfig,
    EqBandFilterType, ImportSummary, LibraryBackupFile, LocalAuthState, MixerConfig,
    PlaylistRecord, SavedNormalProfile, Song, StudioPreset, TasteProfile, TrackRecord,
};
use crate::taste::{
    split_artists, TasteEvent, TasteSignalKind, MAX_TASTE_EVENTS, MAX_TASTE_TRANSITIONS,
    MAX_TASTE_WEIGHTS,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

/// Thread-safe SQLite store for SanjeVibe's library, playlists, offline downloads,
/// Custom Mixer presets, local Google auth session, and cross-platform JSON backup/restore.
pub struct LibraryDb {
    conn: Mutex<Connection>,
}

impl LibraryDb {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let p = path.as_ref();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(p)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        }
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["", "-wal", "-shm"] {
                let target = if suffix.is_empty() {
                    p.to_path_buf()
                } else {
                    std::path::PathBuf::from(format!("{}{}", p.to_string_lossy(), suffix))
                };
                if target.exists() {
                    let _ =
                        std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
        db.seed_default_presets()?;
        db.seed_studio_presets()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        db.seed_default_presets()?;
        db.seed_studio_presets()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA cache_size = -2048;
            PRAGMA temp_store = FILE;
            PRAGMA mmap_size = 0;

            CREATE TABLE IF NOT EXISTS tracks (
                video_id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                thumbnail TEXT,
                duration INTEGER NOT NULL DEFAULT 0,
                liked INTEGER NOT NULL DEFAULT 0,
                liked_at TEXT,
                play_count INTEGER NOT NULL DEFAULT 0,
                skip_count INTEGER NOT NULL DEFAULT 0,
                last_played TEXT,
                disliked INTEGER NOT NULL DEFAULT 0,
                listened_seconds REAL NOT NULL DEFAULT 0.0,
                local_file TEXT
            );

            CREATE TABLE IF NOT EXISTS playlists (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL,
                track_ids_json TEXT NOT NULL DEFAULT '[]'
            );

            CREATE TABLE IF NOT EXISTS mixer_presets (
                name TEXT PRIMARY KEY,
                config_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS auth_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                state_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS studio_presets (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                is_builtin INTEGER NOT NULL DEFAULT 0,
                preset_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS normal_profile (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                profile_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS taste_profile (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                profile_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS excluded_artists (
                artist_lower TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS downloads (
                video_id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                thumbnail TEXT,
                duration INTEGER NOT NULL DEFAULT 0,
                local_path TEXT NOT NULL,
                byte_size INTEGER NOT NULL DEFAULT 0,
                codec TEXT NOT NULL DEFAULT 'AAC/M4A',
                bitrate_kbps INTEGER,
                downloaded_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS taste_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                video_id TEXT NOT NULL,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                genre_tag TEXT,
                signal TEXT NOT NULL,
                weight REAL NOT NULL,
                created_at_epoch INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_taste_events_created_at
                ON taste_events(created_at_epoch DESC);

            CREATE TABLE IF NOT EXISTS taste_weights (
                entity_type TEXT NOT NULL,
                entity_key TEXT NOT NULL,
                score REAL NOT NULL DEFAULT 0.0,
                updated_at_epoch INTEGER NOT NULL,
                PRIMARY KEY (entity_type, entity_key)
            );

            CREATE TABLE IF NOT EXISTS taste_transitions (
                prev_video_id TEXT NOT NULL,
                next_video_id TEXT NOT NULL,
                count INTEGER NOT NULL DEFAULT 1,
                updated_at_epoch INTEGER NOT NULL,
                PRIMARY KEY (prev_video_id, next_video_id)
            );

            CREATE INDEX IF NOT EXISTS idx_taste_transitions_prev
                ON taste_transitions(prev_video_id, count DESC);

            CREATE INDEX IF NOT EXISTS idx_tracks_liked
                ON tracks(liked, liked_at DESC);

            CREATE INDEX IF NOT EXISTS idx_tracks_last_played
                ON tracks(last_played DESC);

            CREATE INDEX IF NOT EXISTS idx_tracks_disliked
                ON tracks(disliked) WHERE disliked = 1;

            CREATE INDEX IF NOT EXISTS idx_tracks_local_file
                ON tracks(local_file) WHERE local_file IS NOT NULL;

            CREATE INDEX IF NOT EXISTS idx_taste_events_video_time
                ON taste_events(video_id, created_at_epoch DESC);
            ",
        )?;
        Ok(())
    }

    fn seed_default_presets(&self) -> Result<()> {
        let presets = default_builtin_presets();
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM mixer_presets", [], |r| r.get(0))?;
        if count == 0 {
            let now = Utc::now().to_rfc3339();
            for p in presets {
                let json = serde_json::to_string(&p)?;
                conn.execute(
                    "INSERT OR IGNORE INTO mixer_presets (name, config_json, updated_at) VALUES (?1, ?2, ?3)",
                    params![p.preset_name, json, now],
                )?;
            }
        }
        Ok(())
    }

    fn seed_studio_presets(&self) -> Result<()> {
        let presets = default_studio_presets();
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        for p in presets {
            let json = serde_json::to_string(&p)?;
            conn.execute(
                "INSERT OR IGNORE INTO studio_presets (id, name, is_builtin, preset_json, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![p.id, p.name, p.is_builtin as i64, json, now],
            )?;
        }
        Ok(())
    }

    pub fn upsert_song(&self, song: &Song) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "
            INSERT INTO tracks (video_id, title, artist, thumbnail, duration)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(video_id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                thumbnail = COALESCE(excluded.thumbnail, tracks.thumbnail),
                duration = CASE WHEN excluded.duration > 0 THEN excluded.duration ELSE tracks.duration END
            ",
            params![song.id, song.title, song.artist, song.thumbnail, song.duration],
        )?;
        Ok(())
    }

    pub fn toggle_like(&self, song: &Song) -> Result<bool> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        let liked: i64 = conn.query_row(
            "SELECT liked FROM tracks WHERE video_id = ?1",
            params![song.id],
            |r| r.get(0),
        )?;
        let next = liked == 0;
        let liked_at = if next {
            Some(Utc::now().to_rfc3339())
        } else {
            None
        };
        conn.execute(
            "UPDATE tracks SET liked = ?1, liked_at = ?2 WHERE video_id = ?3",
            params![next as i64, liked_at, song.id],
        )?;
        Ok(next)
    }

    pub fn set_disliked(&self, song: &Song, disliked: bool) -> Result<()> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE tracks SET disliked = ?1 WHERE video_id = ?2",
            params![disliked as i64, song.id],
        )?;
        Ok(())
    }

    /// Persists songs returned by the authenticated YT Music "Liked songs" browse into the local
    /// library with `liked = 1`, so Favorites are visible in Home and Library without a manual
    /// re-like. Idempotent: an existing `liked_at` is preserved so repeated syncs never reshuffle
    /// local ordering, and songs already liked are not counted again.
    pub fn mark_remote_liked(&self, songs: &[Song]) -> Result<usize> {
        if songs.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let mut newly_liked = 0usize;
        for song in songs {
            let already_liked: bool = tx
                .query_row(
                    "SELECT liked FROM tracks WHERE video_id = ?1",
                    params![song.id],
                    |r| r.get::<_, i64>(0).map(|v| v != 0),
                )
                .optional()?
                .unwrap_or(false);
            tx.execute(
                "
                INSERT INTO tracks (video_id, title, artist, thumbnail, duration, liked, liked_at)
                VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)
                ON CONFLICT(video_id) DO UPDATE SET
                    title = excluded.title,
                    artist = excluded.artist,
                    thumbnail = COALESCE(excluded.thumbnail, tracks.thumbnail),
                    duration = CASE WHEN excluded.duration > 0 THEN excluded.duration ELSE tracks.duration END,
                    liked = 1,
                    liked_at = COALESCE(tracks.liked_at, excluded.liked_at)
                ",
                params![song.id, song.title, song.artist, song.thumbnail, song.duration, now],
            )?;
            if !already_liked {
                newly_liked += 1;
            }
        }
        tx.commit()?;
        Ok(newly_liked)
    }

    /// Persists authenticated YT Music listening-history entries in one batched transaction.
    pub fn record_remote_history(&self, songs: &[Song], dedupe_hours: i64) -> Result<usize> {
        if songs.is_empty() {
            return Ok(0);
        }
        let now = Utc::now();
        let mut counted = 0usize;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        for (idx, song) in songs.iter().enumerate() {
            let played_at = (now - chrono::Duration::seconds(idx as i64)).to_rfc3339();
            let previous: Option<String> = tx
                .query_row(
                    "SELECT last_played FROM tracks WHERE video_id = ?1",
                    params![song.id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            tx.execute(
                "
                INSERT INTO tracks (video_id, title, artist, thumbnail, duration, last_played)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(video_id) DO UPDATE SET
                    title = excluded.title,
                    artist = excluded.artist,
                    thumbnail = COALESCE(excluded.thumbnail, tracks.thumbnail),
                    duration = CASE WHEN excluded.duration > 0 THEN excluded.duration ELSE tracks.duration END,
                    last_played = excluded.last_played
                ",
                params![
                    song.id,
                    song.title,
                    song.artist,
                    song.thumbnail,
                    song.duration,
                    played_at
                ],
            )?;
            let stale = match previous.as_deref() {
                None => true,
                Some(raw) => chrono::DateTime::parse_from_rfc3339(raw)
                    .map(|dt| now.signed_duration_since(dt).num_hours() >= dedupe_hours.max(0))
                    .unwrap_or(true),
            };
            if stale {
                tx.execute(
                    "UPDATE tracks SET play_count = play_count + 1,
                        listened_seconds = listened_seconds + ?1 WHERE video_id = ?2",
                    params![song.duration as f64, song.id],
                )?;
                counted += 1;
            }
        }
        tx.commit()?;
        Ok(counted)
    }

    pub fn record_play(&self, song: &Song, listened_delta_sec: f64) -> Result<()> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE tracks SET play_count = play_count + 1, last_played = ?1, listened_seconds = listened_seconds + ?2 WHERE video_id = ?3",
            params![now, listened_delta_sec.max(0.0), song.id],
        )?;
        Ok(())
    }

    pub fn record_skip(&self, song: &Song) -> Result<()> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE tracks SET skip_count = skip_count + 1 WHERE video_id = ?1",
            params![song.id],
        )?;
        Ok(())
    }

    pub fn set_downloaded(&self, song: &Song, local_path: Option<&str>) -> Result<()> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE tracks SET local_file = ?1 WHERE video_id = ?2",
            params![local_path, song.id],
        )?;
        Ok(())
    }

    pub fn get_track(&self, video_id: &str) -> Result<Option<TrackRecord>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT video_id, title, artist, thumbnail, duration, liked, liked_at, play_count, skip_count, last_played, disliked, listened_seconds, local_file FROM tracks WHERE video_id = ?1",
            params![video_id],
            map_track_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_tracks(&self) -> Result<Vec<TrackRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT video_id, title, artist, thumbnail, duration, liked, liked_at, play_count, skip_count, last_played, disliked, listened_seconds, local_file FROM tracks ORDER BY COALESCE(last_played, '') DESC, liked_at DESC",
        )?;
        let rows = stmt.query_map([], map_track_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Bounded recent history query avoiding full-table scans during AutoPlay & Home ranking.
    pub fn list_recent_played_songs(&self, limit: usize) -> Result<Vec<Song>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached(
            "SELECT video_id, title, artist, thumbnail, duration FROM tracks
             WHERE disliked = 0 AND (liked = 1 OR play_count > 0 OR last_played IS NOT NULL)
             ORDER BY COALESCE(last_played, liked_at, '') DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(Song {
                id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                thumbnail: r.get(3)?,
                duration: r.get::<_, i64>(4)?.max(0) as u32,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Targeted indexed query returning only disliked track IDs.
    pub fn list_disliked_ids(&self) -> Result<std::collections::HashSet<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached("SELECT video_id FROM tracks WHERE disliked = 1")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = std::collections::HashSet::new();
        for row in rows {
            out.insert(row?);
        }
        Ok(out)
    }

    /// Looks up songs by ID without loading the entire `tracks` table.
    pub fn get_songs_by_ids(&self, ids: &[String]) -> Result<Vec<Song>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached(
            "SELECT video_id, title, artist, thumbnail, duration FROM tracks WHERE video_id = ?1",
        )?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(song) = stmt
                .query_row(params![id], |r| {
                    Ok(Song {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                        thumbnail: r.get(3)?,
                        duration: r.get::<_, i64>(4)?.max(0) as u32,
                    })
                })
                .optional()?
            {
                out.push(song);
            }
        }
        Ok(out)
    }

    /// Runs `EXPLAIN QUERY PLAN` for verification tests (indexes active, no accidental full scans).
    #[cfg(any(test, debug_assertions))]
    pub fn explain_query_plan(&self, sql: &str) -> Result<Vec<String>> {
        let trimmed = sql.trim();
        let upper = trimmed.to_ascii_uppercase();
        if !upper.starts_with("SELECT ") || trimmed.contains(';') {
            return Err(CoreError::InvalidState(
                "explain_query_plan only accepts a single SELECT statement".into(),
            ));
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {trimmed}"))?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(3))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_liked(&self) -> Result<Vec<TrackRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT video_id, title, artist, thumbnail, duration, liked, liked_at, play_count, skip_count, last_played, disliked, listened_seconds, local_file FROM tracks WHERE liked = 1 ORDER BY COALESCE(liked_at, '') DESC",
        )?;
        let rows = stmt.query_map([], map_track_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_downloads(&self) -> Result<Vec<TrackRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT video_id, title, artist, thumbnail, duration, liked, liked_at, play_count, skip_count, last_played, disliked, listened_seconds, local_file FROM tracks WHERE local_file IS NOT NULL",
        )?;
        let rows = stmt.query_map([], map_track_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_playlist(&self, name: &str, songs: &[Song]) -> Result<PlaylistRecord> {
        for s in songs {
            self.upsert_song(s)?;
        }
        let mut seen = std::collections::HashSet::new();
        let track_ids: Vec<String> = songs
            .iter()
            .filter(|s| seen.insert(s.id.clone()))
            .map(|s| s.id.clone())
            .collect();
        let created_at = Utc::now().to_rfc3339();
        let ids_json = serde_json::to_string(&track_ids)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO playlists (name, created_at, track_ids_json) VALUES (?1, ?2, ?3)",
            params![name, created_at, ids_json],
        )?;
        let id = conn.last_insert_rowid();
        Ok(PlaylistRecord {
            id,
            name: name.to_string(),
            created_at,
            track_ids,
        })
    }

    pub fn rename_playlist(&self, id: i64, new_name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE playlists SET name = ?1 WHERE id = ?2",
            params![new_name, id],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_to_playlist(&self, playlist_id: i64, song: &Song) -> Result<()> {
        self.upsert_song(song)?;
        let conn = self.conn.lock().unwrap();
        let json: String = conn.query_row(
            "SELECT track_ids_json FROM playlists WHERE id = ?1",
            params![playlist_id],
            |r| r.get(0),
        )?;
        let mut ids: Vec<String> = serde_json::from_str(&json)?;
        if !ids.contains(&song.id) {
            ids.push(song.id.clone());
            let updated = serde_json::to_string(&ids)?;
            conn.execute(
                "UPDATE playlists SET track_ids_json = ?1 WHERE id = ?2",
                params![updated, playlist_id],
            )?;
        }
        Ok(())
    }

    pub fn set_playlist_tracks(&self, playlist_id: i64, track_ids: Vec<String>) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let updated = serde_json::to_string(&track_ids)?;
        conn.execute(
            "UPDATE playlists SET track_ids_json = ?1 WHERE id = ?2",
            params![updated, playlist_id],
        )?;
        Ok(())
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, video_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json: String = conn.query_row(
            "SELECT track_ids_json FROM playlists WHERE id = ?1",
            params![playlist_id],
            |r| r.get(0),
        )?;
        let mut ids: Vec<String> = serde_json::from_str(&json)?;
        ids.retain(|id| id != video_id);
        let updated = serde_json::to_string(&ids)?;
        conn.execute(
            "UPDATE playlists SET track_ids_json = ?1 WHERE id = ?2",
            params![updated, playlist_id],
        )?;
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<PlaylistRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, created_at, track_ids_json FROM playlists ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: i64 = r.get(0)?;
            let name: String = r.get(1)?;
            let created_at: String = r.get(2)?;
            let json: String = r.get(3)?;
            let track_ids: Vec<String> = serde_json::from_str(&json).unwrap_or_default();
            Ok(PlaylistRecord {
                id,
                name,
                created_at,
                track_ids,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn save_mixer_preset(&self, config: &MixerConfig) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json = serde_json::to_string(config)?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "
            INSERT INTO mixer_presets (name, config_json, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(name) DO UPDATE SET
                config_json = excluded.config_json,
                updated_at = excluded.updated_at
            ",
            params![config.preset_name, json, now],
        )?;
        Ok(())
    }

    pub fn list_mixer_presets(&self) -> Result<Vec<MixerConfig>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT config_json FROM mixer_presets ORDER BY name ASC")?;
        let rows = stmt.query_map([], |r| {
            let json: String = r.get(0)?;
            Ok(json)
        })?;
        let mut out = Vec::new();
        for row in rows {
            let json = row?;
            if let Ok(cfg) = serde_json::from_str::<MixerConfig>(&json) {
                out.push(cfg);
            }
        }
        Ok(out)
    }

    pub fn delete_mixer_preset(&self, name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM mixer_presets WHERE name = ?1", params![name])?;
        Ok(())
    }

    // --- Studio Presets & Normal Profile Snapshots ---

    pub fn list_studio_presets(&self) -> Result<Vec<StudioPreset>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT preset_json FROM studio_presets ORDER BY is_builtin DESC, updated_at ASC, name ASC",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let json = row?;
            if let Ok(preset) = serde_json::from_str::<StudioPreset>(&json) {
                out.push(preset);
            }
        }
        Ok(out)
    }

    pub fn get_studio_preset(&self, id: &str) -> Result<Option<StudioPreset>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row(
                "SELECT preset_json FROM studio_presets WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j)?)),
            None => Ok(None),
        }
    }

    pub fn save_studio_preset(&self, preset: &StudioPreset) -> Result<StudioPreset> {
        let existing_builtin: Option<i64> = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT is_builtin FROM studio_presets WHERE id = ?1",
                params![preset.id],
                |r| r.get(0),
            )
            .optional()?
        };
        if existing_builtin == Some(1) {
            return Err(CoreError::InvalidState(
                "Built-in Studio Presets cannot be overwritten; duplicate as a custom preset instead."
                    .into(),
            ));
        }

        let mut stored = preset.clone();
        stored.is_builtin = false;
        let trimmed_name = stored.name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::InvalidState(
                "Preset name cannot be empty.".into(),
            ));
        }
        stored.name = trimmed_name.to_string();
        if stored.id.trim().is_empty() {
            stored.id = format!(
                "custom-{}",
                Utc::now().timestamp_nanos_opt().unwrap_or_default()
            );
        }

        let json = serde_json::to_string(&stored)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "
            INSERT INTO studio_presets (id, name, is_builtin, preset_json, updated_at)
            VALUES (?1, ?2, 0, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                preset_json = excluded.preset_json,
                updated_at = excluded.updated_at
            ",
            params![stored.id, stored.name, json, now],
        )?;
        Ok(stored)
    }

    pub fn delete_studio_preset(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let is_builtin: Option<i64> = conn
            .query_row(
                "SELECT is_builtin FROM studio_presets WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if is_builtin == Some(1) {
            return Err(CoreError::InvalidState(
                "Built-in Studio Presets cannot be deleted.".into(),
            ));
        }
        conn.execute(
            "DELETE FROM studio_presets WHERE id = ?1 AND is_builtin = 0",
            params![id],
        )?;
        Ok(())
    }

    pub fn save_normal_profile(&self, profile: &SavedNormalProfile) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json = serde_json::to_string(profile)?;
        conn.execute(
            "
            INSERT INTO normal_profile (id, profile_json) VALUES (1, ?1)
            ON CONFLICT(id) DO UPDATE SET profile_json = excluded.profile_json
            ",
            params![json],
        )?;
        Ok(())
    }

    pub fn load_normal_profile(&self) -> Result<Option<SavedNormalProfile>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row(
                "SELECT profile_json FROM normal_profile WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j)?)),
            None => Ok(None),
        }
    }

    pub fn clear_normal_profile(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM normal_profile WHERE id = 1", [])?;
        Ok(())
    }

    pub fn save_auth_state(&self, state: &LocalAuthState) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json = serde_json::to_string(state)?;
        conn.execute(
            "
            INSERT INTO auth_state (id, state_json) VALUES (1, ?1)
            ON CONFLICT(id) DO UPDATE SET state_json = excluded.state_json
            ",
            params![json],
        )?;
        Ok(())
    }

    pub fn load_auth_state(&self) -> Result<LocalAuthState> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row("SELECT state_json FROM auth_state WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        match json {
            Some(j) => Ok(serde_json::from_str(&j)?),
            None => Ok(LocalAuthState::default()),
        }
    }

    pub fn clear_auth_state(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM auth_state WHERE id = 1", [])?;
        Ok(())
    }

    pub fn get_bool_setting(&self, key: &str, default: bool) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(default)
    }

    pub fn set_bool_setting(&self, key: &str, value: bool) -> Result<()> {
        self.set_setting(key, if value { "true" } else { "false" })
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn read_pragma_i64(&self, pragma_name: &str) -> Result<i64> {
        let allowed = match pragma_name {
            "cache_size" | "mmap_size" | "temp_store" => pragma_name,
            _ => return Err(CoreError::InvalidState("Unsupported pragma name".into())),
        };
        let conn = self.conn.lock().unwrap();
        let val: i64 = conn.query_row(&format!("PRAGMA {allowed}"), [], |r| r.get(0))?;
        Ok(val)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "
            INSERT INTO app_settings (key, value) VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            ",
            params![key, value],
        )?;
        Ok(())
    }

    /// Inserts an adaptive taste event, increments artist/track/genre weights,
    /// and prunes history to the latest `MAX_TASTE_EVENTS` (500) rows.
    pub fn record_taste_event(&self, event: &TasteEvent) -> Result<()> {
        self.write_events(std::slice::from_ref(event), false)
    }

    /// Seed at most once, even if an interactive like or another refresh won the race.
    pub(crate) fn seed_empty_taste(&self, events: &[TasteEvent]) -> Result<()> {
        self.write_events(events, true)
    }

    fn write_events(&self, events: &[TasteEvent], require_empty: bool) -> Result<()> {
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction()?;
        if require_empty
            && conn.query_row("SELECT EXISTS(SELECT 1 FROM taste_events)", [], |r| {
                r.get::<_, bool>(0)
            })?
        {
            return Ok(());
        }
        for event in events {
            conn.execute(
            "INSERT INTO taste_events (video_id, title, artist, genre_tag, signal, weight, created_at_epoch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                event.video_id,
                event.title,
                event.artist,
                event.genre_tag,
                event.signal.as_str(),
                event.weight,
                event.created_at_epoch,
            ],
        )?;
            conn.execute(
                "INSERT INTO taste_weights (entity_type, entity_key, score, updated_at_epoch)
             VALUES ('track', ?1, ?2, ?3)
             ON CONFLICT(entity_type, entity_key) DO UPDATE SET
               score = score + excluded.score,
               updated_at_epoch = excluded.updated_at_epoch",
                params![event.video_id, event.weight, event.created_at_epoch],
            )?;
            for artist in split_artists(&event.artist) {
                let key = artist.trim().to_lowercase();
                if key.len() >= 2 {
                    conn.execute(
                    "INSERT INTO taste_weights (entity_type, entity_key, score, updated_at_epoch)
                     VALUES ('artist', ?1, ?2, ?3)
                     ON CONFLICT(entity_type, entity_key) DO UPDATE SET
                       score = score + excluded.score,
                       updated_at_epoch = excluded.updated_at_epoch",
                    params![key, event.weight, event.created_at_epoch],
                )?;
                }
            }
            if let Some(ref g) = event.genre_tag {
                let key = g.trim().to_lowercase();
                if !key.is_empty() {
                    conn.execute(
                    "INSERT INTO taste_weights (entity_type, entity_key, score, updated_at_epoch)
                     VALUES ('genre', ?1, ?2, ?3)
                     ON CONFLICT(entity_type, entity_key) DO UPDATE SET
                       score = score + excluded.score,
                       updated_at_epoch = excluded.updated_at_epoch",
                    params![key, event.weight, event.created_at_epoch],
                )?;
                }
            }
        }
        conn.execute(
            "DELETE FROM taste_events WHERE id NOT IN (
                SELECT id FROM taste_events ORDER BY created_at_epoch DESC, id DESC LIMIT ?1
            )",
            params![MAX_TASTE_EVENTS as i64],
        )?;
        conn.execute(
            "DELETE FROM taste_weights WHERE rowid NOT IN (
                SELECT rowid FROM taste_weights ORDER BY ABS(score) DESC, updated_at_epoch DESC LIMIT ?1
            )",
            params![MAX_TASTE_WEIGHTS as i64],
        )?;
        conn.commit()?;
        Ok(())
    }

    /// Records a track-to-track co-occurrence transition (`prev -> next`), capped at
    /// `MAX_TASTE_TRANSITIONS` (1,000) rows.
    pub fn record_transition(
        &self,
        prev_video_id: &str,
        next_video_id: &str,
        now_epoch: i64,
    ) -> Result<()> {
        if prev_video_id.is_empty() || next_video_id.is_empty() || prev_video_id == next_video_id {
            return Ok(());
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO taste_transitions (prev_video_id, next_video_id, count, updated_at_epoch)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(prev_video_id, next_video_id) DO UPDATE SET
               count = count + 1,
               updated_at_epoch = excluded.updated_at_epoch",
            params![prev_video_id, next_video_id, now_epoch],
        )?;
        conn.execute(
            "DELETE FROM taste_transitions WHERE rowid NOT IN (
                SELECT rowid FROM taste_transitions ORDER BY updated_at_epoch DESC, count DESC LIMIT ?1
            )",
            params![MAX_TASTE_TRANSITIONS as i64],
        )?;
        Ok(())
    }

    pub fn list_transitions_from(&self, prev_video_id: &str, limit: usize) -> Vec<(String, u32)> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT next_video_id, count FROM taste_transitions
             WHERE prev_video_id = ?1
             ORDER BY count DESC, updated_at_epoch DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![prev_video_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
        }) else {
            return Vec::new();
        };
        rows.filter_map(|r| r.ok()).collect()
    }

    /// Clears ONLY behavioral taste data (`taste_events`, `taste_weights`, `taste_transitions`,
    /// `taste_profile`). Leaves YouTube Music auth, playlists, likes, and downloads untouched.
    pub fn reset_taste_profile(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "DELETE FROM taste_events;
             DELETE FROM taste_weights;
             DELETE FROM taste_transitions;
             DELETE FROM taste_profile;",
        )?;
        Ok(())
    }

    /// Removes only the cached remote/computed `taste_profile` row on sign-out so stale
    /// account metadata cannot linger while user library, playlists, and local history stay intact.
    pub fn clear_cached_taste_profile(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM taste_profile WHERE id = 1", [])?;
        Ok(())
    }

    /// Exports top `limit` artist/genre weights for optional non-secret cloud sync.
    pub fn export_compact_taste_weights(
        &self,
        limit: usize,
    ) -> std::collections::HashMap<String, f64> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT entity_type, entity_key, score FROM taste_weights
             WHERE entity_type IN ('artist', 'genre')
             ORDER BY ABS(score) DESC
             LIMIT ?1",
        ) else {
            return std::collections::HashMap::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
            ))
        }) else {
            return std::collections::HashMap::new();
        };
        rows.filter_map(|r| r.ok())
            .map(|(t, k, s)| (format!("{t}:{k}"), s))
            .collect()
    }

    pub fn list_taste_events(&self, limit: usize) -> Result<Vec<TasteEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT video_id, title, artist, genre_tag, signal, weight, created_at_epoch
             FROM taste_events
             ORDER BY created_at_epoch DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let sig_str: String = r.get(4)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    sig_str,
                    r.get::<_, f64>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?
            .filter_map(|r| r.ok())
            .filter_map(
                |(video_id, title, artist, genre_tag, sig_str, weight, created_at_epoch)| {
                    let signal = TasteSignalKind::from_db_str(&sig_str)?;
                    Some(TasteEvent {
                        video_id,
                        title,
                        artist,
                        genre_tag,
                        signal,
                        weight,
                        created_at_epoch,
                    })
                },
            )
            .collect();
        Ok(rows)
    }

    /// Returns true if `video_id` already has a positive listen/replay event within `hours`.
    pub fn has_positive_event_within(&self, video_id: &str, hours: i64, now_epoch: i64) -> bool {
        let cutoff = now_epoch - hours * 3600;
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT 1 FROM taste_events
             WHERE video_id = ?1 AND weight > 0 AND created_at_epoch >= ?2
             LIMIT 1",
            params![video_id, cutoff],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    }

    // --- Taste Profile & Recommendation Exclusions ---

    pub fn save_taste_profile(&self, profile: &TasteProfile) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json = serde_json::to_string(profile)?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "
            INSERT INTO taste_profile (id, profile_json, updated_at) VALUES (1, ?1, ?2)
            ON CONFLICT(id) DO UPDATE SET
                profile_json = excluded.profile_json,
                updated_at = excluded.updated_at
            ",
            params![json, now],
        )?;
        Ok(())
    }

    pub fn load_taste_profile(&self) -> Result<Option<TasteProfile>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row(
                "SELECT profile_json FROM taste_profile WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j)?)),
            None => Ok(None),
        }
    }

    pub fn exclude_artist(&self, artist_name: &str) -> Result<()> {
        let trimmed = artist_name.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock().unwrap();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "
            INSERT INTO excluded_artists (artist_lower, display_name, created_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(artist_lower) DO UPDATE SET display_name = excluded.display_name
            ",
            params![trimmed.to_lowercase(), trimmed, now],
        )?;
        Ok(())
    }

    pub fn unexclude_artist(&self, artist_name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM excluded_artists WHERE artist_lower = ?1",
            params![artist_name.trim().to_lowercase()],
        )?;
        Ok(())
    }

    pub fn list_excluded_artists(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT display_name FROM excluded_artists ORDER BY display_name ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // --- Offline Downloads Metadata Table ---

    pub fn upsert_download(&self, rec: &DownloadRecord) -> Result<()> {
        self.upsert_song(&rec.song)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "
            INSERT INTO downloads (video_id, title, artist, thumbnail, duration, local_path, byte_size, codec, bitrate_kbps, downloaded_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(video_id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                thumbnail = COALESCE(excluded.thumbnail, downloads.thumbnail),
                duration = CASE WHEN excluded.duration > 0 THEN excluded.duration ELSE downloads.duration END,
                local_path = excluded.local_path,
                byte_size = excluded.byte_size,
                codec = excluded.codec,
                bitrate_kbps = excluded.bitrate_kbps,
                downloaded_at = excluded.downloaded_at
            ",
            params![
                rec.song.id,
                rec.song.title,
                rec.song.artist,
                rec.song.thumbnail,
                rec.song.duration,
                rec.local_path,
                rec.byte_size as i64,
                rec.codec,
                rec.bitrate_kbps.map(|b| b as i64),
                rec.downloaded_at,
            ],
        )?;
        conn.execute(
            "UPDATE tracks SET local_file = ?1 WHERE video_id = ?2",
            params![rec.local_path, rec.song.id],
        )?;
        Ok(())
    }

    pub fn remove_download_record(&self, video_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let existing_path: Option<String> = conn
            .query_row(
                "SELECT local_path FROM downloads WHERE video_id = ?1",
                params![video_id],
                |r| r.get(0),
            )
            .optional()?;
        let track_path: Option<String> = conn
            .query_row(
                "SELECT local_file FROM tracks WHERE video_id = ?1",
                params![video_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        conn.execute(
            "DELETE FROM downloads WHERE video_id = ?1",
            params![video_id],
        )?;
        conn.execute(
            "UPDATE tracks SET local_file = NULL WHERE video_id = ?1",
            params![video_id],
        )?;
        Ok(existing_path.or(track_path))
    }

    pub fn get_download_record(&self, video_id: &str) -> Result<Option<DownloadRecord>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT video_id, title, artist, thumbnail, duration, local_path, byte_size, codec, bitrate_kbps, downloaded_at FROM downloads WHERE video_id = ?1",
            params![video_id],
            map_download_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_download_records(&self) -> Result<Vec<DownloadRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT video_id, title, artist, thumbnail, duration, local_path, byte_size, codec, bitrate_kbps, downloaded_at FROM downloads ORDER BY downloaded_at DESC",
        )?;
        let rows = stmt.query_map([], map_download_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Exports library, playlists, listening stats, and mixer presets to a portable JSON backup.
    pub fn export_backup(&self) -> Result<LibraryBackupFile> {
        let tracks = self
            .list_tracks()?
            .into_iter()
            .map(|t| BackupTrackRecord {
                song: t.song,
                liked: t.liked,
                liked_at: t.liked_at,
                play_count: t.play_count,
                skip_count: t.skip_count,
                last_played: t.last_played,
                disliked: t.disliked,
                listened_seconds: t.listened_seconds,
                downloaded: t.downloaded,
            })
            .collect();

        let playlists = self
            .list_playlists()?
            .into_iter()
            .map(|p| BackupPlaylistRecord {
                name: p.name,
                created_at: p.created_at,
                track_ids: p.track_ids,
            })
            .collect();

        let mixer_presets = self.list_mixer_presets()?;
        let studio_presets = self
            .list_studio_presets()?
            .into_iter()
            .filter(|p| !p.is_builtin)
            .collect();

        Ok(LibraryBackupFile {
            version: 1,
            exported: Utc::now().to_rfc3339(),
            tracks,
            playlists,
            mixer_presets,
            studio_presets,
        })
    }

    pub fn export_backup_json(&self) -> Result<String> {
        let backup = self.export_backup()?;
        Ok(serde_json::to_string_pretty(&backup)?)
    }

    /// Non-destructively merges a JSON backup into SQLite:
    /// keeps higher play/skip/listened counts, preserves likes/dislikes from either side,
    /// and merges same-name playlists without duplicate track IDs.
    pub fn import_backup_json(&self, json_str: &str) -> Result<ImportSummary> {
        const MAX_BACKUP_BYTES: usize = 5 * 1024 * 1024;
        const MAX_BACKUP_TRACKS: usize = 5_000;
        const MAX_BACKUP_PLAYLISTS: usize = 200;
        const MAX_BACKUP_PRESETS: usize = 100;
        if json_str.len() > MAX_BACKUP_BYTES {
            return Err(CoreError::InvalidState(
                "Backup JSON exceeds 5 MiB safety limit.".into(),
            ));
        }
        let backup: LibraryBackupFile = serde_json::from_str(json_str)?;
        let mut summary = ImportSummary {
            songs_imported: 0,
            playlists_imported: 0,
            presets_imported: 0,
            tracks_to_download: Vec::new(),
        };

        for rec in backup.tracks.iter().take(MAX_BACKUP_TRACKS) {
            if crate::cache::lru::sanitize_video_id(&rec.song.id).is_err() {
                continue;
            }
            let existing = self.get_track(&rec.song.id)?;
            self.upsert_song(&rec.song)?;

            let (
                new_liked,
                new_liked_at,
                new_plays,
                new_skips,
                new_last,
                new_disliked,
                new_listened,
                has_local,
            ) = match existing {
                Some(ex) => {
                    let liked = ex.liked || rec.liked;
                    let liked_at = if ex.liked {
                        ex.liked_at
                    } else if rec.liked {
                        rec.liked_at
                            .clone()
                            .or_else(|| Some(Utc::now().to_rfc3339()))
                    } else {
                        None
                    };
                    let last_played = match (ex.last_played, rec.last_played.clone()) {
                        (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
                        (Some(a), None) => Some(a),
                        (None, Some(b)) => Some(b),
                        (None, None) => None,
                    };
                    (
                        liked,
                        liked_at,
                        ex.play_count.max(rec.play_count),
                        ex.skip_count.max(rec.skip_count),
                        last_played,
                        ex.disliked || rec.disliked,
                        ex.listened_seconds.max(rec.listened_seconds),
                        ex.local_path.is_some(),
                    )
                }
                None => (
                    rec.liked,
                    if rec.liked {
                        rec.liked_at
                            .clone()
                            .or_else(|| Some(Utc::now().to_rfc3339()))
                    } else {
                        None
                    },
                    rec.play_count,
                    rec.skip_count,
                    rec.last_played.clone(),
                    rec.disliked,
                    rec.listened_seconds,
                    false,
                ),
            };

            {
                let conn = self.conn.lock().unwrap();
                conn.execute(
                    "UPDATE tracks SET liked = ?1, liked_at = ?2, play_count = ?3, skip_count = ?4, last_played = ?5, disliked = ?6, listened_seconds = ?7 WHERE video_id = ?8",
                    params![
                        new_liked as i64,
                        new_liked_at,
                        new_plays,
                        new_skips,
                        new_last,
                        new_disliked as i64,
                        new_listened,
                        rec.song.id
                    ],
                )?;
            }

            if rec.downloaded && !has_local {
                summary.tracks_to_download.push(rec.song.clone());
            }
            summary.songs_imported += 1;
        }

        let existing_playlists = self.list_playlists()?;
        for pl in backup.playlists.iter().take(MAX_BACKUP_PLAYLISTS) {
            if let Some(found) = existing_playlists.iter().find(|p| p.name == pl.name) {
                let mut merged = found.track_ids.clone();
                for tid in &pl.track_ids {
                    if !merged.contains(tid) {
                        merged.push(tid.clone());
                    }
                }
                self.set_playlist_tracks(found.id, merged)?;
            } else {
                let conn = self.conn.lock().unwrap();
                let ids_json = serde_json::to_string(&pl.track_ids)?;
                conn.execute(
                    "INSERT INTO playlists (name, created_at, track_ids_json) VALUES (?1, ?2, ?3)",
                    params![pl.name, pl.created_at, ids_json],
                )?;
            }
            summary.playlists_imported += 1;
        }

        for preset in backup.mixer_presets.iter().take(MAX_BACKUP_PRESETS) {
            let clean = crate::settings_schema::sanitize_mixer_config(preset);
            self.save_mixer_preset(&clean)?;
            summary.presets_imported += 1;
        }
        for sp in backup.studio_presets.iter().take(MAX_BACKUP_PRESETS) {
            if !sp.is_builtin {
                let clean_eng = crate::settings_schema::sanitize_engineer_params(
                    &crate::models::EngineerParams {
                        eq_bands: sp.eq_bands,
                        eq_q: sp.eq_q,
                        preamp_db: sp.preamp_db,
                        gain_db: sp.gain_db,
                        stereo_width: sp.stereo_width,
                        balance: sp.balance,
                        bass_shelf_db: sp.bass_shelf_db,
                        vocal_presence_db: sp.vocal_presence_db,
                        vocal_hpf_hz: sp.vocal_hpf_hz,
                        spatial_air_db: sp.spatial_air_db,
                        tape_drive: sp.tape_drive,
                        comp_threshold_db: sp.comp_threshold_db,
                        comp_ratio: sp.comp_ratio,
                        comp_attack_ms: sp.comp_attack_ms,
                        comp_release_ms: sp.comp_release_ms,
                        limiter_ceiling_db: sp.limiter_ceiling_db,
                        crossfade_sec: sp.crossfade_sec,
                        bass_swap_hz: sp.bass_swap_hz,
                        automix_enabled: sp.automix_enabled,
                        mode: sp.mode,
                    },
                );
                let mut clean_sp = sp.clone();
                clean_sp.eq_bands = clean_eng.eq_bands;
                clean_sp.eq_q = clean_eng.eq_q;
                clean_sp.preamp_db = clean_eng.preamp_db;
                clean_sp.gain_db = clean_eng.gain_db;
                clean_sp.stereo_width = clean_eng.stereo_width;
                clean_sp.balance = clean_eng.balance;
                clean_sp.bass_shelf_db = clean_eng.bass_shelf_db;
                clean_sp.vocal_presence_db = clean_eng.vocal_presence_db;
                clean_sp.vocal_hpf_hz = clean_eng.vocal_hpf_hz;
                clean_sp.spatial_air_db = clean_eng.spatial_air_db;
                clean_sp.tape_drive = clean_eng.tape_drive;
                clean_sp.comp_threshold_db = clean_eng.comp_threshold_db;
                clean_sp.comp_ratio = clean_eng.comp_ratio;
                clean_sp.comp_attack_ms = clean_eng.comp_attack_ms;
                clean_sp.comp_release_ms = clean_eng.comp_release_ms;
                clean_sp.limiter_ceiling_db = clean_eng.limiter_ceiling_db;
                clean_sp.crossfade_sec = clean_eng.crossfade_sec;
                clean_sp.bass_swap_hz = clean_eng.bass_swap_hz;
                if self.save_studio_preset(&clean_sp).is_ok() {
                    summary.presets_imported += 1;
                }
            }
        }

        Ok(summary)
    }
}

fn map_track_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TrackRecord> {
    let local_file: Option<String> = r.get(12)?;
    Ok(TrackRecord {
        song: Song {
            id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            thumbnail: r.get(3)?,
            duration: r.get::<_, u32>(4)?,
        },
        liked: r.get::<_, i64>(5)? != 0,
        liked_at: r.get(6)?,
        play_count: r.get::<_, u32>(7)?,
        skip_count: r.get::<_, u32>(8)?,
        last_played: r.get(9)?,
        disliked: r.get::<_, i64>(10)? != 0,
        listened_seconds: r.get(11)?,
        downloaded: local_file.is_some(),
        local_path: local_file,
    })
}

fn map_download_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    let byte_size: i64 = r.get(6)?;
    let bitrate_kbps: Option<i64> = r.get(8)?;
    Ok(DownloadRecord {
        song: Song {
            id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            thumbnail: r.get(3)?,
            duration: r.get::<_, u32>(4)?,
        },
        local_path: r.get(5)?,
        byte_size: byte_size.max(0) as u64,
        codec: r.get(7)?,
        bitrate_kbps: bitrate_kbps.map(|b| b.max(0) as u32),
        downloaded_at: r.get(9)?,
    })
}

pub fn default_builtin_presets() -> Vec<MixerConfig> {
    let flat = MixerConfig::default();

    let mut warm_analog = MixerConfig {
        preset_name: "Warm Industrial Analog".into(),
        preamp_db: -1.5,
        ..Default::default()
    };
    warm_analog.bands[1].gain_db = 2.5;
    warm_analog.bands[2].gain_db = 1.8;
    warm_analog.bands[6].gain_db = -0.8;
    warm_analog.bands[8].gain_db = -1.5;
    warm_analog.bands[9].gain_db = -2.2;

    let mut vocal_studio = MixerConfig {
        preset_name: "Vocal Studio".into(),
        audio_mode: AudioMode::VocalFocus,
        ..Default::default()
    };
    vocal_studio.bands[5].gain_db = 2.0;
    vocal_studio.bands[6].gain_db = 3.5;
    vocal_studio.bands[7].gain_db = 3.0;

    let mut deep_sub = MixerConfig {
        preset_name: "Deep Sub Punch".into(),
        audio_mode: AudioMode::BassMode,
        preamp_db: -3.0,
        ..Default::default()
    };
    deep_sub.bands[0].gain_db = 5.5;
    deep_sub.bands[1].gain_db = 4.5;
    deep_sub.bands[2].gain_db = 2.0;

    let mut night = MixerConfig {
        preset_name: "Late Night Velvet".into(),
        audio_mode: AudioMode::NightMode,
        ..Default::default()
    };
    night.bands[0] = EqBandConfig {
        freq_hz: 31.0,
        q: 0.707,
        gain_db: -2.0,
        filter_type: EqBandFilterType::LowShelf,
        enabled: true,
    };

    vec![flat, warm_analog, vocal_studio, deep_sub, night]
}

/// Seeds the 6 built-in Studio Presets accessible from the Mixer drawer and Sound Engineer Mode.
pub fn default_studio_presets() -> Vec<StudioPreset> {
    vec![
        StudioPreset {
            id: "warm-analog-master".into(),
            name: "Warm Analog Master".into(),
            description: "Gentle low-mid warmth, subtle high-end roll-off, and soft tape-like saturation.".into(),
            is_builtin: true,
            eq_bands: [0.5, 1.0, 1.6, 1.8, 0.5, 0.0, -0.4, -0.6, -1.2, -2.0],
            eq_q: [0.7, 0.9, 1.0, 0.9, 1.0, 1.0, 1.0, 1.0, 0.8, 0.7],
            preamp_db: -1.2,
            gain_db: 0.0,
            stereo_width: 1.0,
            balance: 0.0,
            bass_shelf_db: 1.5,
            vocal_presence_db: 0.4,
            vocal_hpf_hz: 0.0,
            spatial_air_db: -0.8,
            tape_drive: 0.25,
            comp_threshold_db: -18.0,
            comp_ratio: 1.6,
            comp_attack_ms: 15.0,
            comp_release_ms: 150.0,
            limiter_ceiling_db: -0.6,
            crossfade_sec: 8.0,
            bass_swap_hz: 200.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
        StudioPreset {
            id: "deep-bass-studio".into(),
            name: "Deep Bass Studio".into(),
            description: "Tight 60-110 Hz boost with clean sub-crossover and transparent ceiling limiter.".into(),
            is_builtin: true,
            eq_bands: [2.5, 4.5, 2.0, -0.5, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0],
            eq_q: [0.7, 1.1, 1.2, 1.4, 1.0, 1.0, 1.0, 1.0, 1.0, 0.7],
            preamp_db: -3.5,
            gain_db: 0.0,
            stereo_width: 1.05,
            balance: 0.0,
            bass_shelf_db: 4.0,
            vocal_presence_db: 0.5,
            vocal_hpf_hz: 28.0,
            spatial_air_db: 0.0,
            tape_drive: 0.08,
            comp_threshold_db: -14.0,
            comp_ratio: 2.0,
            comp_attack_ms: 12.0,
            comp_release_ms: 110.0,
            limiter_ceiling_db: -0.5,
            crossfade_sec: 8.0,
            bass_swap_hz: 120.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
        StudioPreset {
            id: "vocal-clarity".into(),
            name: "Vocal Clarity".into(),
            description: "Mid/Side side attenuation, 1.5-4 kHz presence lift, and low-end rumble high-pass.".into(),
            is_builtin: true,
            eq_bands: [-3.0, -1.5, -0.5, -0.5, 0.5, 1.5, 3.2, 2.5, 0.8, 0.0],
            eq_q: [0.7, 1.0, 1.0, 1.2, 1.0, 1.1, 0.8, 0.9, 1.0, 0.7],
            preamp_db: -1.5,
            gain_db: 0.0,
            stereo_width: 0.65,
            balance: 0.0,
            bass_shelf_db: -1.0,
            vocal_presence_db: 3.5,
            vocal_hpf_hz: 90.0,
            spatial_air_db: 0.6,
            tape_drive: 0.0,
            comp_threshold_db: -19.0,
            comp_ratio: 2.2,
            comp_attack_ms: 8.0,
            comp_release_ms: 120.0,
            limiter_ceiling_db: -0.8,
            crossfade_sec: 6.0,
            bass_swap_hz: 220.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
        StudioPreset {
            id: "cinematic-wide".into(),
            name: "Cinematic Wide".into(),
            description: "Wide stereo field, gentle allpass decorrelation, and airy 10 kHz+ shelf.".into(),
            is_builtin: true,
            eq_bands: [1.0, 1.5, 0.5, -0.5, 0.0, 0.0, 0.8, 1.0, 1.6, 2.2],
            eq_q: [0.7, 1.0, 1.0, 1.2, 1.0, 1.0, 1.0, 1.0, 0.8, 0.7],
            preamp_db: -1.8,
            gain_db: 0.0,
            stereo_width: 1.48,
            balance: 0.0,
            bass_shelf_db: 1.0,
            vocal_presence_db: 0.0,
            vocal_hpf_hz: 0.0,
            spatial_air_db: 2.4,
            tape_drive: 0.0,
            comp_threshold_db: -16.0,
            comp_ratio: 1.5,
            comp_attack_ms: 18.0,
            comp_release_ms: 180.0,
            limiter_ceiling_db: -0.8,
            crossfade_sec: 10.0,
            bass_swap_hz: 190.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
        StudioPreset {
            id: "night-listening".into(),
            name: "Night Listening".into(),
            description: "Smooth stereo-linked compression, tamed dynamics, and reduced sub energy.".into(),
            is_builtin: true,
            eq_bands: [-3.5, -2.0, -0.5, 0.0, 0.5, 0.5, 0.8, 0.0, -1.0, -1.5],
            eq_q: [0.7, 0.9, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.7],
            preamp_db: 0.0,
            gain_db: 3.5,
            stereo_width: 0.92,
            balance: 0.0,
            bass_shelf_db: -1.5,
            vocal_presence_db: 1.0,
            vocal_hpf_hz: 55.0,
            spatial_air_db: -0.5,
            tape_drive: 0.05,
            comp_threshold_db: -24.0,
            comp_ratio: 4.0,
            comp_attack_ms: 5.0,
            comp_release_ms: 140.0,
            limiter_ceiling_db: -1.0,
            crossfade_sec: 8.0,
            bass_swap_hz: 200.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
        StudioPreset {
            id: "custom-dj-mix".into(),
            name: "Custom DJ Mix".into(),
            description: "Flat punchy EQ, AutoMix enabled, and tighter LR4 bass-swap crossover for deck blending.".into(),
            is_builtin: true,
            eq_bands: [0.5, 1.2, 0.5, -0.5, 0.0, 0.0, 0.5, 0.8, 0.8, 0.5],
            eq_q: [0.7, 1.0, 1.0, 1.3, 1.0, 1.0, 1.0, 1.0, 1.0, 0.7],
            preamp_db: -1.0,
            gain_db: 0.0,
            stereo_width: 1.08,
            balance: 0.0,
            bass_shelf_db: 0.8,
            vocal_presence_db: 0.5,
            vocal_hpf_hz: 32.0,
            spatial_air_db: 0.6,
            tape_drive: 0.05,
            comp_threshold_db: -12.0,
            comp_ratio: 1.8,
            comp_attack_ms: 8.0,
            comp_release_ms: 90.0,
            limiter_ceiling_db: -0.3,
            crossfade_sec: 8.0,
            bass_swap_hz: 180.0,
            automix_enabled: true,
            mode: AudioMode::Engineer,
        },
    ]
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn backup_import_enforces_size_cap_validates_ids_and_clamps_presets() {
        let db = LibraryDb::open_in_memory().unwrap();
        let huge = format!("\"{}\"", "x".repeat(5 * 1024 * 1024 + 10));
        assert!(db.import_backup_json(&huge).is_err());

        let mut bad_mixer = MixerConfig {
            preset_name: "Crafted".into(),
            gain_db: 999.0,
            ..Default::default()
        };
        bad_mixer.bands[0].gain_db = -999.0;
        let payload = serde_json::json!({
            "version": 1,
            "exported": "2026-12-27T00:00:00Z",
            "tracks": [
                {
                    "song": { "id": "../../etc/passwd", "title": "Bad", "artist": "X", "thumbnail": null, "duration": 100 },
                    "liked": true, "likedAt": null, "playCount": 1, "skipCount": 0, "lastPlayed": null, "disliked": false, "listenedSeconds": 10.0, "downloaded": false
                },
                {
                    "song": { "id": "validId1234", "title": "Good", "artist": "Y", "thumbnail": null, "duration": 180 },
                    "liked": true, "likedAt": null, "playCount": 2, "skipCount": 0, "lastPlayed": null, "disliked": false, "listenedSeconds": 50.0, "downloaded": false
                }
            ],
            "playlists": [],
            "mixerPresets": [bad_mixer],
            "studioPresets": []
        });
        let summary = db.import_backup_json(&payload.to_string()).unwrap();
        assert_eq!(summary.songs_imported, 1);
        assert!(db.get_track("../../etc/passwd").unwrap().is_none());
        assert!(db.get_track("validId1234").unwrap().is_some());
        let saved = db
            .list_mixer_presets()
            .unwrap()
            .into_iter()
            .find(|m| m.preset_name == "Crafted")
            .unwrap();
        assert_eq!(saved.gain_db, 12.0);
        assert_eq!(saved.bands[0].gain_db, -12.0);
    }

    #[cfg(unix)]
    #[test]
    fn sqlite_database_file_uses_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let td = tempfile::tempdir().unwrap();
        let db_path = td.path().join("sanjevibe.sqlite");
        let _db = LibraryDb::open(&db_path).unwrap();
        let mode = std::fs::metadata(&db_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_backup_roundtrip_and_non_destructive_merge() {
        let db1 = LibraryDb::open_in_memory().expect("open db1");
        let s1 = Song {
            id: "trackA".into(),
            title: "Copper Coil".into(),
            artist: "Machine".into(),
            thumbnail: None,
            duration: 210,
        };
        let s2 = Song {
            id: "trackB".into(),
            title: "Foundry".into(),
            artist: "Forge".into(),
            thumbnail: None,
            duration: 185,
        };
        db1.toggle_like(&s1).unwrap();
        db1.record_play(&s1, 140.0).unwrap();
        db1.record_play(&s1, 180.0).unwrap();
        db1.set_disliked(&s2, true).unwrap();
        db1.set_downloaded(&s1, Some("/cache/trackA.m4a")).unwrap();
        db1.create_playlist("Night Shift", std::slice::from_ref(&s1))
            .unwrap();

        let mut custom = MixerConfig {
            preset_name: "My Studio EQ".into(),
            preamp_db: -2.0,
            ..Default::default()
        };
        custom.bands[2].gain_db = 4.5;
        db1.save_mixer_preset(&custom).unwrap();

        let json = db1.export_backup_json().expect("export json");

        // Import into a second database that already has partial state
        let db2 = LibraryDb::open_in_memory().expect("open db2");
        db2.record_play(&s1, 50.0).unwrap();
        db2.create_playlist("Night Shift", std::slice::from_ref(&s2))
            .unwrap();

        let summary = db2.import_backup_json(&json).expect("import json");
        assert_eq!(summary.songs_imported, 2);
        assert_eq!(summary.playlists_imported, 1);
        assert_eq!(summary.tracks_to_download.len(), 1);
        assert_eq!(summary.tracks_to_download[0].id, "trackA");

        let merged_s1 = db2.get_track("trackA").unwrap().unwrap();
        assert!(merged_s1.liked);
        assert_eq!(merged_s1.play_count, 2); // kept max(1, 2)
        assert!((merged_s1.listened_seconds - 320.0).abs() < 1e-6);

        let merged_s2 = db2.get_track("trackB").unwrap().unwrap();
        assert!(merged_s2.disliked);

        let playlists = db2.list_playlists().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].track_ids, vec!["trackB", "trackA"]);

        let presets = db2.list_mixer_presets().unwrap();
        assert!(presets
            .iter()
            .any(|p| p.preset_name == "My Studio EQ" && (p.bands[2].gain_db - 4.5).abs() < 1e-6));
    }

    #[test]
    fn seeds_six_builtin_studio_presets_and_crud_custom() {
        let db = LibraryDb::open_in_memory().expect("open db");
        let seeded = db.list_studio_presets().expect("list studio presets");
        let builtins: Vec<&StudioPreset> = seeded.iter().filter(|p| p.is_builtin).collect();
        assert_eq!(builtins.len(), 6);

        let expected_names = [
            "Warm Analog Master",
            "Deep Bass Studio",
            "Vocal Clarity",
            "Cinematic Wide",
            "Night Listening",
            "Custom DJ Mix",
        ];
        for name in expected_names {
            assert!(
                builtins.iter().any(|p| p.name == name),
                "missing built-in preset: {name}"
            );
        }

        // Re-seeding is idempotent
        db.seed_studio_presets().unwrap();
        assert_eq!(db.list_studio_presets().unwrap().len(), 6);

        // Built-ins cannot be overwritten or deleted
        let mut warm: StudioPreset = (*builtins
            .iter()
            .find(|p| p.id == "warm-analog-master")
            .unwrap())
        .clone();
        warm.name = "Hacked".into();
        assert!(db.save_studio_preset(&warm).is_err());
        assert!(db.delete_studio_preset("warm-analog-master").is_err());

        // Custom preset save, rename, duplicate, delete
        let mut custom = warm.clone();
        custom.id = "custom-dup-1".into();
        custom.name = "My Warm Copy".into();
        custom.is_builtin = false;
        let saved = db.save_studio_preset(&custom).unwrap();
        assert!(!saved.is_builtin);
        assert_eq!(db.list_studio_presets().unwrap().len(), 7);

        let mut renamed = saved.clone();
        renamed.name = "Studio Late Night".into();
        db.save_studio_preset(&renamed).unwrap();
        assert_eq!(
            db.get_studio_preset("custom-dup-1").unwrap().unwrap().name,
            "Studio Late Night"
        );

        db.delete_studio_preset("custom-dup-1").unwrap();
        assert_eq!(db.list_studio_presets().unwrap().len(), 6);
    }

    fn song(id: &str, title: &str, artist: &str, duration: u32) -> Song {
        Song {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            thumbnail: None,
            duration,
        }
    }

    #[test]
    fn remote_liked_songs_persist_into_library_and_stay_idempotent() {
        let db = LibraryDb::open_in_memory().expect("open db");
        let liked = song("ytLiked1", "Neon Skyline", "Aurora", 240);
        let second = song("ytLiked2", "Glass Hour", "Vela", 199);

        // First authenticated sync surfaces the remote favorite in the local Library.
        assert_eq!(
            db.mark_remote_liked(std::slice::from_ref(&liked)).unwrap(),
            1
        );
        let rec = db.get_track("ytLiked1").unwrap().expect("row");
        assert!(rec.liked);
        let original_liked_at = rec.liked_at.clone();
        assert!(original_liked_at.is_some());

        // Re-sync: no double count, original liked_at preserved (stable Favorites ordering).
        assert_eq!(
            db.mark_remote_liked(&[liked.clone(), second.clone()])
                .unwrap(),
            1
        );
        let rec = db.get_track("ytLiked1").unwrap().expect("row");
        assert_eq!(rec.liked_at, original_liked_at);
        assert!(db
            .list_liked()
            .unwrap()
            .iter()
            .any(|t| t.song.id == "ytLiked2"));

        // A locally unliked track must not be resurrected by an empty remote response.
        db.toggle_like(&liked).unwrap();
        assert_eq!(db.mark_remote_liked(&[]).unwrap(), 0);
        assert!(!db.get_track("ytLiked1").unwrap().expect("row").liked);
    }

    #[test]
    fn remote_history_persists_recently_played_without_inflating_play_counts() {
        let db = LibraryDb::open_in_memory().expect("open db");
        // Newest-first, as YouTube returns listening history.
        let history = [
            song("histNew", "Second", "Y", 120),
            song("histOld", "First", "X", 100),
        ];

        assert_eq!(db.record_remote_history(&history, 6).unwrap(), 2);
        let recent = db.list_tracks().unwrap();
        assert_eq!(recent.len(), 2);
        // The newest history entry wins the freshest last_played.
        assert_eq!(recent[0].song.id, "histNew");
        assert!(recent[0].last_played.is_some());
        assert_eq!(recent[0].play_count, 1);
        assert_eq!(recent[1].play_count, 1);

        // An immediate re-sync inside the dedupe window must not inflate play counts.
        assert_eq!(db.record_remote_history(&history, 6).unwrap(), 0);
        assert_eq!(db.get_track("histNew").unwrap().expect("row").play_count, 1);
        assert_eq!(db.get_track("histOld").unwrap().expect("row").play_count, 1);
    }

    #[test]
    fn concurrent_seed_cannot_duplicate_feedback_or_overwrite_local_events() {
        let db = LibraryDb::open_in_memory().unwrap();
        let event = TasteEvent::new(
            &song("one", "First", "Artist A", 180),
            TasteSignalKind::Like,
            None,
            100,
        );
        db.record_taste_event(&event).unwrap();
        db.seed_empty_taste(&[event]).unwrap();
        assert_eq!(db.list_taste_events(10).unwrap().len(), 1);
    }

    #[test]
    fn interrupted_seed_rolls_back_tracks_and_weights() {
        let db = LibraryDb::open_in_memory().unwrap();
        db.conn.lock().unwrap().execute_batch("CREATE TRIGGER reject_second BEFORE INSERT ON taste_events WHEN NEW.video_id='two' BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        let events = ["one", "two"].map(|id| {
            TasteEvent::new(
                &song(id, "Test", "Artist A", 180),
                TasteSignalKind::Like,
                None,
                100,
            )
        });
        assert!(db.seed_empty_taste(&events).is_err());
        assert!(db.list_taste_events(10).unwrap().is_empty());
        assert_eq!(
            db.conn
                .lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM taste_weights", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn taste_events_persist_update_weights_and_cap_retention() {
        let db = LibraryDb::open_in_memory().expect("open db");
        let s = song("trk1", "Airplane", "Artist Z", 190);
        let now = 1_760_000_000i64;
        db.record_taste_event(&TasteEvent::new(&s, TasteSignalKind::Like, None, now))
            .unwrap();
        db.record_taste_event(&TasteEvent::new(
            &s,
            TasteSignalKind::QueueAdd,
            None,
            now + 1,
        ))
        .unwrap();

        let events = db.list_taste_events(10).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].signal, TasteSignalKind::QueueAdd);
        assert_eq!(events[1].signal, TasteSignalKind::Like);

        assert!(db.has_positive_event_within("trk1", 24, now + 60));
        assert!(!db.has_positive_event_within("other", 24, now + 60));

        // Verify bounded retention at MAX_TASTE_EVENTS (500)
        for i in 0..(MAX_TASTE_EVENTS + 15) {
            let extra = song(&format!("e{i}"), "Song", "Artist", 180);
            db.record_taste_event(&TasteEvent::new(
                &extra,
                TasteSignalKind::CompleteHigh,
                None,
                now + 10 + i as i64,
            ))
            .unwrap();
        }
        let all = db.list_taste_events(MAX_TASTE_EVENTS + 50).unwrap();
        assert_eq!(all.len(), MAX_TASTE_EVENTS);
    }
}
