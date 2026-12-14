//! Password-protected backups of the files Pebrel owns in its data directory.
//!
//! This module deliberately does not discover files by walking the user's home
//! directory. The allowlist below is the security boundary for both export and
//! import. SSH key material and backup/sync storage passwords are never read or
//! written here; AI provider credentials are only included inside the encrypted
//! archive when the user explicitly selects `BackupCategory::AiProviders`.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use serde::{Deserialize, Serialize};

mod media;
mod providers;
pub(crate) mod recovery;

const MAGIC: &[u8; 8] = b"PEBRBAK1";
const ARCHIVE_VERSION: u32 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackupCategory {
    Appearance,
    BackgroundMedia,
    Config,
    Ssh,
    Sync,
    AiProviders,
    Assistant,
    Session,
    DirectoryHistory,
    CommandHistory,
    Fonts,
}

// `pub`（而非 pub(crate)）：作为 `EventType::NebulaBackupRemote` 的字段随
// 公有枚举可达；bin crate 里只为消除 private-interfaces 告警。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSelection {
    pub appearance: bool,
    #[serde(default)]
    pub background_media: bool,
    pub config: bool,
    pub ssh: bool,
    pub sync: bool,
    #[serde(default)]
    pub ai_providers: bool,
    pub assistant: bool,
    pub session: bool,
    pub directory_history: bool,
    pub command_history: bool,
    pub fonts: bool,
}

impl Default for BackupSelection {
    fn default() -> Self {
        Self {
            appearance: true,
            background_media: false,
            config: false,
            ssh: false,
            sync: false,
            ai_providers: false,
            assistant: false,
            session: false,
            directory_history: false,
            command_history: false,
            fonts: false,
        }
    }
}

impl BackupSelection {
    pub(crate) fn all() -> Self {
        Self {
            appearance: true,
            background_media: true,
            config: true,
            ssh: true,
            sync: true,
            ai_providers: true,
            assistant: true,
            session: true,
            directory_history: true,
            command_history: true,
            fonts: true,
        }
    }

    pub(crate) fn recommended() -> Self {
        Self::from_categories([
            BackupCategory::Appearance,
            BackupCategory::BackgroundMedia,
            BackupCategory::Config,
            BackupCategory::AiProviders,
            BackupCategory::Assistant,
            BackupCategory::Ssh,
            BackupCategory::Session,
        ])
    }

    pub(crate) fn is_empty(self) -> bool {
        self.categories().next().is_none()
    }

    pub(crate) fn set(&mut self, category: BackupCategory, enabled: bool) {
        *match category {
            BackupCategory::Appearance => &mut self.appearance,
            BackupCategory::BackgroundMedia => &mut self.background_media,
            BackupCategory::Config => &mut self.config,
            BackupCategory::Ssh => &mut self.ssh,
            BackupCategory::Sync => &mut self.sync,
            BackupCategory::AiProviders => &mut self.ai_providers,
            BackupCategory::Assistant => &mut self.assistant,
            BackupCategory::Session => &mut self.session,
            BackupCategory::DirectoryHistory => &mut self.directory_history,
            BackupCategory::CommandHistory => &mut self.command_history,
            BackupCategory::Fonts => &mut self.fonts,
        } = enabled;
    }

    pub(crate) fn from_categories(categories: impl IntoIterator<Item = BackupCategory>) -> Self {
        let mut selection = Self { appearance: false, ..Self::default() };
        for category in categories {
            selection.set(category, true);
        }
        selection
    }

