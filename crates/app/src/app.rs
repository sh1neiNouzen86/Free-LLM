//! Root application view: navigation, catalog browsing, and chat.
//!
//! A single GPUI entity owns all state. The catalog is untrusted input and is
//! only ever read through [`free_llm_catalog`]'s validated accessors; API keys
//! live in the OS credential store and are never rendered into UI text.

use gpui::{Context, Entity, FocusHandle, Focusable, Subscription, prelude::*};
use free_llm_catalog::{CatalogIndex, embedded_catalog};
use free_llm_inference::Engine;
use free_llm_providers::{ChatMessage, ChatRequest, factory};
use free_llm_storage::redact::redact;
use free_llm_storage::{CredentialStore, Settings};

use crate::text_input::TextInput;

/// Top-level navigation targets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Models,
    Chat,
    ProviderConfig,
    Settings,
}

gpui::actions!(app, [Submit, NewChat]);

pub struct App {
    pub catalog: CatalogIndex,
    pub settings: Settings,
    pub credentials: CredentialStore,
    pub page: Page,

    pub search: Entity<TextInput>,
    pub truly_free_only: bool,
    pub selected_provider: Option<String>,
    pub selected_model: Option<String>,

    pub chat_input: Entity<TextInput>,
    pub messages: Vec<ChatMessage>,
    pub streaming: bool,
    pub status: Option<String>,

    // Provider-config + settings form fields.
    pub key_input: Entity<TextInput>,
    pub base_url_input: Entity<TextInput>,
    pub temperature_input: Entity<TextInput>,
    pub max_tokens_input: Entity<TextInput>,
    pub config_status: Option<String>,

    _search_sub: Subscription,
}

impl App {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let style = crate::text_input::InputStyle::default();
        let search = cx.new(|cx| TextInput::new(style.clone(), cx));
        let chat_input = cx.new(|cx| {
            TextInput::new(style.clone(), cx).with_placeholder("Send a message…")
        });
        let key_input = cx.new(|cx| {
            TextInput::new(style.clone(), cx).with_placeholder("Paste API key — stored in the OS keyring")
        });
        let base_url_input = cx.new(|cx| {
            TextInput::new(style.clone(), cx).with_placeholder("https://… (optional override)")
        });
        let temperature_input = cx.new(|cx| TextInput::new(style.clone(), cx));
        let max_tokens_input = cx.new(|cx| TextInput::new(style.clone(), cx));

        let catalog = CatalogIndex::new(embedded_catalog().unwrap_or_else(|e| {
            log::error!("embedded catalog failed to load: {e}");
            free_llm_catalog::Catalog {
                schema_version: 1,
                generated_at: None,
                updated_at: None,
                provider_count: 0,
                model_count: 0,
                providers: vec![],
            }
        }));

        let settings = Settings::load().unwrap_or_default();
        let credentials = CredentialStore::open();
        let selected_provider = settings.active_provider.clone();
        let selected_model = settings.active_model.clone();

        // Prefill the settings form from persisted values.
        if let Some(t) = settings.temperature {
            temperature_input.update(cx, |input, _| input.set_content(&t.to_string()));
        }
        if let Some(m) = settings.max_tokens {
            max_tokens_input.update(cx, |input, _| input.set_content(&m.to_string()));
        }
        if let Some(u) = settings.base_url_override.clone() {
            base_url_input.update(cx, |input, _| input.set_content(&u));
        }

        // Re-render the whole view whenever the search field changes.
        let _search_sub = cx.observe(&search, |_this, _input, cx| cx.notify());

