use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use sha1::{Digest, Sha1};

use crate::config::DEFAULT_PREFIX;

pub const URL_TTL_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct MemoryNote {
    pub note: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct UserMemory {
    pub username: String,
    pub notes: Vec<MemoryNote>,
}

#[derive(Debug, Clone)]
pub struct CachedSong {
    pub video_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: i64,
    pub thumbnail: Option<String>,
    pub audio_url: Option<String>,
    pub audio_url_expiry: i64,
    pub spotify_id: Option<String>,
    pub cached_at: i64,
    pub play_count: i64,
    pub last_played: Option<i64>,
}

impl CachedSong {
    pub fn is_url_fresh(&self) -> bool {
        self.audio_url.as_deref().is_some_and(|u| !u.is_empty())
            && now_ms() < self.audio_url_expiry
    }
}

#[derive(Debug, Clone)]
pub struct SpotifyYoutubeMatch {
    pub spotify_id: String,
    pub youtube_id: String,
    pub youtube_title: Option<String>,
    pub youtube_artist: Option<String>,
    pub score: i64,
}

#[derive(Debug, Clone)]
pub struct ReminderEntry {
    pub id: String,
    pub user_id: String,
    pub channel_id: String,
    pub text: String,
    pub remind_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct TriviaScore {
    pub user_id: String,
    pub username: String,
    pub xp: i64,
    pub correct: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedEmoji {
    pub emoji_id: String,
    pub name: String,
    pub animated: bool,
    pub description: String,
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.create_tables()?;
        db.run_migrations(Path::new("."))?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Self {
        let conn = Connection::open_in_memory().unwrap();
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.create_tables().unwrap();
        db
    }

    fn create_tables(&self) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS memory (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id     TEXT NOT NULL,
                username    TEXT,
                note        TEXT NOT NULL,
                updated_at  TEXT NOT NULL,
                sort_order  INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_memory_user_id ON memory(user_id);

            CREATE TABLE IF NOT EXISTS song_cache (
                video_id          TEXT PRIMARY KEY,
                title             TEXT,
                artist            TEXT,
                duration          INTEGER DEFAULT 0,
                thumbnail         TEXT,
                audio_url         TEXT,
                audio_url_expiry  INTEGER,
                spotify_id        TEXT,
                cached_at         INTEGER,
                play_count        INTEGER DEFAULT 0,
                last_played       INTEGER
            );

            CREATE TABLE IF NOT EXISTS query_index (
                query_hash  TEXT PRIMARY KEY,
                video_id    TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS spotify_youtube_map (
                spotify_id     TEXT PRIMARY KEY,
                youtube_id     TEXT NOT NULL,
                youtube_title  TEXT,
                youtube_artist TEXT,
                score          INTEGER DEFAULT 0,
                matched_at     INTEGER
            );

            CREATE TABLE IF NOT EXISTS _migrations (
                name        TEXT PRIMARY KEY,
                ran_at      INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS guild_settings (
                guild_id    TEXT PRIMARY KEY,
                prefix      TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS reminders (
                id          TEXT PRIMARY KEY,
                user_id     TEXT NOT NULL,
                channel_id  TEXT NOT NULL,
                text        TEXT NOT NULL,
                remind_at   INTEGER NOT NULL,
                created_at  INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS trivia_scores (
                user_id     TEXT PRIMARY KEY,
                username    TEXT NOT NULL,
                xp          INTEGER NOT NULL DEFAULT 0,
                correct     INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS emoji_cache (
                emoji_id    TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                animated    INTEGER NOT NULL DEFAULT 0,
                description TEXT NOT NULL,
                created_at  INTEGER NOT NULL
            );",
        )?;
        Ok(())
    }

    pub fn run_migrations(&self, root_dir: &Path) -> anyhow::Result<()> {
        self.migrate_settings_json(&root_dir.join("settings.json"));
        self.migrate_reminders_json(&root_dir.join("reminders.json"));
        self.migrate_trivia_score_json(&root_dir.join("trivia-score.json"));
        Ok(())
    }

    fn has_migrated(&self, name: &str) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT 1 FROM _migrations WHERE name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    }

    fn mark_migrated(&self, name: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR IGNORE INTO _migrations (name, ran_at) VALUES (?1, ?2)",
            params![name, now_ms()],
        );
    }

    fn migrate_settings_json(&self, path: &Path) {
        if self.has_migrated("settings_json") {
            return;
        }
        if !path.exists() {
            self.mark_migrated("settings_json");
            return;
        }
        #[derive(Deserialize)]
        struct GuildJson {
            prefix: Option<String>,
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<HashMap<String, GuildJson>>(raw.trim_start_matches('\u{feff}')) else {
            eprintln!("[DB] settings.json migration parse failed");
            return;
        };
        let count = parsed.len();
        {
            let mut conn = self.conn.lock().unwrap();
            let Ok(tx) = conn.transaction() else {
                return;
            };
            for (guild_id, cfg) in parsed {
                if let Some(prefix) = cfg.prefix {
                    let _ = tx.execute(
                        "INSERT OR IGNORE INTO guild_settings (guild_id, prefix) VALUES (?1, ?2)",
                        params![guild_id, prefix],
                    );
                }
            }
            let _ = tx.commit();
        }
        let _ = fs::rename(path, format!("{}.migrated", path.display()));
        self.mark_migrated("settings_json");
        println!("[DB] Migrated {count} guild settings from settings.json");
    }

    fn migrate_reminders_json(&self, path: &Path) {
        if self.has_migrated("reminders_json") {
            return;
        }
        if !path.exists() {
            self.mark_migrated("reminders_json");
            return;
        }
        #[derive(Deserialize)]
        struct ReminderJson {
            id: Option<String>,
            #[serde(rename = "userId")]
            user_id: Option<String>,
            #[serde(rename = "channelId")]
            channel_id: Option<String>,
            text: Option<String>,
            #[serde(rename = "remindAt")]
            remind_at: Option<i64>,
            #[serde(rename = "createdAt")]
            created_at: Option<i64>,
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<HashMap<String, Vec<ReminderJson>>>(raw.trim_start_matches('\u{feff}')) else {
            eprintln!("[DB] reminders.json migration parse failed");
            return;
        };
        let mut count = 0usize;
        {
            let mut conn = self.conn.lock().unwrap();
            let Ok(tx) = conn.transaction() else {
                return;
            };
            for (uid, items) in parsed {
                for r in items {
                    if let (Some(id), Some(channel_id), Some(text), Some(remind_at)) =
                        (r.id, r.channel_id, r.text, r.remind_at)
                    {
                        let user_id = r.user_id.unwrap_or_else(|| uid.clone());
                        let created_at = r.created_at.unwrap_or_else(now_ms);
                        let _ = tx.execute(
                            "INSERT OR IGNORE INTO reminders (id, user_id, channel_id, text, remind_at, created_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![id, user_id, channel_id, text, remind_at, created_at],
                        );
                        count += 1;
                    }
                }
            }
            let _ = tx.commit();
        }
        let _ = fs::rename(path, format!("{}.migrated", path.display()));
        self.mark_migrated("reminders_json");
        println!("[DB] Migrated {count} reminders from reminders.json");
    }

    fn migrate_trivia_score_json(&self, path: &Path) {
        if self.has_migrated("trivia_score_json") {
            return;
        }
        if !path.exists() {
            self.mark_migrated("trivia_score_json");
            return;
        }
        #[derive(Deserialize)]
        struct ScoreJson {
            #[serde(rename = "userId")]
            user_id: Option<String>,
            username: Option<String>,
            #[serde(default)]
            xp: i64,
            #[serde(default)]
            correct: i64,
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<HashMap<String, ScoreJson>>(raw.trim_start_matches('\u{feff}')) else {
            eprintln!("[DB] trivia-score.json migration parse failed");
            return;
        };
        let count = parsed.len();
        {
            let mut conn = self.conn.lock().unwrap();
            let Ok(tx) = conn.transaction() else {
                return;
            };
            for (uid, s) in parsed {
                let user_id = s.user_id.unwrap_or(uid);
                let username = s.username.unwrap_or_else(|| user_id.clone());
                let _ = tx.execute(
                    "INSERT OR IGNORE INTO trivia_scores (user_id, username, xp, correct)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![user_id, username, s.xp, s.correct],
                );
            }
            let _ = tx.commit();
        }
        let _ = fs::rename(path, format!("{}.migrated", path.display()));
        self.mark_migrated("trivia_score_json");
        println!("[DB] Migrated {count} trivia scores from trivia-score.json");
    }

    // ─── Memory ──────────────────────────────────────────────────────────────

    pub fn load_all_memory(&self) -> HashMap<String, UserMemory> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) =
            conn.prepare("SELECT user_id, username, note, updated_at FROM memory ORDER BY user_id, sort_order")
        else {
            return HashMap::new();
        };
        let mut map: HashMap<String, UserMemory> = HashMap::new();
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        });
        if let Ok(rows) = rows {
            for row in rows.flatten() {
                let (uid, username, note, updated_at) = row;
                let entry = map.entry(uid.clone()).or_insert_with(|| UserMemory {
                    username: username.unwrap_or(uid),
                    notes: Vec::new(),
                });
                entry.notes.push(MemoryNote { note, updated_at });
            }
        }
        map
    }

    pub fn get_user_memory(&self, user_id: &str) -> Option<UserMemory> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT username, note, updated_at FROM memory WHERE user_id = ?1 ORDER BY sort_order")
            .ok()?;
        let rows: Vec<_> = stmt
            .query_map([user_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .ok()?
            .flatten()
            .collect();
        if rows.is_empty() {
            return None;
        }
        let username = rows[0].0.clone().unwrap_or_else(|| user_id.to_string());
        let notes = rows
            .into_iter()
            .map(|(_, note, updated_at)| MemoryNote { note, updated_at })
            .collect();
        Some(UserMemory { username, notes })
    }

    pub fn save_user_memory(&self, user_id: &str, username: &str, notes: &[MemoryNote]) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM memory WHERE user_id = ?1", [user_id])?;
        for (i, n) in notes.iter().enumerate() {
            tx.execute(
                "INSERT INTO memory (user_id, username, note, updated_at, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![user_id, username, n.note, n.updated_at, i as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_user_memory(&self, user_id: &str) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM memory WHERE user_id = ?1", [user_id])?;
        Ok(())
    }

    // ─── Music Cache ─────────────────────────────────────────────────────────

    pub fn get_song_by_query(&self, query: &str) -> Option<CachedSong> {
        let hash = hash_query(query);
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT s.video_id, s.title, s.artist, s.duration, s.thumbnail,
                    s.audio_url, s.audio_url_expiry, s.spotify_id, s.cached_at,
                    s.play_count, s.last_played
             FROM song_cache s
             JOIN query_index q ON q.video_id = s.video_id
             WHERE q.query_hash = ?1",
            [hash],
            row_to_cached_song,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn get_song_by_id(&self, video_id: &str) -> Option<CachedSong> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT video_id, title, artist, duration, thumbnail,
                    audio_url, audio_url_expiry, spotify_id, cached_at,
                    play_count, last_played
             FROM song_cache WHERE video_id = ?1",
            [video_id],
            row_to_cached_song,
        )
        .optional()
        .ok()
        .flatten()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_song(
        &self,
        query: &str,
        video_id: &str,
        title: &str,
        artist: &str,
        duration: i64,
        thumbnail: &str,
        audio_url: &str,
        spotify_id: Option<&str>,
    ) {
        let mut conn = self.conn.lock().unwrap();
        let now = now_ms();
        let expiry = now + URL_TTL_MS;
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute(
            "INSERT INTO song_cache
                (video_id, title, artist, duration, thumbnail, audio_url, audio_url_expiry,
                 spotify_id, cached_at, play_count, last_played)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, NULL)
             ON CONFLICT(video_id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                duration = excluded.duration,
                thumbnail = excluded.thumbnail,
                audio_url = excluded.audio_url,
                audio_url_expiry = excluded.audio_url_expiry,
                spotify_id = COALESCE(excluded.spotify_id, song_cache.spotify_id),
                play_count = song_cache.play_count,
                last_played = song_cache.last_played",
            params![video_id, title, artist, duration, thumbnail, audio_url, expiry, spotify_id, now],
        );
        let _ = tx.execute(
            "INSERT OR REPLACE INTO query_index (query_hash, video_id) VALUES (?1, ?2)",
            params![hash_query(query), video_id],
        );
        let _ = tx.execute(
            "INSERT OR REPLACE INTO query_index (query_hash, video_id) VALUES (?1, ?2)",
            params![hash_query(video_id), video_id],
        );
        let _ = tx.commit();
    }

    pub fn refresh_song_url(&self, video_id: &str, audio_url: &str) {
        if audio_url.is_empty() {
            return;
        }
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE song_cache SET audio_url = ?1, audio_url_expiry = ?2 WHERE video_id = ?3",
            params![audio_url, now_ms() + URL_TTL_MS, video_id],
        );
    }

    pub fn invalidate_song_url(&self, video_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE song_cache SET audio_url = NULL, audio_url_expiry = 0 WHERE video_id = ?1",
            [video_id],
        );
    }

    pub fn record_play(&self, video_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE song_cache SET play_count = play_count + 1, last_played = ?1 WHERE video_id = ?2",
            params![now_ms(), video_id],
        );
    }

    // ─── Spotify -> YouTube Matcher Cache ────────────────────────────────────

    pub fn get_match(&self, spotify_id: &str) -> Option<SpotifyYoutubeMatch> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT spotify_id, youtube_id, youtube_title, youtube_artist, score
             FROM spotify_youtube_map WHERE spotify_id = ?1",
            [spotify_id],
            |row| {
                Ok(SpotifyYoutubeMatch {
                    spotify_id: row.get(0)?,
                    youtube_id: row.get(1)?,
                    youtube_title: row.get(2)?,
                    youtube_artist: row.get(3)?,
                    score: row.get::<_, Option<i64>>(4)?.unwrap_or(0),
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn upsert_match(&self, m: &SpotifyYoutubeMatch) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO spotify_youtube_map
                (spotify_id, youtube_id, youtube_title, youtube_artist, score, matched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(spotify_id) DO UPDATE SET
                youtube_id = excluded.youtube_id,
                youtube_title = excluded.youtube_title,
                youtube_artist = excluded.youtube_artist,
                score = excluded.score,
                matched_at = excluded.matched_at",
            params![
                m.spotify_id,
                m.youtube_id,
                m.youtube_title,
                m.youtube_artist,
                m.score,
                now_ms()
            ],
        );
    }

    pub fn delete_match(&self, spotify_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "DELETE FROM spotify_youtube_map WHERE spotify_id = ?1",
            [spotify_id],
        );
    }

    // ─── Guild Settings ──────────────────────────────────────────────────────

    pub fn get_prefix(&self, guild_id: Option<u64>) -> String {
        let Some(gid) = guild_id else {
            return DEFAULT_PREFIX.to_string();
        };
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT prefix FROM guild_settings WHERE guild_id = ?1",
            [gid.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_else(|| DEFAULT_PREFIX.to_string())
    }

    #[allow(dead_code)]
    pub fn set_prefix(&self, guild_id: u64, prefix: &str) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO guild_settings (guild_id, prefix) VALUES (?1, ?2)",
            params![guild_id.to_string(), prefix],
        )?;
        Ok(())
    }

    // ─── Reminders ───────────────────────────────────────────────────────────

    pub fn list_all_reminders(&self) -> Vec<ReminderEntry> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, user_id, channel_id, text, remind_at, created_at FROM reminders",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], row_to_reminder)
            .ok()
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
    }

    pub fn list_user_reminders(&self, user_id: &str) -> Vec<ReminderEntry> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, user_id, channel_id, text, remind_at, created_at
             FROM reminders WHERE user_id = ?1 ORDER BY remind_at ASC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([user_id], row_to_reminder)
            .ok()
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
    }

    pub fn insert_reminder(&self, r: &ReminderEntry) -> anyhow::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO reminders (id, user_id, channel_id, text, remind_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![r.id, r.user_id, r.channel_id, r.text, r.remind_at, r.created_at],
        )?;
        Ok(())
    }

    pub fn delete_reminder(&self, id: &str, user_id: &str) -> Option<ReminderEntry> {
        let conn = self.conn.lock().unwrap();
        let existing = conn
            .query_row(
                "SELECT id, user_id, channel_id, text, remind_at, created_at
                 FROM reminders WHERE id = ?1 AND user_id = ?2",
                params![id, user_id],
                row_to_reminder,
            )
            .optional()
            .ok()
            .flatten()?;
        let _ = conn.execute(
            "DELETE FROM reminders WHERE id = ?1 AND user_id = ?2",
            params![id, user_id],
        );
        Some(existing)
    }

    // ─── Trivia Scores ───────────────────────────────────────────────────────

    pub fn get_trivia_score(&self, user_id: &str) -> Option<TriviaScore> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT user_id, username, xp, correct FROM trivia_scores WHERE user_id = ?1",
            [user_id],
            row_to_trivia_score,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn award_trivia_xp(&self, user_id: &str, username: &str, amount: i64) -> TriviaScore {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO trivia_scores (user_id, username, xp, correct)
             VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(user_id) DO UPDATE SET
                username = excluded.username,
                xp = trivia_scores.xp + excluded.xp,
                correct = trivia_scores.correct + 1",
            params![user_id, username, amount],
        );
        conn.query_row(
            "SELECT user_id, username, xp, correct FROM trivia_scores WHERE user_id = ?1",
            [user_id],
            row_to_trivia_score,
        )
        .unwrap_or(TriviaScore {
            user_id: user_id.to_string(),
            username: username.to_string(),
            xp: amount,
            correct: 1,
        })
    }

    pub fn trivia_leaderboard_top(&self, limit: usize) -> Vec<TriviaScore> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT user_id, username, xp, correct FROM trivia_scores ORDER BY xp DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map([limit as i64], row_to_trivia_score)
            .ok()
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
    }

    pub fn get_emoji_description(&self, emoji_id: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT description FROM emoji_cache WHERE emoji_id = ?1",
            [emoji_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn upsert_emoji_description(
        &self,
        emoji_id: &str,
        name: &str,
        animated: bool,
        description: &str,
    ) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO emoji_cache (emoji_id, name, animated, description, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(emoji_id) DO UPDATE SET
                 name = excluded.name,
                 animated = excluded.animated,
                 description = excluded.description,
                 created_at = excluded.created_at",
            params![emoji_id, name, animated as i64, description, now_ms()],
        );
    }

    pub fn list_emoji_cache(&self) -> Vec<CachedEmoji> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT emoji_id, name, animated, description
             FROM emoji_cache
             ORDER BY created_at DESC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |row| {
            Ok(CachedEmoji {
                emoji_id: row.get(0)?,
                name: row.get(1)?,
                animated: row.get::<_, i64>(2)? != 0,
                description: row.get(3)?,
            })
        })
        .ok()
        .map(|r| r.flatten().collect())
        .unwrap_or_default()
    }

    pub fn delete_emoji_cache(&self, id_or_name: &str) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM emoji_cache WHERE emoji_id = ?1 OR LOWER(name) = LOWER(?1)",
            [id_or_name],
        )
        .unwrap_or(0)
    }

    pub fn clear_emoji_cache(&self) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM emoji_cache", []).unwrap_or(0)
    }
}

