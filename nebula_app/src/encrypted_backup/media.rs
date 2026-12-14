//! Background media (wallpapers, videos) and custom shader backup/restore.
//!
//! Referenced media and shader files may live outside `data_dir` (for example in
//! the user's Pictures folder). During backup they are copied into `wallpapers/`
//! or `shaders/` inside the encrypted archive alongside a small manifest. During
//! restore they are materialized under `data_dir` and the restored settings /
//! custom themes are rewritten to point at the local copies so cross-machine
//! restores work immediately.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{BackupArchive, BackupCategory, BackupEntry, safe_path};

pub(super) const MANIFEST_ENTRY: &str = "wallpapers/backup_media_manifest.json";
const MAX_MEDIA_FILE_BYTES: u64 = 64 * 1024 * 1024;
const TERMINAL_EFFECT_PATH_KEYS: [&str; 8] = [
    "terminal_effect_path",
    "terminal_effect_path_2",
    "terminal_effect_path_3",
    "terminal_effect_path_4",
    "terminal_effect_path_5",
    "terminal_effect_path_6",
    "terminal_effect_path_7",
    "terminal_effect_path_8",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MediaManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_wgsl_path: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub terminal_effect_paths: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub theme_background_images: BTreeMap<String, String>,
}

impl MediaManifest {
    fn is_empty(&self) -> bool {
        self.background_image.is_none()
            && self.background_wgsl_path.is_none()
            && self.terminal_effect_paths.is_empty()
            && self.theme_background_images.is_empty()
    }
}

pub(super) fn is_virtual_entry(name: &str) -> bool {
    name == MANIFEST_ENTRY
}

pub(super) fn validate_entry(name: &str, bytes: &[u8]) -> bool {
    if name == MANIFEST_ENTRY {
        let Ok(manifest) = serde_json::from_slice::<MediaManifest>(bytes) else {
            return false;
        };
        let valid_media = |rel: &str| {
            safe_path(Path::new("."), rel).is_ok()
                && rel != MANIFEST_ENTRY
                && ((rel.starts_with("wallpapers/") && rel.len() > "wallpapers/".len())
                    || (rel.starts_with("shaders/") && rel.len() > "shaders/".len()))
        };
        let valid_theme = |rel: &str| {
            safe_path(Path::new("."), rel).is_ok()
                && rel.starts_with("themes/")
                && rel.ends_with(".pebrel-theme.json")
        };
        return manifest.background_image.as_deref().is_none_or(valid_media)
            && manifest.background_wgsl_path.as_deref().is_none_or(valid_media)
            && manifest.terminal_effect_paths.iter().all(|(key, rel)| {
                TERMINAL_EFFECT_PATH_KEYS.contains(&key.as_str()) && valid_media(rel)
            })
            && manifest
                .theme_background_images
                .iter()
                .all(|(theme, rel)| valid_theme(theme) && valid_media(rel));
    }
    (name.starts_with("wallpapers/") && name.len() > "wallpapers/".len())
        || (name.starts_with("shaders/") && name.len() > "shaders/".len())
}

