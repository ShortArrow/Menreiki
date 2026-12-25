//! Thin client for an OpenAI-compatible inference API running on this
//! machine.
//!
//! The endpoint is restricted to localhost by construction: confidential
//! text must never leave the machine, so a client that could be pointed at
//! a remote host is not offered at all. llama.cpp server, Ollama,
//! LM Studio, and mistral.rs all expose this API shape, which keeps
//! Menreiki independent of any specific model or runtime.

use std::time::Duration;

use serde::Deserialize;

mod assist;

pub use assist::{
    detect_candidates, detect_candidates_in_image, parse_candidates, parse_suggestions,
    suggest_replacements, CandidateDetector, ImageCandidateDetector, LlmCandidate,
};

/// Why an inference client could not be built or a request did not yield an answer.
#[derive(Debug, thiserror::Error)]
pub enum InferenceError {
    #[error("inference endpoint must be on this machine (localhost / 127.0.0.1 / ::1): {0}")]
    NotLocal(String),
    #[error("endpoint URL is invalid: {0}")]
    InvalidUrl(String),
    #[error("model name is not configured")]
    ModelMissing,
    #[error("request failed: {0}")]
    Request(String),
    #[error("response is not usable: {0}")]
    Response(String),
}

/// Chat-completion client bound to one local endpoint and model name.
pub struct InferenceClient {
    base_url: String,
    model: String,
    agent: ureq::Agent,
}

impl InferenceClient {
    /// Connects to an OpenAI-compatible endpoint, e.g.
    /// `http://localhost:11434/v1` (Ollama) or `http://localhost:1234/v1`
    /// (LM Studio). Refuses any host other than the local machine.
    pub fn new(base_url: &str, model: &str) -> Result<Self, InferenceError> {
        ensure_local(base_url)?;
        if model.trim().is_empty() {
            return Err(InferenceError::ModelMissing);
        }
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(300))
                .build(),
        })
    }

    /// One chat-completion round trip, returning the assistant's text.
    pub fn chat(&self, system: &str, user: &str) -> Result<String, InferenceError> {
        self.complete(system, serde_json::Value::String(user.to_string()))
    }

    /// Like [`Self::chat`], with a PNG attached as vision input (data URL
    /// in the OpenAI-compatible image content format). Requires the
    /// configured model to be a vision model.
    pub fn chat_with_image(
        &self,
        system: &str,
        user: &str,
        png: &[u8],
    ) -> Result<String, InferenceError> {
        use base64::Engine;
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
        let content = serde_json::json!([
            { "type": "text", "text": user },
            { "type": "image_url", "image_url": { "url": data_url } },
        ]);
        self.complete(system, content)
    }

    fn complete(
        &self,
        system: &str,
        user_content: serde_json::Value,
    ) -> Result<String, InferenceError> {
        #[derive(Deserialize)]
        struct Completion {
            choices: Vec<Choice>,
        }
        #[derive(Deserialize)]
        struct Choice {
            message: Message,
        }
        #[derive(Deserialize)]
        struct Message {
            content: String,
        }

        let body = serde_json::json!({
            "model": self.model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user_content },
            ],
            "temperature": 0.1,
        });
        let completion: Completion = self
            .agent
            .post(&format!("{}/chat/completions", self.base_url))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
            .map_err(|error| InferenceError::Request(error.to_string()))?
            .into_json()
            .map_err(|error| InferenceError::Response(error.to_string()))?;
        completion
            .choices
            .into_iter()
            .next()
            .map(|choice| choice.message.content)
            .ok_or_else(|| InferenceError::Response("no choices in completion".to_string()))
    }
}

/// Lists the model ids the endpoint offers, via the OpenAI-compatible
/// `GET /models`. Needs no model configured — it exists so a settings UI can
/// offer the installed models to pick from instead of asking the user to type
/// a name. The endpoint is still restricted to this machine.
pub fn list_models(base_url: &str) -> Result<Vec<String>, InferenceError> {
    ensure_local(base_url)?;
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let body = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
        .get(&url)
        .call()
        .map_err(|error| InferenceError::Request(error.to_string()))?
        .into_string()
        .map_err(|error| InferenceError::Response(error.to_string()))?;
    parse_models(&body)
}

/// Extracts the model ids from an OpenAI-compatible `/models` response
/// (`{ "data": [ { "id": ... }, ... ] }`), dropping blanks and duplicates
/// while preserving the endpoint's order.
pub fn parse_models(body: &str) -> Result<Vec<String>, InferenceError> {
    #[derive(Deserialize)]
    struct Models {
        data: Vec<Model>,
    }
    #[derive(Deserialize)]
    struct Model {
        id: String,
    }
    let models: Models =
        serde_json::from_str(body).map_err(|error| InferenceError::Response(error.to_string()))?;
    let mut ids = Vec::new();
    for model in models.data {
        let id = model.id.trim().to_string();
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// Refuses a URL whose host is not this machine. The host is read with the
/// parser the HTTP client connects by, so the two cannot disagree about
/// which part of the URL is the host.
fn ensure_local(url: &str) -> Result<(), InferenceError> {
    let invalid = || InferenceError::InvalidUrl(url.to_string());
    let parsed = url::Url::parse(url).map_err(|_| invalid())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(invalid());
    }
    let host = parsed.host_str().ok_or_else(invalid)?;
    if LOCAL_HOSTS.contains(&host) {
        Ok(())
    } else {
        Err(InferenceError::NotLocal(host.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_endpoints_are_accepted() {
        for url in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:8080/v1",
        ] {
            assert!(InferenceClient::new(url, "some-model").is_ok(), "{url}");
        }
    }

    #[test]
    fn remote_endpoints_are_refused() {
        for url in [
            "http://api.openai.com/v1",
            "https://example.com/v1",
            "http://192.168.1.10:11434/v1",
            "http://localhost.evil.example/v1",
        ] {
            assert!(
                matches!(
                    InferenceClient::new(url, "some-model"),
                    Err(InferenceError::NotLocal(_))
                ),
                "{url}"
            );
        }
    }

    #[test]
    fn a_local_name_in_the_userinfo_does_not_make_a_remote_host_local() {
        for url in [
            "http://localhost:80@example.com/v1",
            "http://127.0.0.1:1234@example.com:11434/v1",
            "http://localhost@example.com/v1",
            "http://[::1]@example.com/v1",
        ] {
            assert!(
                matches!(
                    InferenceClient::new(url, "some-model"),
                    Err(InferenceError::NotLocal(_))
                ),
                "{url}"
            );
        }
    }

    #[test]
    fn parses_model_ids_in_order_dropping_blanks_and_dupes() {
        let body = r#"{"object":"list","data":[
            {"id":"qwen3","object":"model"},
            {"id":"  ","object":"model"},
            {"id":"llava","object":"model"},
            {"id":"qwen3","object":"model"}
        ]}"#;

        let ids = parse_models(body).unwrap();

        assert_eq!(ids, vec!["qwen3".to_string(), "llava".to_string()]);
    }

    #[test]
    fn a_non_model_list_response_is_an_error() {
        assert!(parse_models("not json").is_err());
    }

    #[test]
    fn listing_models_refuses_a_remote_endpoint() {
        assert!(matches!(
            list_models("https://api.openai.com/v1"),
            Err(InferenceError::NotLocal(_))
        ));
    }

    #[test]
    fn a_model_name_is_required() {
        assert!(matches!(
            InferenceClient::new("http://localhost:11434/v1", "  "),
            Err(InferenceError::ModelMissing)
        ));
    }
}
