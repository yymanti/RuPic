//! SQLite 图片库元数据索引（WAL 模式，%APPDATA%\RuPic\library.db）

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};

#[derive(Debug, Clone)]
pub struct PhotoRecord {
    pub path: PathBuf,
    pub dir: PathBuf,
    pub filename: String,
    pub file_size: u64,
    pub modified_ts: i64,
    pub taken_ts: i64,
    pub width: u32,
    pub height: u32,
}

pub struct LibraryDb {
    conn: Connection,
}

impl LibraryDb {
    pub fn db_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(base).join("RuPic").join("library.db"))
    }

    pub fn open() -> Result<Self, String> {
        let path = Self::db_path().ok_or_else(|| "无法定位 APPDATA 目录".to_owned())?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path).map_err(|e| format!("打开图库数据库失败: {e}"))?;
        let db = Self { conn };
        db.init()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self { conn };
        db.init()?;
        Ok(db)
    }

    fn init(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 CREATE TABLE IF NOT EXISTS photos (
                     path TEXT PRIMARY KEY,
                     dir TEXT NOT NULL,
                     filename TEXT NOT NULL,
                     file_size INTEGER NOT NULL,
                     modified_ts INTEGER NOT NULL,
                     taken_ts INTEGER NOT NULL,
                     width INTEGER NOT NULL DEFAULT 0,
                     height INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE INDEX IF NOT EXISTS idx_photos_taken ON photos(taken_ts DESC);
                 CREATE INDEX IF NOT EXISTS idx_photos_dir ON photos(dir);
                 CREATE TABLE IF NOT EXISTS ocr_results (
                     path TEXT PRIMARY KEY,
                     model TEXT NOT NULL,
                     preset TEXT NOT NULL,
                     content TEXT NOT NULL,
                     updated_ts INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS ocr_results_v2 (
                     path TEXT NOT NULL,
                     model TEXT NOT NULL,
                     preset TEXT NOT NULL,
                     content TEXT NOT NULL,
                     updated_ts INTEGER NOT NULL,
                     PRIMARY KEY (path, model)
                 );
                 CREATE TABLE IF NOT EXISTS favorites (
                     path TEXT PRIMARY KEY,
                     created_ts INTEGER NOT NULL
                 );
                 INSERT OR IGNORE INTO ocr_results_v2(path, model, preset, content, updated_ts)
                     SELECT path, model, preset, content, updated_ts FROM ocr_results;",
            )
            .map_err(|e| format!("初始化表结构失败: {e}"))
    }

    pub fn upsert_batch(&mut self, records: &[PhotoRecord]) -> Result<(), String> {
        if records.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO photos (path, dir, filename, file_size, modified_ts, taken_ts, width, height)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(path) DO UPDATE SET
                       dir=excluded.dir,
                       filename=excluded.filename,
                       file_size=excluded.file_size,
                       modified_ts=excluded.modified_ts,
                       taken_ts=excluded.taken_ts,
                       width=excluded.width,
                       height=excluded.height",
                )
                .map_err(|e| e.to_string())?;
            for r in records {
                stmt.execute(params![
                    r.path.to_string_lossy().as_ref(),
                    r.dir.to_string_lossy().as_ref(),
                    r.filename,
                    r.file_size as i64,
                    r.modified_ts,
                    r.taken_ts,
                    r.width,
                    r.height,
                ])
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn remove_path(&self, path: &Path) {
        let _ = self.conn.execute(
            "DELETE FROM photos WHERE path = ?1",
            params![path.to_string_lossy().as_ref()],
        );
    }

    pub fn remove_paths_batch(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let Ok(tx) = self.conn.transaction() else {
            return;
        };
        {
            let Ok(mut stmt_p) = tx.prepare_cached("DELETE FROM photos WHERE path = ?1") else {
                return;
            };
            let Ok(mut stmt_f) = tx.prepare_cached("DELETE FROM favorites WHERE path = ?1") else {
                return;
            };
            for p in paths {
                let s = p.to_string_lossy();
                let _ = stmt_p.execute(params![s.as_ref()]);
                let _ = stmt_f.execute(params![s.as_ref()]);
            }
        }
        let _ = tx.commit();
    }

    pub fn remove_dir_prefix(&self, dir: &Path) {
        let base = dir.to_string_lossy().trim_end_matches(['\\', '/']).to_owned();
        let like_bs = format!("{base}\\%");
        let like_fs = format!("{base}/%");
        let _ = self.conn.execute(
            "DELETE FROM photos WHERE path = ?1 OR path LIKE ?2 OR path LIKE ?3",
            params![base, like_bs, like_fs],
        );
        let _ = self.conn.execute(
            "DELETE FROM favorites WHERE path = ?1 OR path LIKE ?2 OR path LIKE ?3",
            params![base, like_bs, like_fs],
        );
    }

    /// 清理不存在的路径，以及（开启避开云端时）已入库的云端占位文件
    pub fn prune_excluded(&mut self, avoid_cloud: bool) {
        let all = self.query_timeline(1_000_000);
        let to_remove: Vec<PathBuf> = all
            .into_iter()
            .filter(|r| {
                !r.path.exists()
                    || (avoid_cloud
                        && (crate::win_shell::is_network_path(&r.path)
                            || crate::win_shell::is_cloud_placeholder(&r.path)))
            })
            .map(|r| r.path)
            .collect();
        for p in to_remove {
            self.remove_path(&p);
        }
    }

    pub fn query_timeline(&self, limit: usize) -> Vec<PhotoRecord> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT path, dir, filename, file_size, modified_ts, taken_ts, width, height
             FROM photos
             ORDER BY taken_ts DESC
             LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![limit as i64], |row| {
            let p: String = row.get(0)?;
            let d: String = row.get(1)?;
            Ok(PhotoRecord {
                path: PathBuf::from(p),
                dir: PathBuf::from(d),
                filename: row.get(2)?,
                file_size: row.get::<_, i64>(3)? as u64,
                modified_ts: row.get(4)?,
                taken_ts: row.get(5)?,
                width: row.get(6)?,
                height: row.get(7)?,
            })
        });
        match rows {
            Ok(iter) => iter.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub fn count(&self) -> usize {
        self.conn
            .query_row("SELECT COUNT(*) FROM photos", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }

    pub fn upsert_ocr(&self, path: &Path, model: &str, preset: &str, content: &str) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let _ = self.conn.execute(
            "INSERT INTO ocr_results_v2(path, model, preset, content, updated_ts)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path, model) DO UPDATE SET
                 preset=excluded.preset,
                 content=excluded.content,
                 updated_ts=excluded.updated_ts",
            params![
                path.to_string_lossy().as_ref(),
                model,
                preset,
                content,
                ts,
            ],
        );
    }

    #[allow(dead_code)]
    pub fn get_ocr(&self, path: &Path) -> Option<(String, String, String)> {
        self.conn
            .query_row(
                "SELECT model, preset, content FROM ocr_results WHERE path = ?1",
                params![path.to_string_lossy().as_ref()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()
    }

    pub fn load_all_ocr_text(&self) -> std::collections::HashMap<(PathBuf, String), String> {
        let mut map = std::collections::HashMap::new();
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT path, model, content FROM ocr_results_v2")
        else {
            return map;
        };
        if let Ok(rows) = stmt.query_map([], |r| {
            let p: String = r.get(0)?;
            let m: String = r.get(1)?;
            let c: String = r.get(2)?;
            Ok(((PathBuf::from(p), m), c))
        }) {
            for (k, c) in rows.filter_map(Result::ok) {
                map.insert(k, c);
            }
        }
        map
    }

    pub fn set_favorite(&self, path: &Path, fav: bool) {
        let p = path.to_string_lossy();
        if fav {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO favorites(path, created_ts) VALUES (?1, ?2)",
                params![p.as_ref(), ts],
            );
        } else {
            let _ = self
                .conn
                .execute("DELETE FROM favorites WHERE path = ?1", params![p.as_ref()]);
        }
    }

    pub fn load_favorites(&self) -> std::collections::HashSet<PathBuf> {
        let mut set = std::collections::HashSet::new();
        let Ok(mut stmt) = self.conn.prepare("SELECT path FROM favorites") else {
            return set;
        };
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for p in rows.filter_map(Result::ok) {
                set.insert(PathBuf::from(p));
            }
        }
        set
    }

    #[cfg(test)]
    fn _test_marker(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_library_db_timeline_and_remove() {
        let mut db = LibraryDb::open_in_memory().expect("open mem db");
        let r1 = PhotoRecord {
            path: PathBuf::from(r"D:\a.jpg"),
            dir: PathBuf::from(r"D:\"),
            filename: "a.jpg".to_owned(),
            file_size: 20_000,
            modified_ts: 100,
            taken_ts: 100,
            width: 1920,
            height: 1080,
        };
        let r2 = PhotoRecord {
            path: PathBuf::from(r"D:\b.png"),
            dir: PathBuf::from(r"D:\"),
            filename: "b.png".to_owned(),
            file_size: 30_000,
            modified_ts: 200,
            taken_ts: 200,
            width: 800,
            height: 600,
        };
        db.upsert_batch(&[r1, r2]).expect("upsert");
        assert_eq!(db.count(), 2);

        let tl = db.query_timeline(10);
        assert_eq!(tl[0].filename, "b.png");
        assert_eq!(tl[1].filename, "a.jpg");

        db.remove_path(Path::new(r"D:\b.png"));
        assert_eq!(db.count(), 1);
    }

    #[test]
    fn test_library_db_favorites() {
        let db = LibraryDb::open_in_memory().expect("open mem db");
        let p = Path::new(r"D:\fav.png");
        assert!(db.load_favorites().is_empty());
        db.set_favorite(p, true);
        assert!(db.load_favorites().contains(p));
        db.set_favorite(p, false);
        assert!(!db.load_favorites().contains(p));
    }
}
