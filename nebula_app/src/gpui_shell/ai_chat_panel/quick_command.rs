//! Quick-save AI chat code blocks into SavedCommands with AI-generated name and group.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::Deserialize;

use crate::ai_chat::model::{ChatRole, ThinkingLevel};
use crate::ai_chat::stream::{ChatStreamRequest, ChatTurnMessage, StreamEvent, stream_chat};
use crate::ai_providers::{AiProvider, is_provider_configured};
use crate::display::UiLanguage;
use crate::saved_commands::SavedCommands;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QuickSavedCommand {
    pub name: String,
    pub group_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AiCommandMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    group: String,
}

pub(super) fn language_instruction_name(language: UiLanguage) -> (&'static str, &'static str) {
    let code = language.code();
    let native = nebula_settings::LanguagePref::LANGUAGES
        .iter()
        .find(|info| info.code == code)
        .map(|info| info.native_name)
        .unwrap_or("English");
    (native, code)
}

pub(super) fn classify_and_save_command(
    provider: Option<(AiProvider, String)>,
    code: String,
    ui_language: UiLanguage,
) -> Result<QuickSavedCommand, String> {
    let command = code.trim().to_owned();
    if command.is_empty() {
        return Err("command is empty".to_owned());
    }

    let existing_groups: Vec<String> = SavedCommands::load()
        .map(|store| store.groups().iter().map(|group| group.name.clone()).collect())
        .unwrap_or_default();

    let ai_meta = provider.and_then(|(provider, model)| {
        if !is_provider_configured(&provider) || model.trim().is_empty() {
            return None;
        }
        request_ai_metadata(provider, model, &command, &existing_groups, ui_language)
    });

    let (raw_name, raw_group) = match ai_meta {
        Some(meta) => (meta.name, meta.group),
        None => (String::new(), String::new()),
    };

    let name =
        sanitize_short_label(&raw_name, 60).unwrap_or_else(|| fallback_command_name(&command));
    let requested_group = sanitize_short_label(&raw_group, 40);

    let mut store = SavedCommands::load().map_err(|err| err.to_string())?;
    let mut resolved_group_id: Option<String> = None;
    let mut resolved_group_name: Option<String> = None;

    if let Some(group_name) = requested_group {
        if let Some(existing) =
            store.groups().iter().find(|group| group.name.eq_ignore_ascii_case(&group_name))
        {
            resolved_group_id = Some(existing.id.clone());
            resolved_group_name = Some(existing.name.clone());
        } else if store.create_group(&group_name).is_ok() {
            if let Some(created) =
                store.groups().iter().find(|group| group.name.eq_ignore_ascii_case(&group_name))
            {
                resolved_group_id = Some(created.id.clone());
                resolved_group_name = Some(created.name.clone());
            }
        }
    }

    let inserted = store
        .insert_in_group(&name, &command, false, resolved_group_id.as_deref())
        .map_err(|err| err.to_string())?;

    Ok(QuickSavedCommand { name: inserted.name, group_name: resolved_group_name })
}

fn request_ai_metadata(
    provider: AiProvider,
    model: String,
    command: &str,
    existing_groups: &[String],
    ui_language: UiLanguage,
) -> Option<AiCommandMeta> {
    let (lang_name, lang_code) = language_instruction_name(ui_language);
    let groups_text = if existing_groups.is_empty() {
        "[]".to_owned()
    } else {
        serde_json::to_string(existing_groups).unwrap_or_else(|_| "[]".to_owned())
    };
    let system_prompt = format!(
        "You classify terminal commands for a saved-commands library. \
         Respond with ONLY a raw JSON object and no markdown fences or extra text: \
         {{\"name\": \"<concise descriptive title in {lang_name} ({lang_code}), max 36 chars>\", \
         \"group\": \"<exact matching name from existing_groups if suitable, otherwise a concise new category name in {lang_name} ({lang_code}), max 20 chars>\"}}."
    );
    let user_prompt = format!("existing_groups: {groups_text}\ncommand:\n{command}");
    let request = ChatStreamRequest {
        provider,
        model,
        thinking: ThinkingLevel::Off,
        system_prompt: Some(system_prompt),
        messages: vec![ChatTurnMessage { role: ChatRole::User, content: user_prompt }],
        max_tokens: Some(160),
        temperature: Some(0.1),
        timeout: Duration::from_secs(20),
    };
    let cancel = AtomicBool::new(false);
    let mut output = String::new();
    stream_chat(&request, &Arc::new(cancel), |event| match event {
        StreamEvent::ContentDelta(chunk) => {
            output.push_str(&chunk);
            true
        },
        StreamEvent::ReasoningDelta(_) => true,
        StreamEvent::Done | StreamEvent::Stopped | StreamEvent::Error(_) => false,
    });
    parse_ai_metadata(&output)
}

fn parse_ai_metadata(raw: &str) -> Option<AiCommandMeta> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<AiCommandMeta>(trimmed) {
        return Some(parsed);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<AiCommandMeta>(&trimmed[start..=end]).ok()
}

fn sanitize_short_label(value: &str, max_chars: usize) -> Option<String> {
    let collapsed =
        value.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect::<String>();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(max_chars).collect();
    let final_str = truncated.trim().to_owned();
    (!final_str.is_empty()).then_some(final_str)
}

fn fallback_command_name(command: &str) -> String {
    let first_line =
        command.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or(command);
    sanitize_short_label(first_line, 40).unwrap_or_else(|| "Command".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_fenced_json_metadata() {
        let plain = r#"{"name": "查看上传日志", "group": "日志排查"}"#;
        let parsed = parse_ai_metadata(plain).expect("plain json");
        assert_eq!(parsed.name, "查看上传日志");
        assert_eq!(parsed.group, "日志排查");

        let fenced = "```json\n{\"name\": \"Tail rsync log\", \"group\": \"Logs\"}\n```";
        let parsed = parse_ai_metadata(fenced).expect("fenced json");
        assert_eq!(parsed.name, "Tail rsync log");
        assert_eq!(parsed.group, "Logs");
    }

    #[test]
    fn fallback_name_uses_first_non_empty_line() {
        assert_eq!(
            fallback_command_name("\n  tail -n 60 /var/log/app.log  \necho done"),
            "tail -n 60 /var/log/app.log"
        );
    }
}
