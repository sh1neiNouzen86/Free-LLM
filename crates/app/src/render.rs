//! Rendering for the root [`App`] view: sidebar, models browser, and chat.
//!
//! Design follows a deliberately quiet direction: neutral surfaces, a single
//! accent used sparingly, hairline borders, and no gradients, glows, or emoji.
//! Richness lives in the content, not the chrome.
//!
//! Note: interactive elements (click handlers, scrolling) require an `.id(..)`
//! so GPUI wraps the `Div` in a `Stateful` element, which is what implements
//! `StatefulInteractiveElement`.

use gpui::{
    Context, Entity, IntoElement, ParentElement, Pixels, SharedString, div, prelude::*, px,
};
use free_llm_catalog::{FreeTier, SearchFilter};

use crate::app::{App, Page};
use crate::text_input::TextInput;
use crate::theme;

fn kind_label(k: free_llm_catalog::ProviderKind) -> &'static str {
    use free_llm_catalog::ProviderKind;
    match k {
        ProviderKind::Api => "API",
        ProviderKind::Proxy => "Proxy",
        ProviderKind::Local => "Local",
        ProviderKind::Unknown => "Unknown",
    }
}

fn signup_label(s: free_llm_catalog::SignupRequirement) -> &'static str {
    use free_llm_catalog::SignupRequirement;
    match s {
        SignupRequirement::No => "none",
        SignupRequirement::Registration => "registration",
        SignupRequirement::PhoneVerification => "phone verification",
        SignupRequirement::CreditCard => "credit card",
        SignupRequirement::ApiKey => "API key",
        SignupRequirement::Unknown => "unknown",
    }
}

const SIDEBAR_W: Pixels = px(248.);

