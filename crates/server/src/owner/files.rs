//! Owner-only file access: the "edit the site while it is running" half of the
//! console.
//!
//! Everything is confined to the repository root, every write is preceded by a
//! backup, and paths that hold credentials are refused outright. The vault is
//! not a general filesystem API: it is a guarded window onto one checkout.

use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

/// Largest file the console will show or accept.
const MAX_READ_BYTES: u64 = 400 * 1024;
/// Largest write accepted from the console.
const MAX_WRITE_BYTES: usize = 400 * 1024;
/// Directory under the root that keeps the pre-edit copies.
const BACKUP_DIR: &str = ".owner_backups";

/// Paths the console must never touch, whatever the owner asks for.
const DENIED_NAMES: [&str; 12] = [
    ".env",
    ".git",
    ".ssh",
    "node_modules",
    "target",
    ".owner_backups",
    ".openhands",
    "id_rsa",
    "id_ed25519",
    ".npmrc",
    ".pypirc",
    "secrets",
];

const DENIED_EXTENSIONS: [&str; 6] = ["pem", "key", "p12", "pfx", "keystore", "jks"];

/// Repository checkout the console may edit.
#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
    enabled: bool,
}

impl Vault {
    /// `FORGE_OWNER_ROOT` wins, otherwise the directory the server runs from.
    /// Editing is on by default; `OWNER_CODE_EDIT=0` turns it off.
    pub fn from_env() -> Self {
        let root = std::env::var("FORGE_OWNER_ROOT")
            .map(PathBuf::from)
            .or_else(|_| std::env::current_dir().map_err(|_| std::env::VarError::NotPresent))
            .unwrap_or_else(|_| PathBuf::from("."));
        let root = root.canonicalize().unwrap_or(root);
        let enabled = std::env::var("OWNER_CODE_EDIT")
            .map(|value| !matches!(value.trim(), "0" | "false" | "no" | "off"))
            .unwrap_or(true);
        Self { root, enabled }
    }

    #[cfg(test)]
    pub fn at(root: PathBuf) -> Self {
        Self {
            root,
            enabled: true,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a client-supplied relative path, refusing anything that escapes
    /// the root or lands on the deny list.
    fn resolve(&self, raw: &str) -> Result<PathBuf, String> {
        if !self.enabled {
            return Err("Редактирование кода выключено на этом сервере".into());
        }
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("Путь не указан".into());
        }
        let relative = Path::new(raw);
        if relative.is_absolute() {
            return Err("Путь должен быть относительным".into());
        }
        for component in relative.components() {
            match component {
                Component::ParentDir => {
                    return Err("Путь не может выходить за пределы проекта".into())
                }
                Component::Prefix(_) | Component::RootDir => {
                    return Err("Путь должен быть относительным".into())
                }
                _ => {}
            }
        }

        for part in relative.components() {
            let name = part.as_os_str().to_string_lossy().to_lowercase();
            if DENIED_NAMES.iter().any(|denied| name == *denied) {
                return Err(format!("«{name}» закрыт для редактирования"));
            }
            if let Some(extension) = Path::new(&name).extension().and_then(|ext| ext.to_str()) {
                if DENIED_EXTENSIONS.contains(&extension) {
                    return Err(format!("Файлы .{extension} не редактируются"));
                }
            }
        }

        let joined = self.root.join(relative);
        // `canonicalize` follows symlinks, so a link pointing outside the root
        // is caught here rather than after the write.
        let resolved = if joined.exists() {
            joined
                .canonicalize()
                .map_err(|error| format!("Не удалось открыть путь: {error}"))?
        } else {
            let parent = joined
                .parent()
                .ok_or_else(|| "Некорректный путь".to_string())?;
            let parent = parent
                .canonicalize()
                .map_err(|_| "Каталог не существует".to_string())?;
            parent.join(joined.file_name().unwrap_or_default())
        };
        if !resolved.starts_with(&self.root) {
            return Err("Путь не может выходить за пределы проекта".into());
        }
        Ok(resolved)
    }

    fn display_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// Directory listing, or `kind: file` when `path` points at a file.
    pub fn list(&self, path: &str) -> Result<Value, String> {
        let path = if path.trim().is_empty() { "." } else { path };
        let resolved = self.resolve(path)?;
        if resolved.is_file() {
            return Ok(json!({"path": self.display_path(&resolved), "kind": "file"}));
        }
        let mut entries = Vec::new();
        let reader = std::fs::read_dir(&resolved)
            .map_err(|error| format!("Не удалось прочитать каталог: {error}"))?;
        for entry in reader.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if DENIED_NAMES.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            let meta = entry.metadata().ok();
            entries.push(json!({
                "name": name,
                "dir": meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
            }));
        }
        entries.sort_by(|a, b| {
            b["dir"]
                .as_bool()
                .cmp(&a["dir"].as_bool())
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });
        Ok(json!({
            "path": self.display_path(&resolved),
            "kind": "dir",
            "entries": entries,
        }))
    }

