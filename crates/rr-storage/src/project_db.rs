//! Portable drive-resident project state (`docs/MIXER_JUDGMENT.md` §8, `DESIGN_PHILOSOPHY.md` §6):
//! - Human-readable `project.json` (atomic save/load)
//! - Standard SQLite Take Log (`take_log.sqlite`, WAL mode) with Q55 Roll vs. All-Rolls search
//! - Append-only `audit.jsonl` event log
//! - Atomic Primary -> Backup state sync for 5-second spare-laptop swap.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::mirror::copy_and_verify;

/// Human-readable portable project metadata (`project.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub project_name: String,
    pub production_company: String,
    pub sound_mixer: String,
    pub boom_operator: String,
    pub current_roll: String,
    pub current_scene: String,
    pub next_take: u32,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub frame_rate: String,
    pub path_template: String,
    pub track_names: Vec<String>,
}

impl ProjectManifest {
    pub fn default_film(project_name: impl Into<String>) -> Self {
        Self {
            project_name: project_name.into(),
            production_company: String::new(),
            sound_mixer: String::new(),
            boom_operator: String::new(),
            current_roll: "S001".into(),
            current_scene: "1".into(),
            next_take: 1,
            sample_rate: 48_000,
            bit_depth: 24,
            frame_rate: "23.976".into(),
            path_template: crate::template::DEFAULT_PATH_TEMPLATE.into(),
            track_names: vec!["Mix L".into(), "Mix R".into()],
        }
    }

    /// Atomically write `project.json` inside `project_dir`.
    pub fn save_atomic(&self, project_dir: &Path) -> Result<PathBuf> {
        fs::create_dir_all(project_dir)?;
        let path = project_dir.join("project.json");
        let tmp = project_dir.join("project.json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json.as_bytes())?;
        fs::rename(&tmp, &path)?;
        Ok(path)
    }

    /// Load `project.json` from `project_dir`.
    pub fn load(project_dir: &Path) -> Result<Self> {
        let raw = fs::read_to_string(project_dir.join("project.json"))?;
        Ok(serde_json::from_str(&raw)?)
    }
}

/// One recorded take entry persisted in SQLite (`take_log.sqlite`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeRecord {
    pub file_uid: String,
    pub roll: String,
    pub scene: String,
    pub take: String,
    pub tc_start: String,
    pub tc_end: String,
    pub duration_frames: u64,
    pub sample_rate: u32,
    pub channels: u16,
    pub circled: bool,
    pub wild_track: bool,
    pub false_take: bool,
    pub notes: String,
    pub relative_path: String,
    pub sha256_hex: String,
    pub verified_mirror: bool,
    /// The backup copy is missing or differs from the main one.
    pub mirror_failed: bool,
    /// Names of the recorded tracks, in their order. Empty in logs of older versions.
    pub track_names: Vec<String>,
    /// Edited in the take list, and a file does not say so yet.
    pub edit_owed: bool,
    /// Where its files are going, in the words of the app. Empty = nowhere.
    pub moving: String,
    /// What its files will be called, without the ending. Empty = their name stays.
    pub new_name: String,
}

/// Append-only audit event written to `audit.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub timestamp_utc: String,
    pub kind: String,
    pub detail: String,
}

/// Append a single JSON-line entry to `{project_dir}/audit.jsonl`.
pub fn append_audit_event(project_dir: &Path, event: &AuditEvent) -> Result<PathBuf> {
    fs::create_dir_all(project_dir)?;
    let path = project_dir.join("audit.jsonl");
    let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
    let line = serde_json::to_string(event)?;
    writeln!(f, "{line}")?;
    f.sync_data()?;
    Ok(path)
}

/// SQLite WAL-mode Take Log (`take_log.sqlite`).
pub struct ProjectTakeDb {
    conn: Connection,
    db_path: PathBuf,
}

