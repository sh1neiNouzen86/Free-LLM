//! Conversation persistence: one JSON file per conversation under
//! `$STATE/free-llm/conversations/<uuid>.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub provider_slug: String,
    pub model_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    User { content: String },
    Assistant { content: String },
    System { content: String },
}

impl Message {
    pub fn content(&self) -> &str {
        match self {
            Message::User { content } | Message::Assistant { content } | Message::System { content } => content,
        }
    }
}

impl Conversation {
    pub fn new(provider_slug: &str, model_id: &str) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: "New chat".into(),
            provider_slug: provider_slug.to_string(),
            model_id: model_id.to_string(),
            created_at: now.clone(),
            updated_at: now,
            messages: Vec::new(),
        }
    }

    pub fn path() -> anyhow::Result<PathBuf> {
        Ok(crate::ensure_state_dir()?.join("conversations"))
    }

    pub fn file(&self) -> anyhow::Result<PathBuf> {
        Ok(Self::path()?.join(format!("{}.json", self.id)))
    }

    pub fn load_all() -> anyhow::Result<Vec<Conversation>> {
        let dir = Self::path()?;
        let mut out = Vec::new();
        if !dir.exists() {
            return Ok(out);
        }
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.path().extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read(entry.path()) {
                Ok(bytes) => match serde_json::from_slice::<Conversation>(&bytes) {
                    Ok(c) => out.push(c),
                    Err(e) => log::warn!("skipping corrupt conversation {}: {e}", entry.path().display()),
                },
                Err(e) => log::warn!("could not read {}: {e}", entry.path().display()),
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(out)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = self.file()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        crate::config::write_private(&path, json.as_bytes())
    }

    pub fn delete(&self) -> anyhow::Result<()> {
        let _ = std::fs::remove_file(self.file()?);
        Ok(())
    }
}