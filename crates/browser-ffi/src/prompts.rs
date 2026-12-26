//! Questions to the user: who asks, and which answers are known already.

use std::collections::HashMap;

use browser_core::{BrowserConfig, ExternalLink, Tab};
use browser_engine::PromptAnswer as EngineAnswer;

use crate::services::Services;
use crate::types::{Permission, Prompt, PromptAnswer, PromptKind};

/// Prompts of the browser itself have ids from here on; those of the engine count up
/// from zero.
const FIRST_OWN_ID: u64 = 1 << 62;

#[derive(Default)]
pub(crate) struct Prompts {
    permissions: HashMap<u64, Asked>,
    own_ids: u64,
    /// The link that waits for the user's consent. Only one, or pages could bury the
    /// user in questions.
    offer: Option<u64>,
}

struct Asked {
    host: String,
    private: bool,
    permission: Permission,
}

pub(crate) enum Resolution {
    Ask(Prompt),
    /// The user answered this before and wanted it to be remembered.
    Known(EngineAnswer),
}

impl Prompts {
    pub fn ask(
        &mut self,
        tab: &Tab,
        id: u64,
        prompt: browser_engine::Prompt,
        services: &Services,
        config: &BrowserConfig,
    ) -> Resolution {
        let (host, private) = (host_of(tab), tab.is_private());
        let kind = PromptKind::from(prompt);
        if let (PromptKind::Permission { permission }, Some(host)) = (&kind, &host) {
            let stored = if private {
                services.private.permission(host, permission.key())
            } else {
                services.storage.permission(host, permission.key())
            };
            match stored {
                Ok(Some(allowed)) => return Resolution::Known(EngineAnswer::Allow(allowed)),
                Ok(None) if is_refused(*permission, config) => {
                    return Resolution::Known(EngineAnswer::Allow(false));
                }
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "could not look up a permission"),
            }
            let asked = Asked { host: host.clone(), private, permission: *permission };
            self.permissions.insert(id, asked);
        }
        Resolution::Ask(Prompt { id, host, private, kind })
    }

    /// Asks whether to open a link in another app.
    pub fn offer(&mut self, tab: &Tab, link: &ExternalLink) -> Option<Prompt> {
        if self.offer.is_some() {
            return None;
        }
        let id = self.next_own_id();
        self.offer = Some(id);
        let kind = PromptKind::ExternalLink {
            url: link.url.to_string(),
            scheme: link.scheme.clone(),
            target: link.display(),
            fallback: link.fallback.as_ref().map(ToString::to_string),
        };
        Some(Prompt { id, host: host_of(tab), private: tab.is_private(), kind })
    }

    pub fn ask_where_to_save(
        &mut self,
        host: Option<String>,
        private: bool,
        file_name: String,
        total: Option<u64>,
    ) -> Prompt {
        let kind = PromptKind::SaveFile { file_name, total };
        Prompt { id: self.next_own_id(), host, private, kind }
    }

    fn next_own_id(&mut self) -> u64 {
        self.own_ids += 1;
        FIRST_OWN_ID + self.own_ids
    }

    /// Returns what to tell the engine, if it was the one who asked.
    pub fn answer(
        &mut self,
        id: u64,
        answer: PromptAnswer,
        services: &Services,
    ) -> Option<EngineAnswer> {
        if id >= FIRST_OWN_ID {
            if self.offer == Some(id) {
                self.offer = None;
            }
            return None;
        }
        if let (Some(asked), PromptAnswer::Permission { allow, remember: true }) =
            (self.permissions.remove(&id), &answer)
        {
            let (host, key) = (&asked.host, asked.permission.key());
            let saved = if asked.private {
                services.private.set_permission(host, key, *allow)
            } else {
                services.storage.set_permission(host, key, *allow)
            };
            if let Err(error) = saved {
                tracing::error!(%error, "could not remember a permission");
            }
        }
        Some(answer.into())
    }

    pub fn forget(&mut self, id: u64) {
        self.permissions.remove(&id);
    }

    pub fn withdraw_offer(&mut self) -> Option<u64> {
        self.offer.take()
    }
}

/// Whether the user never wants to be asked about this.
fn is_refused(permission: Permission, config: &BrowserConfig) -> bool {
    match permission {
        Permission::Geolocation => config.block_location,
        Permission::Camera => config.block_camera,
        Permission::Microphone => config.block_microphone,
        Permission::CameraAndMicrophone => config.block_camera || config.block_microphone,
        Permission::Notifications => config.block_notifications,
    }
}

/// `None` while the tab is on its way to another app: `details` in `market://details` is no site.
fn host_of(tab: &Tab) -> Option<String> {
    tab.url().filter(|url| matches!(url.scheme(), "http" | "https"))?.host_str().map(str::to_owned)
}
