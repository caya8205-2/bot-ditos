use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::config::ConfigStore;
use crate::llm::catalog::ModelCatalog;
use crate::llm::client::LlmHttpError;

pub fn build_thinking_params(
    catalog: &ModelCatalog,
    config: &ConfigStore,
    model_name: &str,
    disable_override: Option<bool>,
) -> Map<String, Value> {
    let mut map = Map::new();
    let disable = disable_override.unwrap_or(config.data.thinking.disable);
    if !disable {
        return map;
    }

    let info = catalog.lookup_thinking_info_sync(config, model_name);
    let lower = model_name.to_lowercase();

    let Some(info) = info else {
        if lower.contains("nemotron") {
            map.insert("reasoning_effort".into(), json!("none"));
        } else if lower.contains("deepseek-r1") || lower.contains("deepseek-reasoner") {
            map.insert("thinking".into(), json!({ "type": "disabled" }));
        } else if lower.contains("qwq") {
            map.insert("enable_thinking".into(), json!(false));
        } else if lower.contains("glm-5") || lower.contains("glm") {
            map.insert("reasoning_effort".into(), json!("low"));
        }
        return map;
    };

    if !info.reasoning {
        return map;
    }

    if !info.can_disable {
        if info.effort_supported || lower.contains("glm") {
            map.insert("reasoning_effort".into(), json!("low"));
        }
        return map;
    }

    match info.format.as_deref().unwrap_or("null") {
        "deepseek" | "claude-adaptive" | "claude-budget" | "kimi" | "zai" => {
            map.insert("thinking".into(), json!({ "type": "disabled" }));
        }
        "qwen" => {
            map.insert("enable_thinking".into(), json!(false));
        }
        "openai" | "gemini-level" | "null" => {
            map.insert("reasoning_effort".into(), json!("none"));
        }
        "minimax" => {}
        _ => {}
    }
    map
}

pub fn is_thinking_param_rejection(err: &LlmHttpError) -> bool {
    if let Some(status) = err.status {
        if status != 400 && status != 422 {
            return false;
        }
    }
    let detail = err.message.to_lowercase();
    if detail.is_empty() {
        return false;
    }
    let mentions_param = ["thinking", "reasoning_effort", "enable_thinking", "reasoning"]
        .iter()
        .any(|p| detail.contains(p));
    let looks_like_rejection = [
        "invalid",
        "unsupported",
        "not support",
        "unknown",
        "unrecognized",
        "not allowed",
        "unexpected",
        "extra",
        "failed",
    ]
    .iter()
    .any(|w| detail.contains(w));
    mentions_param && looks_like_rejection
}

pub fn strip_reasoning(text: &str) -> String {
    static CLOSED_RE: OnceLock<Vec<Regex>> = OnceLock::new();
    static OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static BRACKET_RE: OnceLock<Regex> = OnceLock::new();

    let closed_res = CLOSED_RE.get_or_init(|| {
        ["think", "thinking", "reasoning", "analysis", "scratchpad"]
            .iter()
            .map(|tag| Regex::new(&format!(r"(?is)<{tag}>.*?</{tag}>")).unwrap())
            .collect()
    });
    let open_re = OPEN_RE.get_or_init(|| {
        Regex::new(r"(?is)<(think|thinking|reasoning|analysis|scratchpad)>.*$").unwrap()
    });
    let bracket_re = BRACKET_RE.get_or_init(|| Regex::new(r"^\s*【[^】]{0,40}】\s*").unwrap());

    let mut out = text.to_string();
    for re in closed_res {
        out = re.replace_all(&out, "").to_string();
    }
    out = open_re.replace_all(&out, "").to_string();
    out = bracket_re.replace(&out, "").to_string();
    out.trim().to_string()
}

pub fn is_thinking_unavoidable(catalog: &ModelCatalog, config: &ConfigStore, model_name: &str) -> bool {
    if model_name.is_empty() {
        return false;
    }
    match catalog.lookup_thinking_info_sync(config, model_name) {
        None => {
            let lower = model_name.to_lowercase();
            lower.contains("glm-5") || lower.contains("minimax")
        }
        Some(info) => info.reasoning && !info.can_disable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::catalog::{ModelCapEntry, ThinkingInfo};
    use std::collections::HashMap;
    use std::path::PathBuf;

    #[test]
    fn strip_reasoning_removes_closed_open_and_header_blocks() {
        assert_eq!(strip_reasoning("<think>hmm</think> halo bre"), "halo bre");
        assert_eq!(strip_reasoning("ok <thinking>stuck forever"), "ok");
        assert_eq!(strip_reasoning("【Analisis】jawabannya 42"), "jawabannya 42");
    }

    #[test]
    fn builds_thinking_params_from_catalog_and_fallbacks() {
        let catalog = ModelCatalog::new();
        let cfg = ConfigStore {
            path: PathBuf::from("none.yaml"),
            data: crate::config::BotConfig::default(),
            overrides: HashMap::new(),
            last_error: None,
        };
        assert_eq!(
            build_thinking_params(&catalog, &cfg, "nvidia/nemotron-3", None)
                .get("reasoning_effort")
                .and_then(Value::as_str),
            Some("none")
        );
        assert_eq!(
            Value::Object(build_thinking_params(&catalog, &cfg, "deepseek-r1", None))
                .pointer("/thinking/type")
                .and_then(Value::as_str),
            Some("disabled")
        );
        assert_eq!(
            build_thinking_params(&catalog, &cfg, "qwq-32b", None)
                .get("enable_thinking")
                .and_then(Value::as_bool),
            Some(false)
        );

        let mut cfg_with_provider = cfg;
        cfg_with_provider.data.providers.push(crate::config::ProviderConfig {
            name: "p".into(),
            base_url: "https://p.test/v1".into(),
            key_env: String::new(),
        });
        cfg_with_provider.data.model.provider = Some("p".into());
        let mut by_id = HashMap::new();
        by_id.insert(
            "minimax/m1".into(),
            ModelCapEntry {
                vision: false,
                video: false,
                provider_base_url: "https://p.test/v1".into(),
                thinking: ThinkingInfo {
                    reasoning: true,
                    format: Some("minimax".into()),
                    can_disable: true,
                    effort_supported: false,
                    known: true,
                },
            },
        );
        catalog.insert_cache("https://p.test/v1", by_id);
        assert!(build_thinking_params(&catalog, &cfg_with_provider, "minimax/m1", None).is_empty());
    }

    #[test]
    fn detects_thinking_param_rejection_only_on_400_422() {
        let err_400 = LlmHttpError {
            status: Some(400),
            message: "Unsupported parameter: reasoning_effort".into(),
            retry_after_secs: None,
            is_network: false,
        };
        assert!(is_thinking_param_rejection(&err_400));

        let err_500 = LlmHttpError {
            status: Some(500),
            message: "Unsupported parameter: reasoning_effort".into(),
            retry_after_secs: None,
            is_network: false,
        };
        assert!(!is_thinking_param_rejection(&err_500));
    }
}