        Self {
            catalog,
            settings,
            credentials,
            page: Page::Models,
            search,
            truly_free_only: false,
            selected_provider,
            selected_model,
            chat_input,
            messages: Vec::new(),
            streaming: false,
            status: None,
            key_input,
            base_url_input,
            temperature_input,
            max_tokens_input,
            config_status: None,
            _search_sub,
        }
    }

    fn resolve_key(&self, slug: &str) -> Option<String> {
        self.credentials
            .get_key(slug)
            .ok()
            .flatten()
            .or_else(|| self.catalog.provider(slug).and_then(|p| p.anonymous_key.clone()))
    }

    pub(crate) fn select_provider(&mut self, slug: String, cx: &mut Context<Self>) {
        self.selected_provider = Some(slug);
        self.selected_model = None;
        self.page = Page::Models;
        cx.notify();
    }

    pub(crate) fn select_model(&mut self, model_id: String, cx: &mut Context<Self>) {
        self.selected_model = Some(model_id);
        self.page = Page::Chat;
        self.messages.clear();
        self.status = None;
        cx.notify();
    }

    pub(crate) fn save_provider_key(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_provider.clone() else {
            self.config_status = Some("Choose a provider first.".into());
            cx.notify();
            return;
        };
        let key = self.key_input.read(cx).text().trim().to_string();
        if key.is_empty() {
            self.config_status = Some("Enter an API key to save.".into());
            cx.notify();
            return;
        }
        match self.credentials.set_key(&slug, &key) {
            Ok(()) => {
                cx.update_entity(&self.key_input, |input, _| input.clear_no_notify());
                self.config_status = Some(if self.credentials.using_os_store() {
                    format!("API key saved for {slug} (OS keyring).")
                } else {
                    format!("API key saved for {slug} in a 0600 file — no OS keyring found.")
                });
            }
            Err(e) => {
                self.config_status = Some(format!("Failed to save key: {}", redact(&e.to_string())));
            }
        }
        cx.notify();
    }

    pub(crate) fn remove_provider_key(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_provider.clone() else {
            self.config_status = Some("Choose a provider first.".into());
            cx.notify();
            return;
        };
        match self.credentials.delete_key(&slug) {
            Ok(()) => self.config_status = Some(format!("API key removed for {slug}.")),
            Err(e) => self.config_status = Some(format!("Failed to remove key: {}", redact(&e.to_string()))),
        }
        cx.notify();
    }

    pub(crate) fn save_base_url(&mut self, cx: &mut Context<Self>) {
        let url = self.base_url_input.read(cx).text().trim().to_string();
        if url.is_empty() {
            self.settings.base_url_override = None;
        } else if let Err(e) = free_llm_catalog::validate_base_url(&url) {
            self.config_status = Some(format!("Invalid URL: {e}"));
            cx.notify();
            return;
        } else {
            self.settings.base_url_override = Some(url);
        }
        let _ = self.settings.save();
        self.config_status = Some("Base URL override saved.".into());
        cx.notify();
    }

    pub(crate) fn test_connection(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_provider.clone() else {
            self.config_status = Some("Choose a provider first.".into());
            cx.notify();
            return;
        };
        let Some(provider) = self.catalog.provider(&slug).cloned() else {
            self.config_status = Some(format!("{slug}: provider not found"));
            cx.notify();
            return;
        };
        let api_key = self.resolve_key(&slug);
        let base_url = self.settings.base_url_override.clone();
        self.config_status = Some(format!("{slug}: testing…"));
        cx.notify();

        let weak = cx.entity().downgrade();
        cx.spawn(move |_this: gpui::WeakEntity<App>, cx: &mut gpui::AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let Some(entity) = weak.upgrade() else {
                    return;
                };
                let result = async {
                    let adapter =
                        free_llm_providers::factory::build(&provider, base_url.as_deref(), api_key.as_deref())?;
                    let models = adapter.list_models().await?;
                    Ok::<usize, anyhow::Error>(models.len())
                }
                .await;
                let msg = match result {
                    Ok(n) => format!("{slug}: connection OK ({n} models listed)."),
                    Err(e) => format!("{slug}: connection failed — {}", redact(&e.to_string())),
                };
                let _ = cx.update_entity(&entity, |app, _cx| {
                    app.config_status = Some(msg);
                });
            }
        })
        .detach();
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        let t_raw = self.temperature_input.read(cx).text().trim().to_string();
        if t_raw.is_empty() {
            self.settings.temperature = None;
        } else if let Ok(t) = t_raw.parse::<f32>() {
            self.settings.temperature = Some(t.clamp(0.0, 2.0));
        }
        let m_raw = self.max_tokens_input.read(cx).text().trim().to_string();
        if m_raw.is_empty() {
            self.settings.max_tokens = None;
        } else if let Ok(m) = m_raw.parse::<u32>() {
            self.settings.max_tokens = Some(m);
        }
        match self.settings.save() {
            Ok(()) => self.config_status = Some("Settings saved.".into()),
            Err(e) => self.config_status = Some(format!("Failed to save settings: {}", redact(&e.to_string()))),
        }
        cx.notify();
    }

    pub(crate) fn toggle_consent(&mut self, cx: &mut Context<Self>) {
        self.settings.consent_prompt = !self.settings.consent_prompt;
        let _ = self.settings.save();
        cx.notify();
    }

    pub(crate) fn submit(&mut self, _: &Submit, _window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.streaming || self.page != Page::Chat {
            return;
        }
        let Some(provider_slug) = self.selected_provider.clone() else {
            self.status = Some("Choose a provider first.".into());
            cx.notify();
            return;
        };
        let Some(model) = self.selected_model.clone() else {
            self.status = Some("Choose a model first.".into());
            cx.notify();
            return;
        };

        let text = self.chat_input.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }

        self.messages.push(ChatMessage::User { content: text.clone() });
        self.messages.push(ChatMessage::Assistant {
            content: String::new(),
        });
        self.streaming = true;
        self.status = None;
        cx.update_entity(&self.chat_input, |input, _| input.clear_no_notify());

        // Exclude the empty assistant placeholder we just pushed: some
        // providers reject assistant messages with empty content.
        let history: Vec<ChatMessage> = self.messages[..self.messages.len() - 1].to_vec();
        let api_key = self.resolve_key(&provider_slug);
        let provider = self.catalog.provider(&provider_slug).cloned();
        let engine = Engine::new();
        let temperature = self.settings.temperature;
        let max_tokens = self.settings.max_tokens;

        let weak = cx.entity().downgrade();
        cx.spawn(move |_this: gpui::WeakEntity<App>, cx: &mut gpui::AsyncApp| {
            let cx = cx.clone();
            async move {
                let Some(entity) = weak.upgrade() else {
                    return;
                };
                run_stream(
                    entity,
                    cx,
                    provider_slug,
                    provider,
                    api_key,
                    engine,
                    model,
                    history,
                    temperature,
                    max_tokens,
                )
                .await;
            }
        })
        .detach();

        cx.notify();
    }

    pub(crate) fn new_chat(
        &mut self,
        _: &NewChat,
        _window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.messages.clear();
        self.status = None;
        cx.update_entity(&self.chat_input, |input, _| input.clear_no_notify());
        cx.notify();
    }
}