pub(super) fn collect_media(root: &Path, entries: &mut Vec<BackupEntry>) -> Result<(), String> {
    let mut used_names = HashSet::new();
    let mut copied_sources: HashMap<PathBuf, String> = HashMap::new();

    for subdir in ["wallpapers", "shaders"] {
        collect_managed_dir(root, subdir, &mut used_names, &mut copied_sources, entries)?;
    }

    let mut manifest = MediaManifest::default();

    if let Some(settings_text) = read_settings_text(root)? {
        let raw = nebula_settings::RawSettings::from_text(&settings_text);
        if let Some(bg) = raw.value("background_image").filter(|v| !v.trim().is_empty()) {
            if let Some(rel) = add_referenced_file(
                root,
                bg,
                "wallpapers",
                &mut used_names,
                &mut copied_sources,
                entries,
            )? {
                manifest.background_image = Some(rel);
            }
        }
        if let Some(wgsl) = raw.value("background_wgsl_path").filter(|v| !v.trim().is_empty()) {
            if let Some(rel) = add_referenced_file(
                root,
                wgsl,
                "shaders",
                &mut used_names,
                &mut copied_sources,
                entries,
            )? {
                manifest.background_wgsl_path = Some(rel);
            }
        }
        for key in TERMINAL_EFFECT_PATH_KEYS {
            if let Some(path) = raw.value(key).filter(|v| !v.trim().is_empty()) {
                if let Some(rel) = add_referenced_file(
                    root,
                    path,
                    "shaders",
                    &mut used_names,
                    &mut copied_sources,
                    entries,
                )? {
                    manifest.terminal_effect_paths.insert(key.to_owned(), rel);
                }
            }
        }
    }

    let themes_dir = root.join("themes");
    if themes_dir.is_dir() {
        let mut theme_paths: Vec<PathBuf> = fs::read_dir(&themes_dir)
            .map_err(|error| format!("read themes directory: {error}"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        theme_paths.sort();
        for theme_path in theme_paths {
            let Some(file_name) = theme_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !file_name.ends_with(".pebrel-theme.json")
                || nebula_settings::is_migration_artifact(file_name)
            {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&theme_path) else { continue };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let Ok(bytes) = fs::read(&theme_path) else { continue };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            let Some(bg) = value
                .get("effects")
                .and_then(|e| e.get("background_image"))
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.trim().is_empty())
            else {
                continue;
            };
            if let Some(rel) = add_referenced_file(
                root,
                bg,
                "wallpapers",
                &mut used_names,
                &mut copied_sources,
                entries,
            )? {
                manifest.theme_background_images.insert(format!("themes/{file_name}"), rel);
            }
        }
    }

    if !manifest.is_empty() {
        let bytes = serde_json::to_vec(&manifest)
            .map_err(|error| format!("serialize media manifest: {error}"))?;
        entries.push(BackupEntry {
            category: BackupCategory::BackgroundMedia,
            name: MANIFEST_ENTRY.to_owned(),
            bytes,
        });
    }

    Ok(())
}

pub(super) fn affected_files(archive: &BackupArchive) -> Vec<String> {
    let Some(manifest) = parse_manifest(archive) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    if manifest.background_image.is_some()
        || manifest.background_wgsl_path.is_some()
        || !manifest.terminal_effect_paths.is_empty()
    {
        files.push("pebrel_settings.txt".to_owned());
    }
    for theme in manifest.theme_background_images.keys() {
        files.push(theme.clone());
    }
    files
}

pub(super) fn apply_manifest(root: &Path, archive: &BackupArchive) -> Result<(), String> {
    let Some(manifest) = parse_manifest(archive) else {
        return Ok(());
    };

    let mut updates: Vec<(&str, String)> = Vec::new();
    if let Some(rel) = &manifest.background_image {
        updates.push(("background_image", restored_path_string(root, rel)?));
    }
    if let Some(rel) = &manifest.background_wgsl_path {
        updates.push(("background_wgsl_path", restored_path_string(root, rel)?));
    }
    for (key, rel) in &manifest.terminal_effect_paths {
        if let Some(&static_key) = TERMINAL_EFFECT_PATH_KEYS.iter().find(|&&k| k == key.as_str()) {
            updates.push((static_key, restored_path_string(root, rel)?));
        }
    }

    if !updates.is_empty() {
        let settings_path = root.join("pebrel_settings.txt");
        if settings_path.is_file() {
            let text = fs::read_to_string(&settings_path)
                .map_err(|error| format!("read settings for media path update: {error}"))?;
            let updated = nebula_settings::apply_updates(&text, &updates);
            crate::atomic_file::write(&settings_path, updated.as_bytes())
                .map_err(|error| format!("update settings media paths: {error}"))?;
        }
    }

    for (theme_rel, media_rel) in &manifest.theme_background_images {
        let theme_path = safe_path(root, theme_rel)?;
        if !theme_path.is_file() {
            continue;
        }
        let bytes = fs::read(&theme_path)
            .map_err(|error| format!("read theme {theme_rel} for media update: {error}"))?;
        let mut value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("parse theme {theme_rel}: {error}"))?;
        if let Some(effects) = value.get_mut("effects").and_then(serde_json::Value::as_object_mut) {
            effects.insert(
                "background_image".to_owned(),
                serde_json::Value::String(restored_path_string(root, media_rel)?),
            );
            let serialized = serde_json::to_vec_pretty(&value)
                .map_err(|error| format!("serialize theme {theme_rel}: {error}"))?;
            crate::atomic_file::write(&theme_path, &serialized)
                .map_err(|error| format!("write theme {theme_rel}: {error}"))?;
        }
    }

    Ok(())
}