fn row_to_cached_song(row: &rusqlite::Row<'_>) -> rusqlite::Result<CachedSong> {
    Ok(CachedSong {
        video_id: row.get(0)?,
        title: row.get(1)?,
        artist: row.get(2)?,
        duration: row.get::<_, Option<i64>>(3)?.unwrap_or(0),
        thumbnail: row.get(4)?,
        audio_url: row.get(5)?,
        audio_url_expiry: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
        spotify_id: row.get(7)?,
        cached_at: row.get::<_, Option<i64>>(8)?.unwrap_or(0),
        play_count: row.get::<_, Option<i64>>(9)?.unwrap_or(0),
        last_played: row.get(10)?,
    })
}

fn row_to_reminder(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReminderEntry> {
    Ok(ReminderEntry {
        id: row.get(0)?,
        user_id: row.get(1)?,
        channel_id: row.get(2)?,
        text: row.get(3)?,
        remind_at: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn row_to_trivia_score(row: &rusqlite::Row<'_>) -> rusqlite::Result<TriviaScore> {
    Ok(TriviaScore {
        user_id: row.get(0)?,
        username: row.get(1)?,
        xp: row.get(2)?,
        correct: row.get(3)?,
    })
}

pub fn hash_query(query: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(query.trim().to_lowercase().as_bytes());
    let digest = hasher.finalize();
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_query_matches_node_sha1_prefix() {
        // sha1("hello world").slice(0, 12) == "2aae6c35c94f"
        assert_eq!(hash_query("  Hello World  "), "2aae6c35c94f");
    }

    #[test]
    fn json_migrations_import_and_rename() {
        let dir = std::env::temp_dir().join(format!("ditos-db-mig-{}", rand::random::<u32>()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("settings.json"), r#"{"123":{"prefix":"!"}}"#).unwrap();
        fs::write(
            dir.join("reminders.json"),
            r#"{"u1":[{"id":"r1","userId":"u1","channelId":"c1","text":"minum","remindAt":9999999999999,"createdAt":100}]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("trivia-score.json"),
            r#"{"756":{"userId":"756","username":"caya","xp":26,"correct":3}}"#,
        )
        .unwrap();

        let db = Db::open_in_memory();
        db.run_migrations(&dir).unwrap();

        assert_eq!(db.get_prefix(Some(123)), "!");
        assert_eq!(db.get_prefix(Some(999)), DEFAULT_PREFIX);
        assert_eq!(db.list_all_reminders().len(), 1);
        assert_eq!(db.get_trivia_score("756").unwrap().xp, 26);

        assert!(dir.join("settings.json.migrated").exists());
        assert!(dir.join("reminders.json.migrated").exists());
        assert!(dir.join("trivia-score.json.migrated").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crud_memory_songs_matches_trivia() {
        let db = Db::open_in_memory();
        db.save_user_memory(
            "u1",
            "UserOne",
            &[MemoryNote {
                note: "suka kopi".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            }],
        )
        .unwrap();
        assert_eq!(db.get_user_memory("u1").unwrap().notes[0].note, "suka kopi");
        db.delete_user_memory("u1").unwrap();
        assert!(db.get_user_memory("u1").is_none());

        db.upsert_song("test query", "abc12345678", "Title", "Artist", 120, "", "https://x", None);
        let song = db.get_song_by_query("TEST QUERY").unwrap();
        assert_eq!(song.video_id, "abc12345678");
        assert!(song.is_url_fresh());
        db.record_play("abc12345678");
        assert_eq!(db.get_song_by_id("abc12345678").unwrap().play_count, 1);
        db.invalidate_song_url("abc12345678");
        assert!(!db.get_song_by_id("abc12345678").unwrap().is_url_fresh());

        db.upsert_match(&SpotifyYoutubeMatch {
            spotify_id: "sp1".into(),
            youtube_id: "yt1".into(),
            youtube_title: Some("Song".into()),
            youtube_artist: Some("Art".into()),
            score: 180,
        });
        assert_eq!(db.get_match("sp1").unwrap().youtube_id, "yt1");
        db.delete_match("sp1");
        assert!(db.get_match("sp1").is_none());

        let updated = db.award_trivia_xp("u2", "Budi", 10);
        assert_eq!(updated.xp, 10);
        assert_eq!(updated.correct, 1);
        let updated = db.award_trivia_xp("u2", "Budi", 5);
        assert_eq!(updated.xp, 15);
        assert_eq!(updated.correct, 2);
        assert_eq!(db.trivia_leaderboard_top(10).len(), 1);
    }

    #[test]
    fn emoji_cache_round_trip_and_overwrite() {
        let db = Db::open_in_memory();
        assert!(db.get_emoji_description("123456789012345678").is_none());
        db.upsert_emoji_description("123456789012345678", "bwakakak", false, "tertawa ngakak");
        assert_eq!(
            db.get_emoji_description("123456789012345678").as_deref(),
            Some("tertawa ngakak")
        );
        db.upsert_emoji_description("123456789012345678", "bwakakak", true, "animasi ngakak guling");
        assert_eq!(
            db.get_emoji_description("123456789012345678").as_deref(),
            Some("animasi ngakak guling")
        );

        db.upsert_emoji_description("223456789012345678", "wleee", false, "melet jahil");
        assert_eq!(db.list_emoji_cache().len(), 2);

        assert_eq!(db.delete_emoji_cache("WLEEE"), 1);
        assert_eq!(db.list_emoji_cache().len(), 1);
        assert_eq!(db.delete_emoji_cache("123456789012345678"), 1);
        assert!(db.list_emoji_cache().is_empty());

        db.upsert_emoji_description("1", "a", false, "desc a");
        db.upsert_emoji_description("2", "b", false, "desc b");
        assert_eq!(db.clear_emoji_cache(), 2);
        assert!(db.list_emoji_cache().is_empty());
    }
}
