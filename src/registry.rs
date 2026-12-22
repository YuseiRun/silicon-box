use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmRecord {
    pub id: i64,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extraction {
    pub id: i64,
    pub path: String,
    pub dest: String,
    pub success: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRecord {
    pub id: i64,
    pub name: String,
}

impl VmRecord {
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }
}

/// Small SQLite-backed VM registry and settings store.
pub struct Registry {
    conn: Connection,
}

impl Registry {
    pub fn open() -> rusqlite::Result<Self> {
        Self::open_at(&default_path())
    }

    pub fn open_at(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS vms (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 path TEXT NOT NULL UNIQUE,
                 created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS extractions (
                 id INTEGER PRIMARY KEY,
                 vm_path TEXT NOT NULL,
                 path TEXT NOT NULL,
                 dest TEXT NOT NULL,
                 success INTEGER NOT NULL,
                 created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS profiles (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS profile_settings (
                 profile_id INTEGER NOT NULL,
                 key TEXT NOT NULL,
                 value TEXT NOT NULL,
                 PRIMARY KEY (profile_id, key)
             );",
        )?;
        Ok(Self { conn })
    }

    pub fn add_vm(&self, name: &str, path: &Path) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO vms (name, path) VALUES (?1, ?2)
             ON CONFLICT(path) DO UPDATE SET name = excluded.name",
            params![name, path.to_string_lossy()],
        )?;
        Ok(())
    }

    pub fn rename_vm(&self, id: i64, name: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE vms SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }

    pub fn relink_vm(&self, id: i64, path: &Path) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE vms SET path = ?1 WHERE id = ?2",
            params![path.to_string_lossy(), id],
        )?;
        Ok(())
    }

    pub fn remove_vm(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM vms WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn vms(&self) -> rusqlite::Result<Vec<VmRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, path FROM vms ORDER BY name COLLATE NOCASE")?;
        let rows = stmt.query_map([], |row| {
            Ok(VmRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                path: PathBuf::from(row.get::<_, String>(2)?),
            })
        })?;
        rows.collect()
    }

    pub fn add_extraction(
        &self,
        vm_path: &Path,
        path: &str,
        dest: &str,
        success: bool,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO extractions (vm_path, path, dest, success) VALUES (?1, ?2, ?3, ?4)",
            params![vm_path.to_string_lossy(), path, dest, success as i64],
        )?;
        Ok(())
    }

    pub fn extractions(&self, vm_path: &Path) -> rusqlite::Result<Vec<Extraction>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, dest, success FROM extractions
             WHERE vm_path = ?1 ORDER BY id DESC LIMIT 25",
        )?;
        let rows = stmt.query_map(params![vm_path.to_string_lossy()], |row| {
            Ok(Extraction {
                id: row.get(0)?,
                path: row.get(1)?,
                dest: row.get(2)?,
                success: row.get::<_, i64>(3)? != 0,
            })
        })?;
        rows.collect()
    }

    pub fn remove_extraction(&self, id: i64) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM extractions WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn remove_setting(&self, key: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn profiles(&self) -> rusqlite::Result<Vec<ProfileRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM profiles ORDER BY name COLLATE NOCASE")?;
        let rows = stmt.query_map([], |row| {
            Ok(ProfileRecord {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_profile(&self, name: &str) -> rusqlite::Result<i64> {
        self.conn
            .execute("INSERT INTO profiles (name) VALUES (?1)", params![name])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn remove_profile(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM profile_settings WHERE profile_id = ?1",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Profile id whose name matches case-insensitively.
    pub fn profile_id_by_name(&self, name: &str) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT id FROM profiles WHERE name = ?1 COLLATE NOCASE",
                params![name.trim()],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn profile_setting(&self, id: i64, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM profile_settings WHERE profile_id = ?1 AND key = ?2",
                params![id, key],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn set_profile_setting(&self, id: i64, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO profile_settings (profile_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(profile_id, key) DO UPDATE SET value = excluded.value",
            params![id, key, value],
        )?;
        Ok(())
    }

    pub fn clear_profile_settings(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM profile_settings WHERE profile_id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Copy every stored default from a scope (`None` = Generic Default)
    /// into a profile, replacing what the profile had.
    pub fn copy_settings_to_profile(
        &self,
        from: Option<i64>,
        to: i64,
        keys: &[&str],
    ) -> rusqlite::Result<()> {
        self.clear_profile_settings(to)?;
        for key in keys {
            let value = match from {
                Some(id) => self.profile_setting(id, key),
                None => self.setting(key),
            };
            if let Some(value) = value {
                self.set_profile_setting(to, key, &value)?;
            }
        }
        Ok(())
    }

    pub fn vim_mode(&self) -> bool {
        self.setting("vim_mode")
            .map(|value| value == "1")
            .unwrap_or(false)
    }

    pub fn set_vim_mode(&self, on: bool) -> rusqlite::Result<()> {
        self.set_setting("vim_mode", if on { "1" } else { "0" })
    }

    /// Configured ISO folder; None means the app default.
    pub fn iso_dir(&self) -> Option<PathBuf> {
        self.setting("iso_dir")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// The ISO that was swapped out and not dealt with yet.
    pub fn iso_old(&self) -> Option<PathBuf> {
        self.setting("iso_old")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    pub fn set_iso_old(&self, path: Option<&Path>) -> rusqlite::Result<()> {
        match path {
            Some(path) => self.set_setting("iso_old", &path.to_string_lossy()),
            None => self.remove_setting("iso_old"),
        }
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("silicon-box").join("registry.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_removes_vms() {
        let path =
            std::env::temp_dir().join(format!("silicon-box-registry-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let registry = Registry::open_at(&path).unwrap();

        registry
            .add_vm("test-vm", Path::new("/tmp/test-vm.qcow2"))
            .unwrap();
        registry
            .add_vm("other", Path::new("/tmp/other.qcow2"))
            .unwrap();
        // same path updates the name instead of duplicating
        registry
            .add_vm("renamed", Path::new("/tmp/test-vm.qcow2"))
            .unwrap();

        let vms = registry.vms().unwrap();
        assert_eq!(vms.len(), 2);
        assert!(vms.iter().any(|vm| vm.name == "renamed"));

        registry.remove_vm(vms[0].id).unwrap();
        assert_eq!(registry.vms().unwrap().len(), 1);

        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn stores_extractions() {
        let path =
            std::env::temp_dir().join(format!("silicon-box-extract-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let registry = Registry::open_at(&path).unwrap();
        let vm = std::path::Path::new("/tmp/vm.qcow2");

        registry
            .add_extraction(vm, "/home/opencode/project", "extracted", true)
            .unwrap();
        registry
            .add_extraction(vm, "/home/opencode/broken", "out", false)
            .unwrap();
        registry
            .add_extraction(std::path::Path::new("/tmp/other.qcow2"), "/x", "y", true)
            .unwrap();

        let history = registry.extractions(vm).unwrap();
        assert_eq!(history.len(), 2);
        // newest first
        assert_eq!(history[0].path, "/home/opencode/broken");
        assert!(!history[0].success);
        assert!(history[1].success);

        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn stores_profiles() {
        let path =
            std::env::temp_dir().join(format!("silicon-box-profiles-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let registry = Registry::open_at(&path).unwrap();

        registry.set_setting("default_disk", "10").unwrap();
        let rust = registry.add_profile("Rust (min)").unwrap();
        let java = registry.add_profile("Java (min)").unwrap();
        assert_eq!(registry.profiles().unwrap().len(), 2);
        assert_eq!(registry.profile_id_by_name("rust (MIN)"), Some(rust));

        registry
            .copy_settings_to_profile(None, rust, &["default_disk"])
            .unwrap();
        registry
            .set_profile_setting(rust, "default_ram", "4")
            .unwrap();
        assert_eq!(
            registry.profile_setting(rust, "default_disk"),
            Some("10".into())
        );
        assert_eq!(
            registry.profile_setting(rust, "default_ram"),
            Some("4".into())
        );
        assert_eq!(registry.profile_setting(java, "default_disk"), None);

        registry.remove_profile(rust).unwrap();
        assert_eq!(registry.profiles().unwrap().len(), 1);
        assert_eq!(registry.profile_setting(rust, "default_disk"), None);

        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn stores_settings() {
        let path =
            std::env::temp_dir().join(format!("silicon-box-settings-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let registry = Registry::open_at(&path).unwrap();

        assert!(!registry.vim_mode());
        registry.set_vim_mode(true).unwrap();
        assert!(registry.vim_mode());

        assert_eq!(registry.iso_dir(), None);
        registry.set_setting("iso_dir", "/tmp/isos").unwrap();
        assert_eq!(registry.iso_dir(), Some(PathBuf::from("/tmp/isos")));
        registry.remove_setting("iso_dir").unwrap();
        assert_eq!(registry.iso_dir(), None);

        let old = Path::new("/tmp/archlinux-x86_64.iso.old-2026.12.22");
        assert_eq!(registry.iso_old(), None);
        registry.set_iso_old(Some(old)).unwrap();
        assert_eq!(registry.iso_old(), Some(old.to_path_buf()));
        registry.set_iso_old(None).unwrap();
        assert_eq!(registry.iso_old(), None);

        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }
}