async fn run_stream(
    entity: Entity<App>,
    mut cx: gpui::AsyncApp,
    provider_slug: String,
    provider: Option<free_llm_catalog::Provider>,
    api_key: Option<String>,
    engine: Engine,
    model: String,
    history: Vec<ChatMessage>,
    temperature: Option<f32>,
    max_tokens: Option<u32>,
) {
    let Some(provider) = provider else {
        cx.update_entity(&entity, |app, _cx| {
            app.streaming = false;
            app.status = Some(format!("{provider_slug}: provider not found"));
        });
        return;
    };

    let adapter = match factory::build(&provider, None, api_key.as_deref()) {
        Ok(a) => a,
        Err(e) => {
            let msg = redact(&e.to_string());
            let _ = cx.update_entity(&entity, |app, _cx| {
                app.streaming = false;
                app.status = Some(format!("{provider_slug}: {msg}"));
            });
            return;
        }
    };

    let req = ChatRequest {
        model,
        messages: history,
        temperature,
        max_tokens,
    };

    let mut stream = match engine.chat(adapter, provider_slug.clone(), None, req).await {
        Ok(s) => s,
        Err(e) => {
            let msg = redact(&e.to_string());
            let _ = cx.update_entity(&entity, |app, _cx| {
                app.streaming = false;
                app.status = Some(format!("{provider_slug}: {msg}"));
            });
            return;
        }
    };

    let events = &mut stream.events;
    let mut acc = String::new();
    while let Some(ev) = events.recv().await {
        use free_llm_providers::ChatEvent;
        match ev {
            ChatEvent::Delta(d) => {
                acc.push_str(&d);
                let snapshot = acc.clone();
                let _ = cx.update_entity(&entity, |app, _cx| {
                    if let Some(last) = app.messages.last_mut() {
                        if matches!(last, ChatMessage::Assistant { .. }) {
                            *last = ChatMessage::Assistant { content: snapshot.clone() };
                        }
                    }
                    app.status = Some(format!("{provider_slug} · streaming"));
                });
            }
            ChatEvent::Done(_) => break,
        }
    }

    match (&mut stream.completion).await {
        Ok(Ok(_)) => {
            let _ = cx.update_entity(&entity, |app, _cx| {
                drop_empty_placeholder(&mut app.messages);
                app.streaming = false;
                app.status = None;
            });
        }
        Ok(Err(e)) => {
            let msg = redact(&e.to_string());
            let _ = cx.update_entity(&entity, |app, _cx| {
                drop_empty_placeholder(&mut app.messages);
                app.streaming = false;
                app.status = Some(format!("{provider_slug}: {msg}"));
            });
        }
        Err(_) => {
            let _ = cx.update_entity(&entity, |app, _cx| {
                drop_empty_placeholder(&mut app.messages);
                app.streaming = false;
            });
        }
    }
}

/// Remove a trailing assistant message that received no content at all
/// (failed stream or empty completion) so it cannot pollute later history.
fn drop_empty_placeholder(messages: &mut Vec<ChatMessage>) {
    if let Some(last) = messages.last_mut() {
        if let ChatMessage::Assistant { content } = last {
            if content.is_empty() {
                messages.pop();
            }
        }
    }
}

impl Focusable for App {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.chat_input.read(cx).focus_handle.clone()
    }
}