    pub fn read(&self, path: &str) -> Result<Value, String> {
        let resolved = self.resolve(path)?;
        let meta =
            std::fs::metadata(&resolved).map_err(|error| format!("Нет такого файла: {error}"))?;
        if meta.is_dir() {
            return Err("Это каталог".into());
        }
        if meta.len() > MAX_READ_BYTES {
            return Err(format!(
                "Файл больше {} КБ — откройте его в редакторе",
                MAX_READ_BYTES / 1024
            ));
        }
        let content = std::fs::read_to_string(&resolved)
            .map_err(|_| "Файл не является текстом UTF-8".to_string())?;
        Ok(json!({
            "path": self.display_path(&resolved),
            "size": meta.len(),
            "content": content,
        }))
    }

    /// Write `content`, keeping the previous version in `.owner_backups`.
    pub fn write(&self, path: &str, content: &str) -> Result<Value, String> {
        if content.len() > MAX_WRITE_BYTES {
            return Err("Слишком большой файл".into());
        }
        let resolved = self.resolve(path)?;
        if resolved.is_dir() {
            return Err("Это каталог".into());
        }
        let backup = if resolved.exists() {
            Some(self.backup(&resolved)?)
        } else {
            None
        };
        if let Some(parent) = resolved.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("Не удалось создать каталог: {error}"))?;
        }
        std::fs::write(&resolved, content)
            .map_err(|error| format!("Не удалось записать файл: {error}"))?;
        Ok(json!({
            "path": self.display_path(&resolved),
            "bytes": content.len(),
            "backup": backup,
        }))
    }

    /// Replace the first occurrence of `search` with `replace`.
    pub fn patch(&self, path: &str, search: &str, replace: &str) -> Result<Value, String> {
        if search.is_empty() {
            return Err("Нечего заменять".into());
        }
        let current = self.read(path)?;
        let content = current["content"].as_str().unwrap_or_default().to_string();
        let Some(index) = content.find(search) else {
            return Err("Строка для замены не найдена".into());
        };
        let mut updated = String::with_capacity(content.len() + replace.len());
        updated.push_str(&content[..index]);
        updated.push_str(replace);
        updated.push_str(&content[index + search.len()..]);
        let mut result = self.write(path, &updated)?;
        result["replaced_at"] = json!(index);
        Ok(result)
    }

    fn backup(&self, file: &Path) -> Result<String, String> {
        let id = chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let dir = self.root.join(BACKUP_DIR).join(&id);
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("Не удалось сделать бэкап: {error}"))?;
        let content =
            std::fs::read(file).map_err(|error| format!("Не удалось прочитать файл: {error}"))?;
        std::fs::write(dir.join("content"), content)
            .map_err(|error| format!("Не удалось сделать бэкап: {error}"))?;
        let meta = json!({
            "path": self.display_path(file),
            "saved_at": chrono::Utc::now().to_rfc3339(),
        });
        std::fs::write(dir.join("meta.json"), meta.to_string())
            .map_err(|error| format!("Не удалось сделать бэкап: {error}"))?;
        Ok(id)
    }

    /// Backups, newest first.
    pub fn backups(&self) -> Result<Value, String> {
        let dir = self.root.join(BACKUP_DIR);
        if !dir.exists() {
            return Ok(json!({"backups": []}));
        }
        let mut items = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .map_err(|error| error.to_string())?
            .flatten()
        {
            let id = entry.file_name().to_string_lossy().to_string();
            let Ok(raw) = std::fs::read_to_string(entry.path().join("meta.json")) else {
                continue;
            };
            let Ok(meta) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            items.push(json!({
                "id": id,
                "path": meta["path"],
                "saved_at": meta["saved_at"],
            }));
        }
        items.sort_by(|a, b| b["id"].as_str().cmp(&a["id"].as_str()));
        items.truncate(50);
        Ok(json!({"backups": items}))
    }

    /// Put a backup back where it came from.
    pub fn restore(&self, backup_id: &str) -> Result<Value, String> {
        if backup_id.is_empty()
            || !backup_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("Некорректный идентификатор бэкапа".into());
        }
        let dir = self.root.join(BACKUP_DIR).join(backup_id);
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("meta.json")).map_err(|_| "Бэкап не найден")?,
        )
        .map_err(|_| "Бэкап повреждён")?;
        let path = meta["path"].as_str().ok_or("Бэкап повреждён")?.to_string();
        let content = std::fs::read_to_string(dir.join("content"))
            .map_err(|_| "Содержимое бэкапа не найдено")?;
        let written = self.write(&path, &content)?;
        Ok(json!({"restored": path, "write": written}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal stand-in for `tempfile`, so the crate keeps its dependency list.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            use std::time::{SystemTime, UNIX_EPOCH};
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let path =
                std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn vault() -> (TempDir, Vault) {
        let dir = TempDir::new("owner-vault");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/app.js"), "console.log(1)").unwrap();
        let vault = Vault::at(dir.path().canonicalize().unwrap());
        (dir, vault)
    }

    #[test]
    fn a_relative_path_inside_the_root_is_allowed() {
        let (_dir, vault) = vault();
        let read = vault.read("src/app.js").expect("readable");
        assert_eq!(read["content"], "console.log(1)");
    }

    #[test]
    fn parent_traversal_is_refused() {
        let (_dir, vault) = vault();
        assert!(vault.read("../etc/passwd").is_err());
        assert!(vault.write("../../tmp/evil", "x").is_err());
    }

    #[test]
    fn absolute_paths_are_refused() {
        let (_dir, vault) = vault();
        assert!(vault.read("/etc/passwd").is_err());
    }

    #[test]
    fn credential_files_are_refused() {
        let (dir, vault) = vault();
        std::fs::write(dir.path().join(".env"), "SECRET=1").unwrap();
        assert!(vault.read(".env").is_err());
        std::fs::write(dir.path().join("server.pem"), "key").unwrap();
        assert!(vault.read("server.pem").is_err());
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        assert!(vault.list(".git").is_err());
    }

    #[test]
    fn writing_keeps_the_previous_version() {
        let (_dir, vault) = vault();
        let written = vault
            .write("src/app.js", "console.log(2)")
            .expect("written");
        let backup = written["backup"].as_str().expect("backup id").to_string();
        assert_eq!(
            vault.read("src/app.js").unwrap()["content"],
            "console.log(2)"
        );

        vault.restore(&backup).expect("restored");
        assert_eq!(
            vault.read("src/app.js").unwrap()["content"],
            "console.log(1)"
        );
    }

    #[test]
    fn a_new_file_has_no_backup() {
        let (_dir, vault) = vault();
        let written = vault.write("src/new.js", "x").expect("written");
        assert!(written["backup"].is_null());
    }

    #[test]
    fn patch_replaces_only_the_first_occurrence() {
        let (_dir, vault) = vault();
        let result = vault
            .patch("src/app.js", "console", "window.console")
            .expect("patched");
        assert_eq!(result["replaced_at"], 0);
        assert_eq!(
            vault.read("src/app.js").unwrap()["content"],
            "window.console.log(1)"
        );
    }

    #[test]
    fn patch_without_a_match_is_refused() {
        let (_dir, vault) = vault();
        assert!(vault.patch("src/app.js", "missing", "x").is_err());
    }

    #[test]
    fn listing_hides_git_and_backups() {
        let (_dir, vault) = vault();
        std::fs::create_dir_all(vault.root().join(".git")).unwrap();
        let listing = vault.list("").expect("listed");
        let names: Vec<&str> = listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        assert!(!names.contains(&".git"));
        assert!(names.contains(&"src"));
    }

    #[test]
    fn a_disabled_vault_refuses_everything() {
        let (_dir, mut vault) = vault();
        vault.enabled = false;
        assert!(vault.read("src/app.js").is_err());
    }
}
