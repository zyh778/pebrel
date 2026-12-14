//! AI provider definitions and encrypted credential backup/restore.
//!
//! `pebrel_providers.json` is backed up as a normal data file. Provider API keys
//! and auth documents live in the OS credential store (`Pebrel/AI/<id>` and
//! `Pebrel/AI/<id>/auth`) and are packed into a virtual archive entry
//! (`ai_provider_credentials.json`) that only exists inside the Argon2id +
//! AES-256-GCM encrypted `PEBRBAK1` payload. On restore, credentials are written
//! directly back to the OS credential store and never written to disk as
//! plaintext files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{BackupArchive, BackupCategory, BackupEntry};

pub(super) const STORE_ENTRY: &str = "pebrel_providers.json";
pub(super) const CREDENTIALS_ENTRY: &str = "ai_provider_credentials.json";
const CREDENTIALS_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ProviderCredentialRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_document: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ProviderCredentialsBundle {
    pub version: u32,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderCredentialRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OriginalProviderCredential {
    pub target: String,
    pub bytes: Option<Vec<u8>>,
}

pub(super) trait CredentialBackend {
    fn load_secret(&self, target: &str) -> Result<Option<Vec<u8>>, String>;
    fn store_secret(&self, target: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete_secret(&self, target: &str) -> Result<(), String>;
}

pub(super) struct OsCredentialBackend;

impl CredentialBackend for OsCredentialBackend {
    fn load_secret(&self, target: &str) -> Result<Option<Vec<u8>>, String> {
        crate::ssh_credentials::load_generic_secret(target)
            .map_err(|error| format!("load credential {target}: {error}"))
    }

    fn store_secret(&self, target: &str, bytes: &[u8]) -> Result<(), String> {
        crate::ssh_credentials::store_generic_secret(target, bytes)
            .map_err(|error| format!("store credential {target}: {error}"))
    }

    fn delete_secret(&self, target: &str) -> Result<(), String> {
        crate::ssh_credentials::delete_generic_secret(target)
            .map_err(|error| format!("delete credential {target}: {error}"))
    }
}

pub(super) fn is_virtual_entry(name: &str) -> bool {
    name == CREDENTIALS_ENTRY
}

fn valid_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
}

fn api_key_target(id: &str) -> String {
    crate::ai_providers::credential_target(id)
}

fn auth_doc_target(id: &str) -> String {
    format!("{}/auth", crate::ai_providers::credential_target(id))
}

pub(super) fn validate_entry(name: &str, bytes: &[u8]) -> bool {
    match name {
        STORE_ENTRY => serde_json::from_slice::<crate::ai_providers::ProviderStore>(bytes).is_ok(),
        CREDENTIALS_ENTRY => {
            let Ok(bundle) = serde_json::from_slice::<ProviderCredentialsBundle>(bytes) else {
                return false;
            };
            bundle.version == CREDENTIALS_VERSION
                && bundle.providers.keys().all(|id| valid_provider_id(id))
        },
        _ => false,
    }
}

pub(super) fn collect_providers(
    root: &Path,
    creds: &dyn CredentialBackend,
    entries: &mut Vec<BackupEntry>,
) -> Result<(), String> {
    let path = root.join(STORE_ENTRY);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("read {STORE_ENTRY}: {error}")),
    };
    let store: crate::ai_providers::ProviderStore = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid {STORE_ENTRY}: {error}"))?;
    entries.push(BackupEntry {
        category: BackupCategory::AiProviders,
        name: STORE_ENTRY.to_owned(),
        bytes,
    });

    let mut bundle =
        ProviderCredentialsBundle { version: CREDENTIALS_VERSION, providers: BTreeMap::new() };
    for provider in &store.providers {
        if !valid_provider_id(&provider.id) {
            continue;
        }
        let api_key = creds
            .load_secret(&api_key_target(&provider.id))
            .ok()
            .flatten()
            .and_then(|raw| String::from_utf8(raw).ok())
            .filter(|s| !s.trim().is_empty());
        let auth_document = creds
            .load_secret(&auth_doc_target(&provider.id))
            .ok()
            .flatten()
            .and_then(|raw| String::from_utf8(raw).ok())
            .filter(|s| !s.trim().is_empty());
        if api_key.is_some() || auth_document.is_some() {
            bundle
                .providers
                .insert(provider.id.clone(), ProviderCredentialRecord { api_key, auth_document });
        }
    }

    if !bundle.providers.is_empty() {
        let serialized = Zeroizing::new(
            serde_json::to_vec(&bundle)
                .map_err(|error| format!("serialize provider credentials: {error}"))?,
        );
        entries.push(BackupEntry {
            category: BackupCategory::AiProviders,
            name: CREDENTIALS_ENTRY.to_owned(),
            bytes: serialized.to_vec(),
        });
    }
    Ok(())
}

pub(super) fn snapshot_originals(
    creds: &dyn CredentialBackend,
    archive: &BackupArchive,
) -> Result<Vec<OriginalProviderCredential>, String> {
    let Some(bundle) = parse_credentials(archive)? else {
        return Ok(Vec::new());
    };
    let mut originals = Vec::new();
    for (id, record) in &bundle.providers {
        if record.api_key.is_some() {
            let target = api_key_target(id);
            let bytes = creds.load_secret(&target).ok().flatten();
            originals.push(OriginalProviderCredential { target, bytes });
        }
        if record.auth_document.is_some() {
            let target = auth_doc_target(id);
            let bytes = creds.load_secret(&target).ok().flatten();
            originals.push(OriginalProviderCredential { target, bytes });
        }
    }
    Ok(originals)
}

pub(super) fn restore_credentials(
    creds: &dyn CredentialBackend,
    archive: &BackupArchive,
) -> Result<(), String> {
    let Some(bundle) = parse_credentials(archive)? else {
        return Ok(());
    };
    for (id, record) in &bundle.providers {
        if let Some(key) = &record.api_key {
            creds.store_secret(&api_key_target(id), key.as_bytes())?;
        }
        if let Some(auth) = &record.auth_document {
            creds.store_secret(&auth_doc_target(id), auth.as_bytes())?;
        }
    }
    crate::prompt_suggestions::service::invalidate_config();
    Ok(())
}

pub(super) fn write_originals(
    creds: &dyn CredentialBackend,
    originals: &[OriginalProviderCredential],
) -> Result<(), String> {
    for original in originals {
        match &original.bytes {
            Some(bytes) => creds.store_secret(&original.target, bytes)?,
            None => creds.delete_secret(&original.target)?,
        }
    }
    if !originals.is_empty() {
        crate::prompt_suggestions::service::invalidate_config();
    }
    Ok(())
}

fn parse_credentials(archive: &BackupArchive) -> Result<Option<ProviderCredentialsBundle>, String> {
    let Some(entry) = archive
        .entries
        .iter()
        .find(|e| e.category == BackupCategory::AiProviders && e.name == CREDENTIALS_ENTRY)
    else {
        return Ok(None);
    };
    let bundle: ProviderCredentialsBundle = serde_json::from_slice(&entry.bytes)
        .map_err(|error| format!("invalid provider credentials entry: {error}"))?;
    Ok(Some(bundle))
}
