//! The store on disk of one account link (review round, B08 and N01): this device's index, its hash cache and its 3D
//! captures' file lists, the other devices' indexes and read cursors, the copies here and the thumbnails' ledger. One SQLite
//! file with a small page cache (1 MB), so the service holds no index in memory: what it costs at rest is fixed, whatever
//! the number of pictures. Every row that names something personal (a file's path or name, a world, people) is SEALED:
//! XChaCha20-Poly1305 under a key the caller gives (the desktop derives it from the account's device key, itself kept sealed
//! by the system), its associated data the table and the row's key, so a row cannot be moved to another place. A store
//! opened with another key (a new device key: "Start again") is emptied: it is a cache of what the devices hold.
//!
//! What stays in clear, on purpose: pictures' ids (BLAKE3 of their bytes), sizes, when they were taken, change numbers.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
PRAGMA cache_size=-1024;
PRAGMA temp_store=FILE;
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS local(id BLOB PRIMARY KEY, seq INTEGER NOT NULL UNIQUE, kind INTEGER NOT NULL, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS tomb(id BLOB PRIMARY KEY, seq INTEGER NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS files(pkey BLOB PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS capfiles(hash BLOB NOT NULL, cap BLOB NOT NULL, data BLOB NOT NULL, PRIMARY KEY(hash, cap));
CREATE INDEX IF NOT EXISTS capfiles_cap ON capfiles(cap);
CREATE TABLE IF NOT EXISTS manifests(cap BLOB PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS made(id BLOB PRIMARY KEY, hash BLOB NOT NULL, size INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS made_hash ON made(hash);
CREATE TABLE IF NOT EXISTS remote(dev BLOB NOT NULL, staged INTEGER NOT NULL, id BLOB NOT NULL, taken INTEGER NOT NULL, bytes INTEGER NOT NULL, kind INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(dev, staged, id));
CREATE INDEX IF NOT EXISTS remote_id ON remote(staged, id);
CREATE INDEX IF NOT EXISTS remote_taken ON remote(staged, taken);
CREATE TABLE IF NOT EXISTS cursor(dev BLOB PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS copies(id BLOB PRIMARY KEY, kept INTEGER NOT NULL, place INTEGER NOT NULL, bytes INTEGER NOT NULL, seen INTEGER NOT NULL, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS thumbs(id BLOB PRIMARY KEY, size INTEGER NOT NULL, seen INTEGER NOT NULL);
-- The caches' clocks (MAX(seen)) and their least-recently-seen order read from an index, not a scan of the table (batch 1215).
CREATE INDEX IF NOT EXISTS thumbs_seen ON thumbs(seen);
CREATE INDEX IF NOT EXISTS copies_seen ON copies(seen);
CREATE TABLE IF NOT EXISTS staging(token BLOB PRIMARY KEY, data BLOB NOT NULL);
";

const TABLES: &[&str] = &["meta", "local", "tomb", "files", "capfiles", "manifests", "made", "remote", "cursor", "copies", "thumbs", "staging"];

pub struct Db {
    conn: Mutex<Connection>,
    cipher: XChaCha20Poly1305,
}

fn io(e: rusqlite::Error) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

impl Db {
    /// The store at `path` (made if missing) sealed under `key`; another key than the one it was made with empties it.
    pub fn open(path: &Path, key: &[u8; 32]) -> std::io::Result<Db> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::with(Connection::open(path).map_err(io)?, key)
    }

    /// A store in memory (tests).
    pub fn in_memory(key: &[u8; 32]) -> Db {
        Self::with(Connection::open_in_memory().expect("sqlite in memory"), key).expect("schema")
    }

    fn with(conn: Connection, key: &[u8; 32]) -> std::io::Result<Db> {
        conn.execute_batch(SCHEMA).map_err(io)?;
        let db = Db { conn: Mutex::new(conn), cipher: XChaCha20Poly1305::new(key.into()) };
        let check: Option<Vec<u8>> = db.lock().query_row("SELECT v FROM meta WHERE k='check'", [], |r| r.get(0)).ok();
        match check {
            Some(c) if db.unseal("meta", b"check", &c).as_deref() == Some(b"orbiters-pictures") => {}
            Some(_) => {
                // Made with another key: nothing in it can be read any more. Emptied, then marked with this key.
                let conn = db.lock();
                for t in TABLES {
                    conn.execute(&format!("DELETE FROM {t}"), []).map_err(io)?;
                }
                drop(conn);
                db.mark()?;
            }
            None => db.mark()?,
        }
        Ok(db)
    }

    fn mark(&self) -> std::io::Result<()> {
        let v = self.seal("meta", b"check", b"orbiters-pictures");
        self.lock().execute("INSERT OR REPLACE INTO meta(k, v) VALUES('check', ?1)", [v]).map_err(io)?;
        Ok(())
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn aad(table: &str, key: &[u8]) -> Vec<u8> {
        let mut a = b"orbiters-pictures 2026-12-01 row\0".to_vec();
        a.extend_from_slice(table.as_bytes());
        a.push(0);
        a.extend_from_slice(key);
        a
    }

    /// `plain` sealed for the row `key` of `table`: a random nonce, then the ciphertext.
    pub fn seal(&self, table: &str, key: &[u8], plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let aad = Self::aad(table, key);
        let ct = self.cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &aad }).unwrap_or_default();
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        out
    }

    /// What [`Db::seal`] sealed for that row; `None` for anything else (another row's, another key's, damaged).
    pub fn unseal(&self, table: &str, key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < 24 + 16 {
            return None;
        }
        let aad = Self::aad(table, key);
        self.cipher.decrypt(XNonce::from_slice(&data[..24]), Payload { msg: &data[24..], aad: &aad }).ok()
    }

    pub fn meta_u64(&self, k: &str) -> Option<u64> {
        let v: Vec<u8> = self.lock().query_row("SELECT v FROM meta WHERE k=?1", [k], |r| r.get(0)).ok()?;
        Some(u64::from_le_bytes(v.get(..8)?.try_into().ok()?))
    }

    pub fn set_meta_u64(&self, conn: &Connection, k: &str, v: u64) -> std::io::Result<()> {
        conn.execute("INSERT OR REPLACE INTO meta(k, v) VALUES(?1, ?2)", rusqlite::params![k, v.to_le_bytes().to_vec()]).map_err(io)?;
        Ok(())
    }

    /// A keyed name for a path (the hash cache's rows): the path itself is not kept in clear.
    pub fn path_key(&self, path: &Path) -> [u8; 32] {
        let mut h = blake3::Hasher::new_derive_key("orbiters-pictures 2026-12-01 path key");
        h.update(&self.seal_key_digest());
        h.update(path.as_os_str().as_encoded_bytes());
        *h.finalize().as_bytes()
    }

    fn seal_key_digest(&self) -> [u8; 32] {
        // A value only this key gives, for keying names (the check row's plaintext under a fixed nonce is not used: the
        // cipher's own output on a fixed input is).
        let out = self.cipher.encrypt(XNonce::from_slice(&[0u8; 24]), Payload { msg: &[0u8; 32], aad: b"orbiters-pictures path key" }).unwrap_or_default();
        *blake3::hash(&out).as_bytes()
    }

    /// The memory SQLite holds now, all stores of the process together (measurements).
    pub fn sqlite_memory() -> i64 {
        // SAFETY: a plain counter read of SQLite's allocator.
        unsafe { rusqlite::ffi::sqlite3_memory_used() }
    }
}

pub(crate) fn err(e: rusqlite::Error) -> std::io::Error {
    io(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_sealed_bound_to_their_place_and_another_key_empties_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.db");
        let db = Db::open(&path, &[1; 32]).unwrap();
        let sealed = db.seal("local", b"id1", b"VRChat_secret_name.png");
        assert!(!sealed.windows(6).any(|w| w == b"VRChat"));
        assert_eq!(db.unseal("local", b"id1", &sealed).as_deref(), Some(&b"VRChat_secret_name.png"[..]));
        assert_eq!(db.unseal("local", b"id2", &sealed), None, "another row");
        assert_eq!(db.unseal("remote", b"id1", &sealed), None, "another table");
        db.lock().execute("INSERT INTO thumbs(id, size, seen) VALUES(x'01', 1, 1)", []).unwrap();
        drop(db);
        let again = Db::open(&path, &[1; 32]).unwrap();
        assert_eq!(again.lock().query_row("SELECT COUNT(*) FROM thumbs", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        drop(again);
        let other = Db::open(&path, &[2; 32]).unwrap();
        assert_eq!(other.lock().query_row("SELECT COUNT(*) FROM thumbs", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_ne!(other.path_key(Path::new("a")), Db::in_memory(&[1; 32]).path_key(Path::new("a")));
    }
}