impl ProjectTakeDb {
    /// Open or initialize `{project_dir}/take_log.sqlite` in WAL mode.
    pub fn open(project_dir: &Path) -> Result<Self> {
        fs::create_dir_all(project_dir)?;
        let db_path = project_dir.join("take_log.sqlite");
        let conn = Connection::open(&db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS takes (
                file_uid TEXT PRIMARY KEY,
                roll TEXT NOT NULL,
                scene TEXT NOT NULL,
                take TEXT NOT NULL,
                tc_start TEXT NOT NULL,
                tc_end TEXT NOT NULL,
                duration_frames INTEGER NOT NULL,
                sample_rate INTEGER NOT NULL,
                channels INTEGER NOT NULL,
                circled INTEGER NOT NULL DEFAULT 0,
                wild_track INTEGER NOT NULL DEFAULT 0,
                false_take INTEGER NOT NULL DEFAULT 0,
                notes TEXT NOT NULL DEFAULT '',
                relative_path TEXT NOT NULL,
                sha256_hex TEXT NOT NULL DEFAULT '',
                verified_mirror INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_takes_roll ON takes(roll);
            CREATE INDEX IF NOT EXISTS idx_takes_scene ON takes(scene);",
        )?;
        // Logs from before these columns were there.
        for (name, kind) in [
            ("mirror_failed", "INTEGER NOT NULL DEFAULT 0"),
            ("track_names", "TEXT NOT NULL DEFAULT ''"),
            ("edit_owed", "INTEGER NOT NULL DEFAULT 0"),
            ("moving", "TEXT NOT NULL DEFAULT ''"),
            ("new_name", "TEXT NOT NULL DEFAULT ''"),
        ] {
            let has = "SELECT COUNT(*) FROM pragma_table_info('takes') WHERE name = ?1";
            if conn.query_row(has, [name], |r| r.get::<_, i64>(0))? == 0 {
                conn.execute_batch(&format!("ALTER TABLE takes ADD COLUMN {name} {kind};"))?;
            }
        }
        Ok(Self { conn, db_path })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// All of them or none, also when the power goes in between.
    pub fn upsert_takes(&self, recs: &[TakeRecord]) -> Result<()> {
        let all = self.conn.unchecked_transaction()?;
        recs.iter().try_for_each(|r| self.upsert_take(r))?;
        all.commit()?;
        Ok(())
    }

    /// Insert or update a take record by `file_uid`.
    pub fn upsert_take(&self, rec: &TakeRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO takes (
                file_uid, roll, scene, take, tc_start, tc_end, duration_frames,
                sample_rate, channels, circled, wild_track, false_take, notes,
                relative_path, sha256_hex, verified_mirror, mirror_failed, track_names, edit_owed,
                moving, new_name
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
            ON CONFLICT(file_uid) DO UPDATE SET
                roll=excluded.roll, scene=excluded.scene, take=excluded.take,
                tc_start=excluded.tc_start, tc_end=excluded.tc_end,
                duration_frames=excluded.duration_frames, sample_rate=excluded.sample_rate,
                channels=excluded.channels, circled=excluded.circled,
                wild_track=excluded.wild_track, false_take=excluded.false_take,
                notes=excluded.notes, relative_path=excluded.relative_path,
                sha256_hex=excluded.sha256_hex, verified_mirror=excluded.verified_mirror,
                mirror_failed=excluded.mirror_failed, track_names=excluded.track_names,
                edit_owed=excluded.edit_owed, moving=excluded.moving,
                new_name=excluded.new_name",
            params![
                rec.file_uid,
                rec.roll,
                rec.scene,
                rec.take,
                rec.tc_start,
                rec.tc_end,
                rec.duration_frames as i64,
                rec.sample_rate as i64,
                rec.channels as i64,
                i32::from(rec.circled),
                i32::from(rec.wild_track),
                i32::from(rec.false_take),
                rec.notes,
                rec.relative_path,
                rec.sha256_hex,
                i32::from(rec.verified_mirror),
                i32::from(rec.mirror_failed),
                serde_json::to_string(&rec.track_names)?,
                i32::from(rec.edit_owed),
                rec.moving,
                rec.new_name,
            ],
        )?;
        Ok(())
    }

    /// Delete a take row by `file_uid` (used when a take is moved to `_DeletedTakes/`).
    pub fn delete_take(&self, file_uid: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM takes WHERE file_uid = ?1", params![file_uid])?;
        Ok(())
    }

    /// Q55 Search takes scoped to `active_roll` (`Some("S001")`) or across all rolls (`None`).
    pub fn search_takes(&self, query: &str, roll_filter: Option<&str>) -> Result<Vec<TakeRecord>> {
        let pattern = format!("%{}%", query.trim());
        let mut out = Vec::new();
        if let Some(roll) = roll_filter {
            let mut stmt = self.conn.prepare(
                "SELECT file_uid, roll, scene, take, tc_start, tc_end, duration_frames,
                        sample_rate, channels, circled, wild_track, false_take, notes,
                        relative_path, sha256_hex, verified_mirror, mirror_failed,
                        track_names, edit_owed, moving, new_name
                 FROM takes
                 WHERE roll = ?1 AND (scene LIKE ?2 OR take LIKE ?2 OR notes LIKE ?2 OR relative_path LIKE ?2)
                 ORDER BY rowid ASC",
            )?;
            let rows = stmt.query_map(params![roll, pattern], map_take_row)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT file_uid, roll, scene, take, tc_start, tc_end, duration_frames,
                        sample_rate, channels, circled, wild_track, false_take, notes,
                        relative_path, sha256_hex, verified_mirror, mirror_failed,
                        track_names, edit_owed, moving, new_name
                 FROM takes
                 WHERE scene LIKE ?1 OR take LIKE ?1 OR notes LIKE ?1 OR roll LIKE ?1 OR relative_path LIKE ?1
                 ORDER BY rowid ASC",
            )?;
            let rows = stmt.query_map(params![pattern], map_take_row)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Checkpoint WAL so `take_log.sqlite` is self-contained for atomic mirroring to Backup.
    pub fn checkpoint_wal(&self) -> Result<()> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

/// Mirror `project.json`, `take_log.sqlite`, and `audit.jsonl` from Primary -> Backup project dir.
pub fn mirror_project_state(primary_project_dir: &Path, backup_project_dir: &Path) -> Result<()> {
    fs::create_dir_all(backup_project_dir)?;
    for fname in ["project.json", "take_log.sqlite", "audit.jsonl"] {
        let src = primary_project_dir.join(fname);
        if src.exists() {
            copy_and_verify(&src, &backup_project_dir.join(fname))?;
        }
    }
    Ok(())
}

fn map_take_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TakeRecord> {
    Ok(TakeRecord {
        file_uid: row.get(0)?,
        roll: row.get(1)?,
        scene: row.get(2)?,
        take: row.get(3)?,
        tc_start: row.get(4)?,
        tc_end: row.get(5)?,
        duration_frames: row.get::<_, i64>(6)?.max(0) as u64,
        sample_rate: row.get::<_, i64>(7)?.max(0) as u32,
        channels: row.get::<_, i64>(8)?.max(0) as u16,
        circled: row.get::<_, i32>(9)? != 0,
        wild_track: row.get::<_, i32>(10)? != 0,
        false_take: row.get::<_, i32>(11)? != 0,
        notes: row.get(12)?,
        relative_path: row.get(13)?,
        sha256_hex: row.get(14)?,
        verified_mirror: row.get::<_, i32>(15)? != 0,
        mirror_failed: row.get::<_, i32>(16)? != 0,
        track_names: serde_json::from_str(&row.get::<_, String>(17)?).unwrap_or_default(),
        edit_owed: row.get::<_, i32>(18)? != 0,
        moving: row.get(19)?,
        new_name: row.get(20)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_takes_are_written_together_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("rr-db-all-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = ProjectTakeDb::open(&dir).expect("open");
        let take = |uid: &str, scene: &str| TakeRecord {
            file_uid: uid.into(),
            scene: scene.into(),
            ..TakeRecord::default()
        };
        let both = |scene: &str| [take("a", scene), take("b", scene)];
        db.upsert_takes(&both("1")).expect("two takes");
        let stop = "CREATE TRIGGER t BEFORE UPDATE ON takes WHEN new.file_uid = 'b' \
                    BEGIN SELECT RAISE(ABORT, 'no'); END;";
        db.conn.execute_batch(stop).expect("trigger");
        assert!(db.upsert_takes(&both("2")).is_err());
        let scenes = |db: &ProjectTakeDb| -> Vec<String> {
            let all = db.search_takes("", None).expect("read");
            all.into_iter().map(|t| t.scene).collect()
        };
        assert_eq!(scenes(&db), ["1", "1"]);
        db.conn.execute_batch("DROP TRIGGER t").expect("drop");
        db.upsert_takes(&both("2")).expect("again");
        assert_eq!(scenes(&db), ["2", "2"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
