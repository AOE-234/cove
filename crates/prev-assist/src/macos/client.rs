use super::*;
use http::{Request, Session};
use std::collections::HashSet;
use stream::{Decoder, invalid};

pub(crate) struct Client {
    session: Session,
    headers: Vec<(&'static str, String)>,
}

fn base(provider: Provider, address: Option<&str>) -> &str {
    let url = address
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match provider {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::Gemini => "https://generativelanguage.googleapis.com",
            _ => provider.default_address().unwrap(),
        })
        .trim_end_matches('/');
    match provider {
        Provider::Anthropic => ["/v1/messages", "/messages", "/v1"]
            .iter()
            .find_map(|suffix| url.strip_suffix(suffix))
            .unwrap_or(url),
        Provider::Gemini => url.strip_suffix("/v1beta").unwrap_or(url),
        _ => url,
    }
}

pub(super) fn encode(value: &str) -> String {
    let mut out = String::new();
    for c in value.bytes() {
        match c {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(c as char)
            }
            _ => {
                use std::fmt::Write;
                write!(out, "%{c:02X}").unwrap();
            }
        }
    }
    out
}

impl Client {
    pub(crate) fn new(provider: Provider, key: Option<&str>) -> Result<Self, Problem> {
        let key = key.unwrap_or_default().trim();
        if provider.needs_key() && key.is_empty() {
            return Err(Problem::Key);
        }
        let headers = match provider {
            Provider::Anthropic => vec![
                ("x-api-key", key.into()),
                ("anthropic-version", "2023-06-01".into()),
            ],
            Provider::Gemini => vec![("x-goog-api-key", key.into())],
            Provider::OpenAi | Provider::OpenAiCompatible if !key.is_empty() => {
                vec![("Authorization", format!("Bearer {key}"))]
            }
            _ => vec![],
        };
        Ok(Self {
            session: Session::new(),
            headers,
        })
    }

    pub(crate) fn probe(&self, url: &str, timeout: Duration) -> bool {
        self.session
            .send(
                Request {
                    url,
                    body: None,
                    headers: &self.headers,
                    timeout,
                },
                &Turn {
                    control: &Control::default(),
                    generation: 0,
                },
                |_| Ok(()),
            )
            .is_ok()
    }
    pub(crate) fn json(&self, url: &str, body: Option<&Value>) -> Result<Value, Problem> {
        let mut bytes = vec![];
        self.session.send(
            Request {
                url,
                body,
                headers: &self.headers,
                timeout: Duration::from_secs(10),
            },
            &Turn {
                control: &Control::default(),
                generation: 0,
            },
            |chunk| {
                bytes.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }
    pub(super) fn complete(
        &self,
        choice: &ModelChoice,
        path: String,
        body: Value,
        stream: bool,
        turn: &Turn<'_>,
        emit: &dyn Fn(Event),
    ) -> Result<Reply, Problem> {
        let url = format!("{}{path}", base(choice.provider, choice.address.as_deref()));
        let mut decoder = Decoder::new(choice.provider, stream, emit);
        self.session.send(
            Request {
                url: &url,
                headers: &self.headers,
                body: Some(&body),
                timeout: Duration::from_secs(300),
            },
            turn,
            |bytes| decoder.feed(bytes),
        )?;
        decoder.finish()
    }
}

pub(crate) fn listed_models(
    provider: Provider,
    key: Option<&str>,
    address: Option<&str>,
) -> Result<Vec<ModelInfo>, Problem> {
    let client = Client::new(provider, key)?;
    let (path, collection, cursor) = match provider {
        Provider::Anthropic => ("/v1/models", "data", "after_id"),
        Provider::Gemini => ("/v1beta/models", "models", "pageToken"),
        _ => ("/models", "data", ""),
    };
    let url = format!("{}{path}", base(provider, address));
    let mut next = url.clone();
    let mut seen = HashSet::new();
    let mut models = vec![];
    loop {
        let page = client.json(&next, None)?;
        for row in page[collection].as_array().ok_or_else(invalid)? {
            let gemini = provider == Provider::Gemini;
            if gemini
                && !row["supportedGenerationMethods"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v == "generateContent"))
            {
                continue;
            }
            let Some(id) = row[if gemini { "name" } else { "id" }].as_str() else {
                continue;
            };
            if !models::chats(provider, id) {
                continue;
            }
            let id = id.trim_start_matches("models/").to_string();
            let name = row[if gemini {
                "displayName"
            } else {
                "display_name"
            }]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| models::friendly_name(provider, &id));
            let context = row[if gemini {
                "inputTokenLimit"
            } else {
                "context_length"
            }]
            .as_u64()
            .and_then(|n| n.try_into().ok());
            let date = row["created_at"].as_str().unwrap_or_default().to_owned();
            let created = row["created"].as_u64().unwrap_or_default();
            models.push((
                (date, created),
                ModelInfo {
                    id,
                    name,
                    context,
                    tools: provider.needs_key().then_some(true),
                    vision: provider.needs_key().then_some(true),
                    recommended: false,
                },
            ));
        }
        let token = match provider {
            Provider::Anthropic if page["has_more"] == true => {
                Some(page["last_id"].as_str().ok_or_else(invalid)?)
            }
            Provider::Gemini => page["nextPageToken"].as_str(),
            _ => None,
        };
        let Some(token) = token.filter(|t| !t.is_empty()) else {
            break;
        };
        if !seen.insert(token.to_owned()) {
            return Err(invalid());
        }
        next = format!("{url}?{cursor}={}", encode(token));
    }
    models.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(models.into_iter().map(|(_, m)| m).collect())
}
