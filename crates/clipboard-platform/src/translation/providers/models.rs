use super::{LlmRoute, Result, TranslationError, agent, http, receive};
use crate::{http_proxy::ProxyMode, translation::LlmProtocol};
use serde::Deserialize;
use std::collections::HashSet;

const MAX_CATALOG_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PAGES: usize = 32;

#[derive(Deserialize)]
struct Page {
    data: Option<Vec<Model>>,
    models: Option<Vec<GeminiModel>>,
    has_more: Option<bool>,
    last_id: Option<String>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    error: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiModel {
    name: String,
    supported_generation_methods: Option<Vec<String>>,
}

impl LlmProtocol {
    /// Fetch IDs only. The catalog uses the same origin, credentials and proxy as translation.
    pub fn list_models(
        self,
        endpoint: &str,
        api_key: &str,
        proxy: ProxyMode,
        proxy_url: &str,
    ) -> Result<Vec<String>> {
        let base = self.url_for(endpoint, api_key, LlmRoute::Models)?;
        let client = agent(proxy, proxy_url, &base)?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        let mut next: Option<(&str, String)> = None;
        let mut remaining = MAX_CATALOG_BYTES;
        for _ in 0..MAX_PAGES {
            let mut page_url;
            let url = match next.take() {
                Some((param, token)) => {
                    page_url = base.clone();
                    page_url.query_pairs_mut().append_pair(param, &token);
                    if !seen.insert(token) {
                        return Err(TranslationError::InvalidResponse);
                    }
                    &page_url
                }
                None => &base,
            };
            let request = self
                .authenticated(http::Method::GET, url, api_key)?
                .body(Vec::new())
                .map_err(|_| TranslationError::InvalidEndpoint)?;
            let bytes = receive(&client, request, remaining)?;
            remaining -= bytes.len() as u64;
            let page: Page =
                serde_json::from_slice(&bytes).map_err(|_| TranslationError::InvalidResponse)?;
            next = page.append(self, &mut ids)?;
            if next.is_none() {
                ids.retain(|id| !id.trim().is_empty() && !id.chars().any(char::is_control));
                ids.sort_unstable();
                ids.dedup();
                return Ok(ids);
            }
        }
        Err(TranslationError::InvalidResponse)
    }
}

impl Page {
    fn append(
        self,
        protocol: LlmProtocol,
        ids: &mut Vec<String>,
    ) -> Result<Option<(&'static str, String)>> {
        if self.error.is_some() {
            return Err(TranslationError::Rejected);
        }
        if protocol == LlmProtocol::Gemini
            && let Some(models) = self.models
        {
            for model in models {
                if model.supported_generation_methods.is_some_and(|methods| {
                    !methods.iter().any(|method| method == "generateContent")
                }) {
                    continue;
                }
                let mut id = model.name;
                if id.starts_with("models/") {
                    id.drain(.."models/".len());
                }
                ids.push(id);
            }
            return Ok(self
                .next_page_token
                .filter(|s| !s.is_empty())
                .map(|s| ("pageToken", s)));
        }
        // Some multi-protocol gateways expose a common data[].id catalog under /v1.
        ids.extend(
            self.data
                .ok_or(TranslationError::InvalidResponse)?
                .into_iter()
                .map(|m| m.id),
        );
        if self.has_more == Some(true) {
            let id = self
                .last_id
                .filter(|id| !id.is_empty())
                .ok_or(TranslationError::InvalidResponse)?;
            return Ok(Some(("after_id", id)));
        }
        Ok(None)
    }
}