impl App {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(SIDEBAR_W)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::BG_ELEVATED)
            .border_r_1()
            .border_color(theme::BORDER)
            .child(self.render_brand())
            .child(self.render_nav(cx))
            .child(
                div()
                    .id("sidebar-providers")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(
                        self.catalog
                            .providers()
                            .iter()
                            .map(|p| self.render_provider_row(p, cx)),
                    ),
            )
    }

    fn render_brand(&self) -> impl IntoElement {
        div()
            .px(px(20.))
            .pt(px(18.))
            .pb(px(14.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::TEXT)
                    .child("Free-LLM"),
            )
            .child(
                div()
                    .px(px(20.))
                    .pt(px(2.))
                    .text_size(px(12.))
                    .text_color(theme::TEXT_MUTED)
                    .child("Free model access, done honestly"),
            )
    }

    fn render_nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(12.))
            .pb(px(8.))
            .child(self.nav_item("Chat", Page::Chat, cx))
            .child(self.nav_item("Models", Page::Models, cx))
            .child(self.nav_item("Provider", Page::ProviderConfig, cx))
            .child(self.nav_item("Settings", Page::Settings, cx))
    }

    fn nav_item(&self, label: &str, page: Page, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.page == page;
        let color = if on { theme::TEXT } else { theme::TEXT_MUTED };
        div()
            .id(format!("nav-{}", label.to_lowercase()))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(6.))
            .text_size(px(13.))
            .text_color(color)
            .bg(if on { theme::BG_HOVER } else { theme::TRANSPARENT })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                cx.notify();
            }))
            .child(SharedString::from(label))
    }

    fn page_header(&self, title: &str) -> impl IntoElement {
        div()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(10.))
            .border_b_1()
            .border_color(theme::BORDER)
            .text_size(px(16.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme::TEXT)
            .child(title.to_string())
    }

    fn render_provider_row(
        &self,
        p: &free_llm_catalog::Provider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let slug = p.slug.clone();
        let selected = self.selected_provider.as_deref() == Some(p.slug.as_str());
        let name = p.name.clone();
        let tier = p.free_tier();

        div()
            .id(format!("provider-{slug}"))
            .mx(px(12.))
            .my(px(1.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .cursor_pointer()
            .bg(if selected { theme::BG_HOVER } else { theme::TRANSPARENT })
            .hover(|s| s.bg(theme::BG_HOVER))
            .on_click(cx.listener(move |this, _, _, cx| this.select_provider(slug.clone(), cx)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(13.))
                    .text_color(if selected { theme::TEXT } else { theme::TEXT_MUTED })
                    .child(name),
            )
            .child(self.tier_badge(tier))
    }

    fn tier_badge(&self, tier: FreeTier) -> impl IntoElement {
        let color = theme::free_tier_color(tier);
        div()
            .text_size(px(10.))
            .text_color(color)
            .child(tier.label())
    }

    pub(super) fn render_models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).text().to_string();
        let filter = if self.truly_free_only {
            SearchFilter::TrulyFreeOnly
        } else {
            SearchFilter::All
        };
        let entries = self.catalog.search(&query, filter);

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .child(self.render_models_header(cx))
            .child(
                div()
                    .id("model-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .py(px(12.))
                    .children(
                        entries
                            .into_iter()
                            .map(|e| self.render_model_row(e, cx)),
                    ),
            )
    }

    fn render_models_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(10.))
            .border_b_1()
            .border_color(theme::BORDER)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::TEXT)
                    .child("Model catalog"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(280.)).child(self.search.clone()))
                    .child(
                        div()
                            .id("free-only-toggle")
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(if self.truly_free_only {
                                theme::SUCCESS
                            } else {
                                theme::TEXT_MUTED
                            })
                            .bg(theme::BG_HOVER)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.truly_free_only = !this.truly_free_only;
                                cx.notify();
                            }))
                            .child(if self.truly_free_only {
                                "Free only: on"
                            } else {
                                "Free only: off"
                            }),
                    ),
            )
    }

    fn render_model_row(
        &self,
        e: free_llm_catalog::ModelEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let model_id = e.model.effective_id().to_string();
        let provider_name = e.provider_name.clone();
        let display = e.model.display_name().to_string();
        let tier = e.free_tier;
        let selected = self.selected_model.as_deref() == Some(e.model.effective_id());

        div()
            .id(format!("model-{model_id}"))
            .mb(px(6.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(if selected { theme::ACCENT } else { theme::BORDER })
            .bg(theme::BG_ELEVATED)
            .cursor_pointer()
            .hover(|s| s.bg(theme::BG_HOVER))
            .on_click(cx.listener(move |this, _, _, cx| this.select_model(model_id.clone(), cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .text_color(theme::TEXT)
                                    .child(display),
                            )
                            .child(self.tier_badge(tier)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::TEXT_MUTED)
                            .child(provider_name),
                    ),
            )
    }

    pub(super) fn render_chat(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let provider_name = self
            .selected_provider
            .as_deref()
            .and_then(|s| self.catalog.provider(s))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "No provider".to_string());
        let model = self.selected_model.clone().unwrap_or_else(|| "—".into());

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .child(self.render_chat_header(&provider_name, &model))
            .child(
                div()
                    .id("chat-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .py(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(self.messages.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(13.))
                                .text_color(theme::TEXT_MUTED)
                                .pt(px(24.))
                                .child("Pick a provider and model, then type a message below."),
                        )
                    })
                    .children(self.messages.iter().map(|m| self.render_message(m))),
            )
            .child(self.render_chat_composer(cx))
    }

    fn render_chat_header(&self, provider: &str, model: &str) -> impl IntoElement {
        let status = self.status.clone();
        div()
            .px(px(20.))
            .py(px(12.))
            .border_b_1()
            .border_color(theme::BORDER)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(theme::TEXT)
                            .child(provider.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::TEXT_MUTED)
                            .child(model.to_string()),
                    ),
            )
            .when_some(status, |el, status| {
                el.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::TEXT_MUTED)
                        .child(status),
                )
            })
    }

    fn render_message(&self, m: &free_llm_providers::ChatMessage) -> impl IntoElement {
        use free_llm_providers::ChatMessage;
        let (role, content) = match m {
            ChatMessage::System { content } => ("system", content),
            ChatMessage::User { content } => ("you", content),
            ChatMessage::Assistant { content } => ("assistant", content),
        };
        let accent = match role {
            "you" => theme::ACCENT,
            "assistant" => theme::SUCCESS,
            _ => theme::TEXT_MUTED,
        };
        div()
            .flex()
            .flex_row()
            .gap(px(10.))
            .child(
                div()
                    .w(px(64.))
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(accent)
                    .pt(px(2.))
                    .child(role),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.5))
                    .text_color(theme::TEXT)
                    .child(content.to_string()),
            )
    }

    fn render_chat_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let send_enabled = !self.streaming;
        div()
            .px(px(20.))
            .py(px(14.))
            .border_t_1()
            .border_color(theme::BORDER)
            .flex()
            .flex_row()
            .items_end()
            .gap(px(10.))
            .child(div().flex_1().child(self.chat_input.clone()))
            .child(self.send_button(send_enabled, cx))
    }

    fn send_button(&self, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let label = if self.streaming { "…" } else { "Send" };
        div()
            .id("send-button")
            .px(px(16.))
            .py(px(8.))
            .rounded(px(8.))
            .text_size(px(13.))
            .text_color(theme::TEXT)
            .bg(if enabled { theme::ACCENT } else { theme::BG_HOVER })
            .when(enabled, |el| el.cursor_pointer())
            .when(enabled, |el| {
                el.on_click(cx.listener(|this, _, window, cx| {
                    this.submit(&crate::app::Submit, window, cx)
                }))
            })
            .child(SharedString::from(label))
    }

    pub(super) fn render_provider_config(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let provider = self
            .selected_provider
            .as_deref()
            .and_then(|s| self.catalog.provider(s))
            .cloned();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .child(self.page_header("Provider setup"))
            .child(
                div()
                    .id("provider-config-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .py(px(16.))
                    .child(match provider {
                        Some(p) => self.provider_config_form(&p, cx).into_any_element(),
                        None => div()
                            .text_size(px(13.))
                            .text_color(theme::TEXT_MUTED)
                            .child("Select a provider from the sidebar to configure it.")
                            .into_any_element(),
                    }),
            )
    }

    fn provider_config_form(
        &self,
        p: &free_llm_catalog::Provider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_key = self.credentials.get_key(&p.slug).ok().flatten().is_some();

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme::TEXT)
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::TEXT_MUTED)
                            .child(format!(
                                "{} · {}",
                                kind_label(p.kind),
                                p.free_tier().label()
                            )),
                    ),
            )
            .child(self.provider_meta_grid(p))
            .child(self.api_key_section(has_key, cx))
            .child(self.base_url_section(cx))
            .when_some(self.config_status.clone(), |el, status| {
                el.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::ACCENT)
                        .child(status),
                )
            })
    }

    fn api_key_section(&self, has_key: bool, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::TEXT_MUTED)
                    .child(if has_key {
                        "API key — stored in the OS credential store."
                    } else {
                        "API key — not set."
                    }),
            )
            .child(div().child(self.key_input.clone()))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(self.small_button("cfg-save-key", "Save key", true, cx, "save_key"))
                    .child(self.small_button("cfg-remove-key", "Remove key", false, cx, "remove_key"))
                    .child(self.small_button("cfg-test-conn", "Test connection", false, cx, "test_conn")),
            )
    }

    fn base_url_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::TEXT_MUTED)
                    .child("Base URL override (optional)"),
            )
            .child(div().child(self.base_url_input.clone()))
            .child(self.small_button("cfg-save-url", "Save base URL", false, cx, "save_url"))
    }

    fn small_button(
        &self,
        id: &str,
        label: &str,
        primary: bool,
        cx: &mut Context<Self>,
        action: &'static str,
    ) -> impl IntoElement {
        div()
            .id(id.to_string())
            .px(px(12.))
            .py(px(7.))
            .rounded(px(7.))
            .text_size(px(12.5))
            .text_color(if primary { theme::TEXT } else { theme::TEXT_MUTED })
            .bg(if primary { theme::ACCENT } else { theme::BG_HOVER })
            .cursor_pointer()
            .when(action == "save_key", |el| {
                el.on_click(cx.listener(|this, _, _, cx| this.save_provider_key(cx)))
            })
            .when(action == "remove_key", |el| {
                el.on_click(cx.listener(|this, _, _, cx| this.remove_provider_key(cx)))
            })
            .when(action == "test_conn", |el| {
                el.on_click(cx.listener(|this, _, _, cx| this.test_connection(cx)))
            })
            .when(action == "save_url", |el| {
                el.on_click(cx.listener(|this, _, _, cx| this.save_base_url(cx)))
            })
            .child(SharedString::from(label))
    }

    fn provider_meta_grid(&self, p: &free_llm_catalog::Provider) -> impl IntoElement {
        let mut rows: Vec<(String, String)> = Vec::new();
        if let Some(c) = &p.category {
            rows.push(("Category".into(), c.clone()));
        }
        rows.push(("Signup".into(), signup_label(p.signup()).to_string()));
        rows.push(("Verified".into(), if p.verified { "yes" } else { "no" }.into()));
        if let Some(r) = &p.rate_limit {
            rows.push(("Rate limit".into(), r.clone()));
        }
        if let Some(d) = &p.daily_limit {
            rows.push(("Daily limit".into(), d.clone()));
        }
        if let Some(c) = &p.credits {
            rows.push(("Credits".into(), c.clone()));
        }
        if let Some(cd) = &p.credits_duration {
            rows.push(("Credits duration".into(), cd.clone()));
        }
        if p.anonymous_usable() {
            rows.push(("Anonymous".into(), "usable".into()));
        }
        if !p.needs.is_empty() {
            rows.push(("Requires".into(), p.needs.join(", ")));
        }

        div()
            .rounded(px(8.))
            .border_1()
            .border_color(theme::BORDER)
            .bg(theme::BG_ELEVATED)
            .px(px(14.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(rows.into_iter().map(|(k, v)| {
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .text_size(px(12.))
                    .child(div().text_color(theme::TEXT_MUTED).child(k))
                    .child(div().text_color(theme::TEXT).child(v))
            }))
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .child(self.page_header("Settings"))
            .child(
                div()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .py(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(theme::TEXT)
                                            .child("Ask before sending data to a provider"),
                                    )
                                    .child(self.consent_toggle(cx)),
                            )
                            .child(self.field_row("Temperature (0–2)", &self.temperature_input))
                            .child(self.field_row("Max tokens", &self.max_tokens_input))
                            .child(
                                div()
                                    .id("settings-save")
                                    .px(px(12.))
                                    .py(px(7.))
                                    .rounded(px(7.))
                                    .text_size(px(12.5))
                                    .text_color(theme::TEXT)
                                    .bg(theme::ACCENT)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_settings(cx);
                                    }))
                                    .child("Save settings"),
                            )
                            .when_some(self.config_status.clone(), |el, status| {
                                el.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme::ACCENT)
                                        .child(status),
                                )
                            }),
                    ),
            )
    }

    fn field_row(&self, label: &str, input: &Entity<TextInput>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::TEXT_MUTED)
                    .child(label.to_string()),
            )
            .child(div().child(input.clone()))
    }

    fn consent_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("consent-toggle")
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(if self.settings.consent_prompt {
                theme::SUCCESS
            } else {
                theme::TEXT_MUTED
            })
            .bg(theme::BG_HOVER)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_consent(cx)))
            .child(if self.settings.consent_prompt { "On" } else { "Off" })
    }
}

impl gpui::Render for App {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .bg(theme::BG)
            // Keybinding actions (enter -> submit, ctrl/cmd-n -> new chat)
            // are dispatched through the element tree; without these
            // listeners the registered bindings would be inert.
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::new_chat))
            .child(self.render_sidebar(cx))
            .child(match self.page {
                Page::Models => self.render_models(cx).into_any_element(),
                Page::Chat => self.render_chat(cx).into_any_element(),
                Page::ProviderConfig => self.render_provider_config(cx).into_any_element(),
                Page::Settings => self.render_settings(cx).into_any_element(),
            })
    }
}