    pub(crate) fn categories(self) -> impl Iterator<Item = BackupCategory> {
        [
            (self.appearance, BackupCategory::Appearance),
            (self.background_media, BackupCategory::BackgroundMedia),
            (self.config, BackupCategory::Config),
            (self.ssh, BackupCategory::Ssh),
            (self.sync, BackupCategory::Sync),
            (self.ai_providers, BackupCategory::AiProviders),
            (self.assistant, BackupCategory::Assistant),
            (self.session, BackupCategory::Session),
            (self.directory_history, BackupCategory::DirectoryHistory),
            (self.command_history, BackupCategory::CommandHistory),
            (self.fonts, BackupCategory::Fonts),
        ]
        .into_iter()
        .filter_map(|(selected, category)| selected.then_some(category))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupEntry {
    pub category: BackupCategory,
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupManifest {
    pub version: u32,
    pub categories: Vec<BackupCategory>,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupArchive {
    pub manifest: BackupManifest,
    pub entries: Vec<BackupEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct CategorySummary {
    pub category: BackupCategory,
    pub files: usize,
    pub bytes: u64,
}

impl BackupArchive {
    pub(crate) fn summary(&self) -> Vec<CategorySummary> {
        self.manifest
            .categories
            .iter()
            .map(|category| {
                let entries = self.entries.iter().filter(|entry| {
                    entry.category == *category && !media::is_virtual_entry(&entry.name)
                });
                let (files, bytes) = entries.fold((0, 0), |(files, bytes), entry| {
                    (files + 1, bytes + entry.bytes.len() as u64)
                });
                CategorySummary { category: *category, files, bytes }
            })
            .collect()
    }
}

fn validate_passphrase(passphrase: &str) -> Result<(), String> {
    (passphrase.chars().count() >= 8)
        .then_some(())
        .ok_or_else(|| "backup passphrase must be at least 8 characters".to_owned())
}

fn derive_key(passphrase: &str, salt: &[u8]) -> Result<[u8; KEY_LEN], String> {
    let params = argon2::Params::new(19_456, 2, 1, Some(KEY_LEN))
        .map_err(|error| format!("argon2 parameters: {error}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0; KEY_LEN];
    argon
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|error| format!("argon2: {error}"))?;
    Ok(key)
}

/// Serialize and encrypt an archive as `PEBRBAK1 | salt | nonce | ciphertext`.
pub(crate) fn seal(archive: &BackupArchive, passphrase: &str) -> Result<Vec<u8>, String> {
    validate_passphrase(passphrase)?;
    if archive.manifest.version != ARCHIVE_VERSION {
        return Err("unsupported backup archive version".to_owned());
    }
    validate_archive(archive)?;
    let plaintext =
        serde_json::to_vec(archive).map_err(|error| format!("serialize backup: {error}"))?;
    encrypt_bytes(&plaintext, passphrase)
}

fn encrypt_bytes(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    validate_passphrase(passphrase)?;
    let mut salt = [0; SALT_LEN];
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut salt).map_err(|error| format!("random salt: {error}"))?;
    getrandom::fill(&mut nonce).map_err(|error| format!("random nonce: {error}"))?;
    let key = zeroize::Zeroizing::new(derive_key(passphrase, &salt)?);
    let ciphertext = Aes256Gcm::new((&*key).into())
        .encrypt(
            &Nonce::try_from(&nonce[..]).map_err(|_| "invalid backup nonce".to_owned())?,
            Payload { msg: plaintext, aad: MAGIC },
        )
        .map_err(|_| "backup encryption failed".to_owned())?;
    let mut output = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ciphertext.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

/// Authenticate, decrypt, deserialize, and validate a complete archive.
pub(crate) fn open(packet: &[u8], passphrase: &str) -> Result<BackupArchive, String> {
    let plaintext = decrypt_bytes(packet, passphrase)?;
    let archive: BackupArchive = serde_json::from_slice(&plaintext)
        .map_err(|error| format!("invalid backup archive: {error}"))?;
    validate_archive(&archive)?;
    Ok(archive)
}

fn decrypt_bytes(packet: &[u8], passphrase: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    validate_passphrase(passphrase)?;
    let header_len = MAGIC.len() + SALT_LEN + NONCE_LEN;
    if packet.len() <= header_len || packet.get(..MAGIC.len()) != Some(MAGIC) {
        return Err("not a Pebrel encrypted backup or unsupported version".to_owned());
    }
    let salt = &packet[MAGIC.len()..MAGIC.len() + SALT_LEN];
    let nonce = &packet[MAGIC.len() + SALT_LEN..header_len];
    let key = zeroize::Zeroizing::new(derive_key(passphrase, salt)?);
    let plaintext = Aes256Gcm::new((&*key).into())
        .decrypt(
            &Nonce::try_from(nonce).map_err(|_| "invalid backup nonce".to_owned())?,
            Payload { msg: &packet[header_len..], aad: MAGIC },
        )
        .map_err(|_| "backup authentication failed".to_owned())?;
    Ok(zeroize::Zeroizing::new(plaintext))
}

pub(crate) fn collect(selection: BackupSelection) -> Result<BackupArchive, String> {
    collect_from_with_creds(
        crate::platform::dirs::data_dir(),
        selection,
        &providers::OsCredentialBackend,
    )
}

#[cfg(test)]
fn collect_from(root: &Path, selection: BackupSelection) -> Result<BackupArchive, String> {
    collect_from_with_creds(root, selection, &providers::OsCredentialBackend)
}

fn collect_from_with_creds(
    root: &Path,
    selection: BackupSelection,
    creds: &dyn providers::CredentialBackend,
) -> Result<BackupArchive, String> {
    let mut entries = Vec::new();
    for category in selection.categories() {
        match category {
            BackupCategory::Appearance => {
                add_file(root, category, "nebula_settings.txt", &mut entries, filter_settings)?;
                add_directory(root, category, "themes", &mut entries)?;
            },
            BackupCategory::BackgroundMedia => media::collect_media(root, &mut entries)?,
            BackupCategory::Config => {
                for name in [
                    "nebula.luau",
                    "nebula.lua",
                    "nebula.toml",
                    "nebula.yml",
                    "nebula.yaml",
                    "terminal_profiles.json",
                ] {
                    add_file(root, category, name, &mut entries, identity)?;
                }
                add_directory(root, category, "plugins", &mut entries)?;
                add_directory(root, category, "recipes", &mut entries)?;
            },
            BackupCategory::Ssh => add_sanitized_ssh(root, &mut entries)?,
            BackupCategory::Sync => {
                add_file(root, category, "nebula_sync.txt", &mut entries, identity)?
            },
            BackupCategory::AiProviders => {
                providers::collect_providers(root, creds, &mut entries)?;
            },
            BackupCategory::Assistant => {
                add_file(root, category, "nebula_assistant.txt", &mut entries, identity)?;
                add_file(root, category, "pebrel_ai_chats.json", &mut entries, identity)?;
                add_directory(root, category, "agent-detection", &mut entries)?;
            },
            BackupCategory::Session => {
                add_file(root, category, "session.json", &mut entries, identity)?
            },
            BackupCategory::DirectoryHistory => {
                add_file(root, category, "directory_history.json", &mut entries, identity)?
            },
            BackupCategory::CommandHistory => {
                for file_name in crate::nebula_history::history_file_names()
                    .into_iter()
                    .chain([crate::saved_commands::STORE_FILE])
                {
                    add_file(root, category, file_name, &mut entries, identity)?;
                }
            },
            BackupCategory::Fonts => add_directory(root, category, "fonts", &mut entries)?,
        }
    }
    Ok(BackupArchive {
        manifest: BackupManifest {
            version: ARCHIVE_VERSION,
            categories: selection.categories().collect(),
            device: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_default(),
        },
        entries,
    })
}

fn identity(bytes: Vec<u8>) -> Vec<u8> {
    bytes
}

fn filter_settings(bytes: Vec<u8>) -> Vec<u8> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| {
            // 尾部换行会被 `split` 解析成空记录；丢弃它可保证跨平台归档内容稳定。
            if line.is_empty() {
                return false;
            }
            let key = line.split(|byte| *byte == b'=').next().unwrap_or_default();
            let key = String::from_utf8_lossy(key).trim().to_ascii_lowercase();
            !key.starts_with("ssh_proxy_")
                && !matches!(key.as_str(), "pinned_hosts" | "saved_hosts" | "hidden_hosts")
        })
        .fold(Vec::new(), |mut output, line| {
            if !output.is_empty() {
                output.push(b'\n');
            }
            output.extend_from_slice(line);
            output
        })
}

fn add_file(
    root: &Path,
    category: BackupCategory,
    name: &str,
    entries: &mut Vec<BackupEntry>,
    transform: fn(Vec<u8>) -> Vec<u8>,
) -> Result<(), String> {
    let canonical = nebula_settings::canonical_data_file_name(name);
    let legacy = nebula_settings::legacy_data_file_name(canonical).unwrap_or(name);
    for candidate in [canonical, legacy] {
        match fs::read(root.join(candidate)) {
            Ok(bytes) => {
                entries.push(BackupEntry {
                    category,
                    name: canonical.to_owned(),
                    bytes: transform(bytes),
                });
                return Ok(());
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(format!("read backup file {candidate}: {error}")),
        }
        if canonical == legacy {
            break;
        }
    }
    Ok(())
}

fn add_sanitized_ssh(root: &Path, entries: &mut Vec<BackupEntry>) -> Result<(), String> {
    let path = root.join("ssh_profiles.json");
    let Ok(bytes) = fs::read(path) else { return Ok(()) };
    let mut value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid SSH profile file: {error}"))?;
    if let Some(profiles) = value.get_mut("profiles").and_then(serde_json::Value::as_array_mut) {
        for profile in profiles {
            if let Some(object) = profile.as_object_mut() {
                object.remove("private_keys");
                object.remove("proxy");
            }
        }
    }
    entries.push(BackupEntry {
        category: BackupCategory::Ssh,
        name: "ssh_profiles.json".to_owned(),
        bytes: serde_json::to_vec(&value)
            .map_err(|error| format!("serialize SSH profiles: {error}"))?,
    });
    Ok(())
}

fn add_directory(
    root: &Path,
    category: BackupCategory,
    subdir: &str,
    entries: &mut Vec<BackupEntry>,
) -> Result<(), String> {
    let dir = root.join(subdir);
    if !dir.is_dir() {
        return Ok(());
    }
    let mut stack = vec![dir];
    while let Some(directory) = stack.pop() {
        let mut items: Vec<PathBuf> = fs::read_dir(&directory)
            .map_err(|error| format!("read {subdir}: {error}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("read {subdir} entry: {error}"))?
            .into_iter()
            .map(|entry| entry.path())
            .collect();
        items.sort();
        for path in items {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(nebula_settings::is_migration_artifact)
            {
                continue;
            }
            let metadata = fs::symlink_metadata(&path)
                .map_err(|error| format!("{subdir} metadata: {error}"))?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                let name = path
                    .strip_prefix(root)
                    .map_err(|_| format!("{subdir} path escaped data directory"))?;
                entries.push(BackupEntry {
                    category,
                    name: name.to_string_lossy().replace('\\', "/"),
                    bytes: fs::read(path).map_err(|error| format!("read {subdir}: {error}"))?,
                });
            }
        }
    }
    Ok(())
}

fn is_virtual_entry(name: &str) -> bool {
    media::is_virtual_entry(name) || providers::is_virtual_entry(name)
}

/// Authenticate the complete encrypted packet before writing any entry.
pub(crate) fn restore(packet: &[u8], passphrase: &str) -> Result<(), String> {
    let archive = open(packet, passphrase)?;
    restore_to_with_creds(
        crate::platform::dirs::data_dir(),
        &archive,
        &providers::OsCredentialBackend,
    )
}

#[cfg(test)]
fn restore_to(root: &Path, archive: &BackupArchive) -> Result<(), String> {
    restore_to_with_creds(root, archive, &providers::OsCredentialBackend)
}

fn restore_to_with_creds(
    root: &Path,
    archive: &BackupArchive,
    creds: &dyn providers::CredentialBackend,
) -> Result<(), String> {
    validate_archive(archive)?;
    let disk_entries: Vec<&BackupEntry> =
        archive.entries.iter().filter(|entry| !is_virtual_entry(&entry.name)).collect();
    let paths = disk_entries
        .iter()
        .map(|entry| restore_path(root, &entry.name))
        .collect::<Result<Vec<_>, _>>()?;
    for (entry, path) in disk_entries.into_iter().zip(paths) {
        crate::atomic_file::write(&path, &entry.bytes)
            .map_err(|error| format!("restore {}: {error}", entry.name))?;
    }
    media::apply_manifest(root, archive)?;
    providers::restore_credentials(creds, archive)?;
    Ok(())
}

fn safe_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = Path::new(name);
    if name.is_empty()
        || path.is_absolute()
        || path.components().any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!("unsafe backup path: {name:?}"));
    }
    Ok(root.join(path))
}

fn restore_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = safe_path(root, name)?;
    let mut current = root.to_owned();
    for component in Path::new(name).components() {
        let Component::Normal(component) = component else { unreachable!() };
        current.push(component);
        if current == path {
            break;
        }
        if let Ok(metadata) = fs::symlink_metadata(&current) {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(format!("backup destination has unsafe parent: {}", current.display()));
            }
        }
    }
    Ok(path)
}

fn validate_archive(archive: &BackupArchive) -> Result<(), String> {
    if archive.manifest.version != ARCHIVE_VERSION {
        return Err("unsupported backup archive version".to_owned());
    }
    let categories: HashSet<_> = archive.manifest.categories.iter().copied().collect();
    if categories.len() != archive.manifest.categories.len() {
        return Err("duplicate backup category".to_owned());
    }
    let mut names = HashSet::new();
    for entry in &archive.entries {
        let canonical = entry.name.as_str();
        if !categories.contains(&entry.category) || !names.insert(canonical) {
            return Err("invalid or duplicate backup entry".to_owned());
        }
        safe_path(Path::new("."), &entry.name)?;
        let allowed = match entry.category {
            BackupCategory::Appearance => {
                (canonical == "pebrel_settings.txt"
                    && filter_settings(entry.bytes.clone()) == entry.bytes)
                    || (canonical.starts_with("themes/") && canonical.len() > "themes/".len())
            },
            BackupCategory::BackgroundMedia => media::validate_entry(canonical, &entry.bytes),
            BackupCategory::Config => {
                (matches!(
                    canonical,
                    "pebrel.luau"
                        | "pebrel.lua"
                        | "pebrel.toml"
                        | "pebrel.yml"
                        | "pebrel.yaml"
                        | "terminal_profiles.json"
                ) && (entry.name != "terminal_profiles.json"
                    || serde_json::from_slice::<serde_json::Value>(&entry.bytes).is_ok()))
                    || (canonical.starts_with("plugins/") && canonical.len() > "plugins/".len())
                    || (canonical.starts_with("recipes/") && canonical.len() > "recipes/".len())
            },
            BackupCategory::Ssh => {
                entry.name == "ssh_profiles.json" && ssh_is_sanitized(&entry.bytes)
            },
            BackupCategory::Sync => canonical == "pebrel_sync.txt",
            BackupCategory::AiProviders => providers::validate_entry(canonical, &entry.bytes),
            BackupCategory::Assistant => {
                canonical == "pebrel_assistant.txt"
                    || (canonical == "pebrel_ai_chats.json"
                        && serde_json::from_slice::<serde_json::Value>(&entry.bytes).is_ok())
                    || (canonical.starts_with("agent-detection/")
                        && canonical.len() > "agent-detection/".len())
            },
            BackupCategory::Session => entry.name == "session.json",
            BackupCategory::DirectoryHistory => entry.name == "directory_history.json",
            BackupCategory::CommandHistory => {
                crate::nebula_history::history_file_names().contains(&canonical)
                    || (canonical == crate::saved_commands::STORE_FILE
                        && crate::saved_commands::SavedCommands::from_bytes(
                            Path::new(canonical),
                            &entry.bytes,
                        )
                        .is_ok())
            },
            BackupCategory::Fonts => {
                entry.name.starts_with("fonts/") && entry.name.len() > "fonts/".len()
            },
        };
        if !allowed {
            return Err(format!("entry is not allowed in {:?}: {}", entry.category, entry.name));
        }
    }
    Ok(())
}

fn ssh_is_sanitized(bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else { return false };
    value.get("profiles").and_then(serde_json::Value::as_array).is_none_or(|profiles| {
        profiles.iter().all(|profile| {
            profile.as_object().is_none_or(|object| {
                !object.contains_key("private_keys") && !object.contains_key("proxy")
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;
    use tempfile::tempdir;

    #[derive(Default)]
    struct MemoryCredentials(RefCell<BTreeMap<String, Vec<u8>>>);

    impl providers::CredentialBackend for MemoryCredentials {
        fn load_secret(&self, target: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.borrow().get(target).cloned())
        }

        fn store_secret(&self, target: &str, bytes: &[u8]) -> Result<(), String> {
            self.0.borrow_mut().insert(target.to_owned(), bytes.to_vec());
            Ok(())
        }

        fn delete_secret(&self, target: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(target);
            Ok(())
        }
    }

    fn archive() -> BackupArchive {
        BackupArchive {
            manifest: BackupManifest {
                version: 1,
                categories: vec![BackupCategory::Appearance],
                device: String::new(),
            },
            entries: vec![BackupEntry {
                category: BackupCategory::Appearance,
                name: "pebrel_settings.txt".into(),
                bytes: b"theme=dark".to_vec(),
            }],
        }
    }

    #[test]
    fn defaults_only_select_appearance() {
        let selection = BackupSelection::default();
        assert_eq!(selection.categories().collect::<Vec<_>>(), vec![BackupCategory::Appearance]);
        assert!(!selection.is_empty());

        let empty = BackupSelection { appearance: false, ..selection };
        assert!(empty.is_empty());
    }

    #[test]
    fn old_backup_selection_json_deserializes_with_defaults() {
        let old_json = r#"{"appearance":true,"config":true,"ssh":false,"sync":false,"assistant":false,"session":false,"directory_history":false,"command_history":false,"fonts":false}"#;
        let parsed: BackupSelection = serde_json::from_str(old_json).unwrap();
        assert!(parsed.appearance);
        assert!(parsed.config);
        assert!(!parsed.background_media);
        assert!(!parsed.ai_providers);
    }

    #[test]
    fn roundtrip_and_wrong_password_fail() {
        let packet = seal(&archive(), "correct horse").unwrap();
        assert_eq!(&packet[..8], b"PEBRBAK1");
        assert_eq!(open(&packet, "correct horse").unwrap(), archive());
        assert!(open(&packet, "wrong horse").is_err());
    }

    #[test]
    fn archive_restores_current_file_names() {
        let original = archive();
        let packet = seal(&original, "correct horse").unwrap();
        let restored = open(&packet, "correct horse").unwrap();
        assert_eq!(restored, original);
        let directory = tempdir().unwrap();
        restore_to(directory.path(), &restored).unwrap();
        assert_eq!(fs::read(directory.path().join("pebrel_settings.txt")).unwrap(), b"theme=dark");
        assert!(!directory.path().join("nebula_settings.txt").exists());
    }

    #[test]
    fn duplicate_archive_names_are_rejected_before_writes() {
        let mut archive = archive();
        let mut duplicate = archive.entries[0].clone();
        duplicate.name = "pebrel_settings.txt".into();
        archive.entries.push(duplicate);
        let directory = tempdir().unwrap();
        assert!(restore_to(directory.path(), &archive).is_err());
        assert!(!directory.path().join("pebrel_settings.txt").exists());
    }

    #[test]
    fn collection_prefers_pebrel_files_and_ignores_migration_bookkeeping() {
        let directory = tempdir().unwrap();
        fs::write(directory.path().join("nebula_settings.txt"), "theme=old").unwrap();
        fs::write(directory.path().join("pebrel_settings.txt"), "theme=new").unwrap();
        fs::write(directory.path().join(".pebrel-migration-v1"), "complete").unwrap();
        fs::write(directory.path().join(".pebrel-migration.lock"), "").unwrap();
        let archive = collect_from(directory.path(), BackupSelection::default()).unwrap();
        assert_eq!(archive.entries.len(), 1);
        assert_eq!(archive.entries[0].name, "pebrel_settings.txt");
        assert_eq!(archive.entries[0].bytes, b"theme=new");
    }

    #[test]
    fn font_backups_exclude_files_left_by_an_interrupted_migration() {
        let directory = tempdir().unwrap();
        fs::create_dir(directory.path().join("fonts")).unwrap();
        fs::write(directory.path().join("fonts/regular.ttf"), b"font").unwrap();
        fs::write(directory.path().join("fonts/regular.pebrel-migrate-10-20-30.tmp"), b"partial")
            .unwrap();
        let archive = collect_from(
            directory.path(),
            BackupSelection { appearance: false, fonts: true, ..BackupSelection::default() },
        )
        .unwrap();
        assert_eq!(archive.entries.len(), 1);
        assert_eq!(archive.entries[0].name, "fonts/regular.ttf");
    }

    #[test]
    fn collection_filters_sensitive_settings_and_restore_is_atomic() {
        let directory = tempdir().unwrap();
        fs::write(
            directory.path().join("nebula_settings.txt"),
            "theme=dark\nssh_proxy_password=secret\npinned_hosts=x\n",
        )
        .unwrap();
        let collected = collect_from(directory.path(), BackupSelection::default()).unwrap();
        assert_eq!(collected.entries[0].bytes, b"theme=dark".to_vec());
        restore_to(directory.path(), &collected).unwrap();
        assert_eq!(
            fs::read_to_string(directory.path().join("pebrel_settings.txt")).unwrap(),
            "theme=dark"
        );
    }

    #[test]
    fn config_collection_includes_lua_and_terminal_profiles() {
        let directory = tempdir().unwrap();
        fs::write(directory.path().join("nebula.lua"), "return {}").unwrap();
        fs::write(directory.path().join("terminal_profiles.json"), "{\"profiles\":[]}").unwrap();
        let selection =
            BackupSelection { appearance: false, config: true, ..BackupSelection::default() };

        let collected = collect_from(directory.path(), selection).unwrap();
        assert_eq!(
            collected.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(),
            vec!["pebrel.lua", "terminal_profiles.json"]
        );
    }

    #[test]
    fn background_media_and_shaders_roundtrip_and_rewrite_settings_paths() {
        let source = tempdir().unwrap();
        let external = tempdir().unwrap();
        let external_bg = external.path().join("hero-wallpaper.png");
        let external_shader = external.path().join("custom.wgsl");
        fs::write(&external_bg, b"png-bytes-1234").unwrap();
        fs::write(&external_shader, b"@fragment fn main() {}").unwrap();
        fs::write(
            source.path().join("pebrel_settings.txt"),
            format!(
                "theme=dark\nbackground_image={}\nbackground_wgsl_path={}\n",
                external_bg.display(),
                external_shader.display()
            ),
        )
        .unwrap();

        let selection = BackupSelection::from_categories([
            BackupCategory::Appearance,
            BackupCategory::BackgroundMedia,
        ]);
        let archive = collect_from(source.path(), selection).unwrap();
        let packet = seal(&archive, "correct horse").unwrap();
        let opened = open(&packet, "correct horse").unwrap();

        let destination = tempdir().unwrap();
        restore_to(destination.path(), &opened).unwrap();

        let restored_bg = destination.path().join("wallpapers/hero-wallpaper.png");
        let restored_shader = destination.path().join("shaders/custom.wgsl");
        assert_eq!(fs::read(&restored_bg).unwrap(), b"png-bytes-1234");
        assert_eq!(fs::read(&restored_shader).unwrap(), b"@fragment fn main() {}");
        assert!(!destination.path().join(media::MANIFEST_ENTRY).exists());

        let restored_settings =
            fs::read_to_string(destination.path().join("pebrel_settings.txt")).unwrap();
        let raw = nebula_settings::RawSettings::from_text(&restored_settings);
        assert_eq!(raw.value("background_image"), Some(restored_bg.to_string_lossy().as_ref()));
        assert_eq!(
            raw.value("background_wgsl_path"),
            Some(restored_shader.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn ai_providers_and_credentials_roundtrip_without_writing_plaintext_keys_to_disk() {
        let source = tempdir().unwrap();
        let mut store = crate::ai_providers::ProviderStore::default();
        let mut provider = crate::ai_providers::AiProvider::preset(
            crate::ai_providers::ProviderKind::OpenAi,
            "custom-1",
        );
        provider.enabled = true;
        provider.api_key_set = true;
        store.active_id = "custom-1".into();
        store.providers.push(provider);
        fs::write(
            source.path().join("pebrel_providers.json"),
            serde_json::to_vec_pretty(&store).unwrap(),
        )
        .unwrap();

        let source_creds = MemoryCredentials::default();
        source_creds
            .0
            .borrow_mut()
            .insert("Pebrel/AI/custom-1".into(), b"sk-test-secret-key".to_vec());
        source_creds
            .0
            .borrow_mut()
            .insert("Pebrel/AI/custom-1/auth".into(), br#"{"token":"tok"}"#.to_vec());

        let selection = BackupSelection::from_categories([BackupCategory::AiProviders]);
        let archive = collect_from_with_creds(source.path(), selection, &source_creds).unwrap();
        let packet = seal(&archive, "correct horse").unwrap();
        assert!(!packet.windows(17).any(|w| w == b"sk-test-secret-key"));

        let opened = open(&packet, "correct horse").unwrap();
        let destination = tempdir().unwrap();
        let dest_creds = MemoryCredentials::default();
        restore_to_with_creds(destination.path(), &opened, &dest_creds).unwrap();

        assert!(destination.path().join("pebrel_providers.json").is_file());
        assert!(!destination.path().join(providers::CREDENTIALS_ENTRY).exists());
        assert_eq!(
            dest_creds.0.borrow().get("Pebrel/AI/custom-1").map(Vec::as_slice),
            Some(b"sk-test-secret-key".as_slice())
        );
        assert_eq!(
            dest_creds.0.borrow().get("Pebrel/AI/custom-1/auth").map(Vec::as_slice),
            Some(br#"{"token":"tok"}"#.as_slice())
        );
    }

    #[test]
    fn command_history_collection_and_restore_include_all_scopes() {
        let source = tempdir().unwrap();
        for (index, file_name) in
            crate::nebula_history::history_file_names().into_iter().enumerate()
        {
            fs::write(source.path().join(file_name), format!("history-{index}")).unwrap();
        }
        let selection = BackupSelection {
            appearance: false,
            command_history: true,
            ..BackupSelection::default()
        };

        let archive = collect_from(source.path(), selection).unwrap();
        assert_eq!(
            archive.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(),
            crate::nebula_history::history_file_names()
        );

        let restored = tempdir().unwrap();
        restore_to(restored.path(), &archive).unwrap();
        for (index, file_name) in
            crate::nebula_history::history_file_names().into_iter().enumerate()
        {
            assert_eq!(
                fs::read_to_string(restored.path().join(file_name)).unwrap(),
                format!("history-{index}")
            );
        }
    }

    #[test]
    fn invalid_terminal_profiles_json_is_rejected_before_restore() {
        let directory = tempdir().unwrap();
        let archive = BackupArchive {
            manifest: BackupManifest {
                version: 1,
                categories: vec![BackupCategory::Config],
                device: String::new(),
            },
            entries: vec![
                BackupEntry {
                    category: BackupCategory::Config,
                    name: "nebula.lua".into(),
                    bytes: b"return {}".to_vec(),
                },
                BackupEntry {
                    category: BackupCategory::Config,
                    name: "terminal_profiles.json".into(),
                    bytes: b"not json".to_vec(),
                },
            ],
        };

        assert!(restore_to(directory.path(), &archive).is_err());
        assert!(!directory.path().join("nebula.lua").exists());
    }

    #[test]
    fn path_traversal_is_rejected_before_writes() {
        let directory = tempdir().unwrap();
        let archive = BackupArchive {
            manifest: BackupManifest {
                version: 1,
                categories: vec![BackupCategory::Appearance],
                device: String::new(),
            },
            entries: vec![BackupEntry {
                category: BackupCategory::Appearance,
                name: "../outside".into(),
                bytes: b"bad".to_vec(),
            }],
        };
        assert!(restore_to(directory.path(), &archive).is_err());
        assert!(!directory.path().parent().unwrap().join("outside").exists());
    }
}