fn parse_manifest(archive: &BackupArchive) -> Option<MediaManifest> {
    let entry = archive
        .entries
        .iter()
        .find(|e| e.category == BackupCategory::BackgroundMedia && e.name == MANIFEST_ENTRY)?;
    serde_json::from_slice(&entry.bytes).ok()
}

fn restored_path_string(root: &Path, rel: &str) -> Result<String, String> {
    let full = safe_path(root, rel)?;
    Ok(full.to_string_lossy().into_owned())
}

fn read_settings_text(root: &Path) -> Result<Option<String>, String> {
    for name in ["pebrel_settings.txt", "nebula_settings.txt"] {
        match fs::read_to_string(root.join(name)) {
            Ok(text) => return Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(format!("read {name}: {error}")),
        }
    }
    Ok(None)
}

fn collect_managed_dir(
    root: &Path,
    subdir: &str,
    used_names: &mut HashSet<String>,
    copied_sources: &mut HashMap<PathBuf, String>,
    entries: &mut Vec<BackupEntry>,
) -> Result<(), String> {
    let dir = root.join(subdir);
    if !dir.is_dir() {
        return Ok(());
    }
    let mut stack = vec![dir];
    while let Some(current) = stack.pop() {
        let mut items: Vec<PathBuf> = fs::read_dir(&current)
            .map_err(|error| format!("read {subdir}: {error}"))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        items.sort();
        for path in items {
            if path
                .file_name()
                .and_then(|n| n.to_str())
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
            } else if metadata.is_file() && metadata.len() <= MAX_MEDIA_FILE_BYTES {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| format!("{subdir} path escaped data directory"))?;
                let name = rel.to_string_lossy().replace('\\', "/");
                if name == MANIFEST_ENTRY || !used_names.insert(name.clone()) {
                    continue;
                }
                let bytes = fs::read(&path).map_err(|error| format!("read {name}: {error}"))?;
                let key = fs::canonicalize(&path).unwrap_or(path);
                copied_sources.insert(key, name.clone());
                entries.push(BackupEntry {
                    category: BackupCategory::BackgroundMedia,
                    name,
                    bytes,
                });
            }
        }
    }
    Ok(())
}

fn add_referenced_file(
    root: &Path,
    raw_path: &str,
    folder: &str,
    used_names: &mut HashSet<String>,
    copied_sources: &mut HashMap<PathBuf, String>,
    entries: &mut Vec<BackupEntry>,
) -> Result<Option<String>, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let candidate = Path::new(trimmed);
    let resolved =
        if candidate.is_absolute() { candidate.to_path_buf() } else { root.join(candidate) };
    let metadata = match fs::symlink_metadata(&resolved) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("inspect media {trimmed}: {error}")),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > MAX_MEDIA_FILE_BYTES {
        return Ok(None);
    }
    let canonical = fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
    if let Some(existing) = copied_sources.get(&canonical) {
        return Ok(Some(existing.clone()));
    }
    let name = unique_archive_name(folder, &resolved, used_names);
    let bytes = fs::read(&resolved).map_err(|error| format!("read media {trimmed}: {error}"))?;
    used_names.insert(name.clone());
    copied_sources.insert(canonical, name.clone());
    entries.push(BackupEntry {
        category: BackupCategory::BackgroundMedia,
        name: name.clone(),
        bytes,
    });
    Ok(Some(name))
}

fn unique_archive_name(folder: &str, path: &Path, used: &HashSet<String>) -> String {
    let raw_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("background");
    let sanitized: String = raw_name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let sanitized = sanitized.trim_matches('.').trim();
    let base_name = if sanitized.is_empty() || sanitized == "backup_media_manifest.json" {
        "background.bin"
    } else {
        sanitized
    };
    let candidate = format!("{folder}/{base_name}");
    if !used.contains(&candidate) {
        return candidate;
    }
    let (stem, ext) = match base_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (base_name, None),
    };
    for index in 1usize.. {
        let next = match ext {
            Some(e) => format!("{folder}/{stem}-{index}.{e}"),
            None => format!("{folder}/{stem}-{index}"),
        };
        if !used.contains(&next) {
            return next;
        }
    }
    unreachable!()
}
