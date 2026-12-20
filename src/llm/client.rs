use std::time::Duration;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ChatCompletionResult {
    pub content: Option<String>,
    pub finish_reason: Option<String>,
    pub prompt_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct LlmHttpError {
    pub status: Option<u16>,
    pub message: String,
    pub retry_after_secs: Option<u64>,
    pub is_network: bool,
}

impl std::fmt::Display for LlmHttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = self.status {
            write!(f, "HTTP {s}: {}", self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for LlmHttpError {}

impl LlmHttpError {
    pub fn is_connectivity_error(&self) -> bool {
        if self.is_network {
            return true;
        }
        if let Some(status) = self.status {
            if status >= 500 || status == 404 {
                return true;
            }
        }
        let lower = self.message.to_lowercase();
        lower.contains("econnrefused")
            || lower.contains("timeout")
            || lower.contains("timed out")
            || lower.contains("network")
            || lower.contains("fetch failed")
            || lower.contains("connection refused")
    }

    pub fn is_rate_limit(&self) -> bool {
        self.status == Some(429) || self.message.to_lowercase().contains("rate_limit")
    }
}

pub async fn chat_completions(
    http: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    payload: &Value,
    timeout_ms: u64,
) -> Result<ChatCompletionResult, LlmHttpError> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let mut req = http
        .post(&url)
        .timeout(Duration::from_millis(timeout_ms))
        .header("Content-Type", "application/json")
        .json(payload);
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }

    let res = req.send().await.map_err(|e| LlmHttpError {
        status: e.status().map(|s| s.as_u16()),
        message: e.to_string(),
        retry_after_secs: None,
        is_network: e.is_connect() || e.is_timeout() || e.is_request(),
    })?;

    let status = res.status().as_u16();
    let retry_after_secs = res
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());

    let text = res.text().await.map_err(|e| LlmHttpError {
        status: Some(status),
        message: e.to_string(),
        retry_after_secs,
        is_network: true,
    })?;

    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let detail = json
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| json.get("message").and_then(Value::as_str))
            .map(String::from)
            .unwrap_or_else(|| {
                let snippet: String = text.chars().take(300).collect();
                if snippet.is_empty() {
                    format!("HTTP error {status}")
                } else {
                    snippet
                }
            });
        return Err(LlmHttpError {
            status: Some(status),
            message: detail,
            retry_after_secs,
            is_network: false,
        });
    }

    let choice = json.pointer("/choices/0");
    let content = choice
        .and_then(|c| c.pointer("/message/content"))
        .and_then(Value::as_str)
        .map(String::from);
    let finish_reason = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .map(String::from);
    let prompt_tokens = json
        .pointer("/usage/prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    Ok(ChatCompletionResult {
        content,
        finish_reason,
        prompt_tokens,
    })
}
