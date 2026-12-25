use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use dashmap::DashMap;
use serde_json::Value;

use crate::config::{read_env, ConfigStore};
use crate::db::now_ms;
use crate::llm::catalog::ModelCatalog;
use crate::llm::client::{chat_completions, ChatCompletionResult, LlmHttpError};
use crate::llm::thinking::{build_thinking_params, is_thinking_param_rejection, strip_reasoning};

#[derive(Debug, Clone)]
pub struct RouterChainEntry {
    pub model: String,
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub is_fallback_provider: bool,
}

#[derive(Debug, Clone)]
pub struct BoundModelInfo {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub supports_vision: bool,
    pub supports_video: bool,
}

#[derive(Debug, Clone)]
pub struct ActiveChatModelInfo {
    pub provider: String,
    pub base_url: Option<String>,
    pub model: String,
    pub supports_vision: bool,
    pub is_router_fallback: bool,
    pub is_fallback_provider: bool,
}

#[derive(Debug, Clone)]
pub struct LlmProviderStatus {
    pub primary_model: String,
    pub primary_base_url: String,
    pub primary_on_cooldown: bool,
    pub secondary_configured: bool,
    pub secondary_model: Option<String>,
    pub secondary_base_url: String,
    pub secondary_dedicated: bool,
    pub secondary_on_cooldown: bool,
    pub chain: Vec<String>,
    pub active_model: String,
    pub active_provider: String,
    pub groq_model: String,
    pub groq_available: bool,
    pub router_cooldown_ms: u64,
}

pub struct GroqKeyState {
    pub key: String,
    pub cooldown_until: AtomicI64,
}

pub struct LlmService {
    pub http: reqwest::Client,
    pub config: Arc<RwLock<ConfigStore>>,
    pub catalog: Arc<ModelCatalog>,
    model_cooldown_until: DashMap<String, i64>,
    last_model_errors: DashMap<String, String>,
    niner_unavailable_until: AtomicI64,
    groq_keys: Vec<GroqKeyState>,
    groq_idx: AtomicUsize,
}

impl LlmService {
    pub fn new(http: reqwest::Client, config: Arc<RwLock<ConfigStore>>) -> Self {
        let groq_keys = [
            "GROQ_API_KEY",
            "GROQ_API_KEY_BACKUP",
            "GROQ_API_KEY_BACKUP_1",
            "GROQ_API_KEY_BACKUP_2",
        ]
        .iter()
        .filter_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .map(|key| GroqKeyState {
            key,
            cooldown_until: AtomicI64::new(0),
        })
        .collect();

        Self {
            http,
            config,
            catalog: Arc::new(ModelCatalog::new()),
            model_cooldown_until: DashMap::new(),
            last_model_errors: DashMap::new(),
            niner_unavailable_until: AtomicI64::new(0),
            groq_keys,
            groq_idx: AtomicUsize::new(0),
        }
    }

    #[cfg(test)]
    pub fn new_with_groq_keys(
        http: reqwest::Client,
        config: Arc<RwLock<ConfigStore>>,
        keys: Vec<String>,
    ) -> Self {
        let groq_keys = keys
            .into_iter()
            .map(|key| GroqKeyState {
                key,
                cooldown_until: AtomicI64::new(0),
            })
            .collect();
        Self {
            http,
            config,
            catalog: Arc::new(ModelCatalog::new()),
            model_cooldown_until: DashMap::new(),
            last_model_errors: DashMap::new(),
            niner_unavailable_until: AtomicI64::new(0),
            groq_keys,
            groq_idx: AtomicUsize::new(0),
        }
    }

    pub fn timeout_ms(&self) -> u64 {
        read_env(&["NINER_TIMEOUT_MS", "9ROUTER_TIMEOUT_MS"])
            .parse::<u64>()
            .unwrap_or(120_000)
    }

    pub fn router_cooldown_ms(&self) -> u64 {
        self.config
            .read()
            .unwrap()
            .data
            .cooldown
            .router_ms
            .max(10_000)
    }

    pub fn get_router_provider_chain(&self) -> Vec<RouterChainEntry> {
        let cfg = self.config.read().unwrap();
        let primary_model = cfg.get_active_model();
        let primary_prov = cfg.get_active_provider();
        let (p_base, p_key) = primary_prov
            .as_ref()
            .map(|p| (p.base_url.clone(), p.api_key.clone()))
            .unwrap_or_default();

        let mut chain = Vec::new();
        if !primary_model.is_empty() && !p_base.is_empty() {
            chain.push(RouterChainEntry {
                model: primary_model.clone(),
                provider: "niner-primary".into(),
                base_url: p_base.clone(),
                api_key: p_key.clone(),
                is_fallback_provider: false,
            });
        }

        let fallback_model = cfg
            .get_target_value("fallback")
            .0
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let env = read_env(&["NINER_FALLBACK_MODEL", "9ROUTER_FALLBACK_MODEL"]);
                if env.is_empty() {
                    None
                } else {
                    Some(env)
                }
            });

        if let Some(fb_model) = fallback_model {
            if fb_model != primary_model {
                if let Some(fb_prov) = cfg.get_fallback_provider() {
                    chain.push(RouterChainEntry {
                        model: fb_model,
                        provider: fb_prov.name,
                        base_url: fb_prov.base_url,
                        api_key: fb_prov.api_key,
                        is_fallback_provider: true,
                    });
                } else if !p_base.is_empty() {
                    chain.push(RouterChainEntry {
                        model: fb_model,
                        provider: primary_prov
                            .map(|p| p.name)
                            .unwrap_or_else(|| "niner-primary".into()),
                        base_url: p_base,
                        api_key: p_key,
                        is_fallback_provider: false,
                    });
                }
            }
        }

        chain
    }

    fn is_model_on_cooldown(&self, model: &str) -> bool {
        let Some(until) = self.model_cooldown_until.get(model).map(|v| *v) else {
            return false;
        };
        if now_ms() >= until {
            self.model_cooldown_until.remove(model);
            return false;
        }
        true
    }

    fn mark_model_unavailable(&self, model: &str, err: &str) {
        let cd = self.router_cooldown_ms();
        self.last_model_errors.insert(model.to_string(), err.to_string());
        self.model_cooldown_until
            .insert(model.to_string(), now_ms() + cd as i64);
        eprintln!(
            "[LLM] Model {model} unavailable: {err}. Cooldown {}s.",
            cd.div_ceil(1000)
        );
    }

    fn mark_niner_unavailable(&self, err: &str) {
        let cd = self.router_cooldown_ms();
        self.niner_unavailable_until
            .store(now_ms() + cd as i64, Ordering::SeqCst);
        eprintln!(
            "[LLM] Router unavailable: {err}. Semua model router di-cooldown {}s, pakai Groq.",
            cd.div_ceil(1000)
        );
    }

    pub fn get_active_chat_model_info(&self) -> ActiveChatModelInfo {
        let now = now_ms();
        let chain = self.get_router_provider_chain();
        if !chain.is_empty() && now >= self.niner_unavailable_until.load(Ordering::SeqCst) {
            if let Some(active) = chain.iter().find(|e| !self.is_model_on_cooldown(&e.model)) {
                let primary_model = self.config.read().unwrap().get_active_model();
                let supports_vision = self
                    .catalog
                    .is_vision_supported_sync(&self.http, &self.config, &active.model);
                return ActiveChatModelInfo {
                    provider: active.provider.clone(),
                    base_url: Some(active.base_url.clone()),
                    model: active.model.clone(),
                    supports_vision,
                    is_router_fallback: active.model != primary_model,
                    is_fallback_provider: active.is_fallback_provider,
                };
            }
        }
        let groq_model = self.config.read().unwrap().get_groq_model();
        let supports_vision = self
            .catalog
            .is_vision_supported_sync(&self.http, &self.config, &groq_model);
        ActiveChatModelInfo {
            provider: "groq".into(),
            base_url: None,
            model: groq_model,
            supports_vision,
            is_router_fallback: false,
            is_fallback_provider: false,
        }
    }

    pub async fn get_active_vision_provider(&self) -> Option<(String, String, String)> {
        let now = now_ms();
        let chain = self.get_router_provider_chain();
        if !chain.is_empty() && now >= self.niner_unavailable_until.load(Ordering::SeqCst) {
            if let Some(active) = chain.iter().find(|e| !self.is_model_on_cooldown(&e.model)) {
                return if self
                    .catalog
                    .is_vision_supported_async(&self.http, &self.config, &active.model)
                    .await
                {
                    Some((
                        active.base_url.clone(),
                        active.api_key.clone(),
                        active.model.clone(),
                    ))
                } else {
                    None
                };
            }
        }
        if !self.groq_keys.is_empty() {
            let groq_model = self.config.read().unwrap().get_groq_model();
            if self
                .catalog
                .is_vision_supported_async(&self.http, &self.config, &groq_model)
                .await
            {
                let idx = self.pick_groq_key_index();
                return Some((
                    "https://api.groq.com/openai/v1".into(),
                    self.groq_keys[idx].key.clone(),
                    groq_model,
                ));
            }
        }
        None
    }

    pub fn get_provider_status(&self) -> LlmProviderStatus {
        let cfg = self.config.read().unwrap();
        let primary_model = cfg.get_active_model();
        let primary_base_url = cfg
            .get_active_provider()
            .map(|p| p.base_url)
            .unwrap_or_default();
        let secondary_model = cfg.get_target_value("fallback").0.filter(|s| !s.is_empty());
        let fb_prov = cfg.get_fallback_provider();
        let secondary_dedicated = fb_prov.is_some();
        let secondary_base_url = fb_prov
            .map(|p| p.base_url)
            .unwrap_or_else(|| primary_base_url.clone());
        let groq_model = cfg.get_groq_model();
        let router_cooldown_ms = cfg.data.cooldown.router_ms.max(10_000);
        drop(cfg);

        let chain = self.get_router_provider_chain();
        let active = self.get_active_chat_model_info();
        LlmProviderStatus {
            primary_on_cooldown: self.is_model_on_cooldown(&primary_model),
            primary_model,
            primary_base_url,
            secondary_configured: secondary_model.is_some(),
            secondary_on_cooldown: secondary_model
                .as_deref()
                .is_some_and(|m| self.is_model_on_cooldown(m)),
            secondary_model,
            secondary_base_url,
            secondary_dedicated,
            chain: chain.into_iter().map(|e| e.model).collect(),
            active_model: active.model,
            active_provider: active.provider,
            groq_model,
            groq_available: !self.groq_keys.is_empty(),
            router_cooldown_ms,
        }
    }

    pub async fn call_with_fallback<F>(&self, build_payload: F) -> anyhow::Result<ChatCompletionResult>
    where
        F: Fn(&BoundModelInfo) -> Value,
    {
        let http = self.http.clone();
        self.call_with_fallback_exec(
            build_payload,
            |base_url, api_key, payload, timeout_ms| {
                let http = http.clone();
                let base = base_url.to_string();
                let key = api_key.to_string();
                Box::pin(async move { chat_completions(&http, &base, &key, &payload, timeout_ms).await })
            },
        )
        .await
    }

    pub async fn call_with_fallback_exec<F, E>(&self, build_payload: F, exec: E) -> anyhow::Result<ChatCompletionResult>
    where
        F: Fn(&BoundModelInfo) -> Value,
        E: for<'a> Fn(
            &'a str,
            &'a str,
            Value,
            u64,
        ) -> Pin<Box<dyn Future<Output = Result<ChatCompletionResult, LlmHttpError>> + Send + 'a>>,
    {
        let chain = self.get_router_provider_chain();
        let timeout_ms = self.timeout_ms();
        let now = now_ms();

        let all_on_cooldown = !chain.is_empty() && chain.iter().all(|e| self.is_model_on_cooldown(&e.model));
        let router_ready = !chain.is_empty()
            && now >= self.niner_unavailable_until.load(Ordering::SeqCst)
            && !all_on_cooldown;

        let mut router_errors = Vec::new();
        let mut connectivity_failure = false;

        if router_ready {
            let primary_model = self.config.read().unwrap().get_active_model();
            for entry in &chain {
                if self.is_model_on_cooldown(&entry.model) {
                    continue;
                }
                let supports_vision = self
                    .catalog
                    .is_vision_supported_async(&self.http, &self.config, &entry.model)
                    .await;
                let supports_video = self
                    .catalog
                    .is_video_supported_async(&self.http, &self.config, &entry.model)
                    .await;
                let bound = BoundModelInfo {
                    provider: entry.provider.clone(),
                    model: entry.model.clone(),
                    base_url: entry.base_url.clone(),
                    supports_vision,
                    supports_video,
                };
                let mut payload = build_payload(&bound);
                let thinking_params = {
                    let cfg = self.config.read().unwrap();
                    build_thinking_params(&self.catalog, &cfg, &entry.model, None)
                };
                prepare_payload(&mut payload, &entry.model, supports_vision, &thinking_params);

                match send_with_thinking_retry(&exec, &entry.base_url, &entry.api_key, payload, &entry.model, !thinking_params.is_empty(), timeout_ms).await {
                    Ok(mut res) => {
                        let cleaned = res
                            .content
                            .as_deref()
                            .map(strip_reasoning)
                            .unwrap_or_default();
                        if cleaned.is_empty() {
                            let msg = format!("{} returned empty response", entry.model);
                            router_errors.push(msg);
                            continue;
                        }
                        res.content = Some(cleaned);
                        self.last_model_errors.remove(&entry.model);
                        if entry.is_fallback_provider {
                            println!(
                                "[LLM] Request dilayani provider fallback {} dengan model {}",
                                entry.base_url, entry.model
                            );
                        } else if entry.model != primary_model {
                            println!("[LLM] Request dilayani model fallback router: {}", entry.model);
                        }
                        return Ok(res);
                    }
                    Err(err) => {
                        let fatal = err.is_connectivity_error();
                        let msg = err.to_string();
                        if fatal {
                            connectivity_failure = true;
                            self.mark_model_unavailable(&entry.model, &msg);
                        } else {
                            eprintln!(
                                "[LLM] Model {} error non-fatal ({msg}), coba model berikutnya.",
                                entry.model
                            );
                        }
                        router_errors.push(msg);
                    }
                }
            }

            if connectivity_failure {
                self.mark_niner_unavailable(&router_errors.join("; "));
            }
        }

        // Groq fallback with multi-key rotation
        if self.groq_keys.is_empty() {
            let reason = if router_errors.is_empty() {
                "Tidak ada provider LLM atau Groq API key yang dikonfigurasi.".into()
            } else {
                format!(
                    "Semua model provider gagal ({}). Groq API key belum dikonfigurasi.",
                    router_errors.join(" | ")
                )
            };
            anyhow::bail!("{reason}");
        }

        let groq_model = self.config.read().unwrap().get_groq_model();
        let groq_supports_vision = self
            .catalog
            .is_vision_supported_sync(&self.http, &self.config, &groq_model);
        let bound = BoundModelInfo {
            provider: "groq".into(),
            model: groq_model.clone(),
            base_url: "https://api.groq.com/openai/v1".into(),
            supports_vision: groq_supports_vision,
            supports_video: false,
        };
        let mut base_payload = build_payload(&bound);
        let thinking_params = {
            let cfg = self.config.read().unwrap();
            build_thinking_params(&self.catalog, &cfg, &groq_model, None)
        };
        prepare_payload(
            &mut base_payload,
            &groq_model,
            groq_supports_vision,
            &thinking_params,
        );

        let mut last_groq_err = String::new();
        let key_count = self.groq_keys.len();
        for attempt in 0..key_count {
            let idx = self.pick_groq_key_index();
            let api_key = self.groq_keys[idx].key.clone();
            match send_with_thinking_retry(
                &exec,
                "https://api.groq.com/openai/v1",
                &api_key,
                base_payload.clone(),
                &groq_model,
                !thinking_params.is_empty(),
                timeout_ms,
            )
            .await
            {
                Ok(mut res) => {
                    let cleaned = res
                        .content
                        .as_deref()
                        .map(strip_reasoning)
                        .unwrap_or_default();
                    if cleaned.is_empty() {
                        last_groq_err = "Groq returned empty response".into();
                        break;
                    }
                    res.content = Some(cleaned);
                    return Ok(res);
                }
                Err(err) => {
                    last_groq_err = err.to_string();
                    if err.is_rate_limit() {
                        let cooldown_s = err.retry_after_secs.unwrap_or(60);
                        self.groq_keys[idx]
                            .cooldown_until
                            .store(now_ms() + (cooldown_s * 1000) as i64, Ordering::SeqCst);
                        println!("[Groq] Key {idx} rate limited. Cooldown: {cooldown_s}s");
                        if attempt + 1 < key_count {
                            self.groq_idx.store((idx + 1) % key_count, Ordering::SeqCst);
                            continue;
                        }
                    }
                    break;
                }
            }
        }

        if router_errors.is_empty() {
            anyhow::bail!("Groq gagal: {last_groq_err}");
        }
        anyhow::bail!(
            "Fallback router dan Groq sama-sama gagal. Router: {}. Groq: {}",
            router_errors.join(" | "),
            last_groq_err
        )
    }

    fn pick_groq_key_index(&self) -> usize {
        let len = self.groq_keys.len();
        let start = self.groq_idx.load(Ordering::SeqCst) % len;
        let now = now_ms();
        for offset in 0..len {
            let idx = (start + offset) % len;
            if now >= self.groq_keys[idx].cooldown_until.load(Ordering::SeqCst) {
                self.groq_idx.store(idx, Ordering::SeqCst);
                return idx;
            }
        }
        let best = (0..len)
            .min_by_key(|&i| self.groq_keys[i].cooldown_until.load(Ordering::SeqCst))
            .unwrap_or(0);
        self.groq_idx.store(best, Ordering::SeqCst);
        best
    }
}

fn prepare_payload(
    payload: &mut Value,
    model: &str,
    supports_vision: bool,
    thinking_params: &serde_json::Map<String, Value>,
) {
    let Some(obj) = payload.as_object_mut() else {
        return;
    };
    for (k, v) in thinking_params {
        obj.entry(k.clone()).or_insert_with(|| v.clone());
    }
    obj.insert("model".into(), Value::String(model.to_string()));

    // Text-only providers (e.g. Groq) reject array content parts with HTTP 400.
    if !supports_vision {
        if let Some(messages) = obj.get_mut("messages").and_then(Value::as_array_mut) {
            for msg in messages {
                flatten_message_content(msg);
            }
        }
    }
}

pub fn flatten_message_content(msg: &mut Value) {
    let Some(arr) = msg.get("content").and_then(Value::as_array) else {
        return;
    };
    let text = arr
        .iter()
        .filter_map(|part| {
            if let Some(s) = part.as_str() {
                Some(s)
            } else if part.get("type").and_then(Value::as_str) == Some("text") {
                part.get("text").and_then(Value::as_str)
            } else {
                None
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    msg["content"] = Value::String(text);
}

async fn send_with_thinking_retry<E>(
    exec: &E,
    base_url: &str,
    api_key: &str,
    payload: Value,
    model: &str,
    had_thinking_params: bool,
    timeout_ms: u64,
) -> Result<ChatCompletionResult, LlmHttpError>
where
    E: for<'a> Fn(
        &'a str,
        &'a str,
        Value,
        u64,
    ) -> Pin<Box<dyn Future<Output = Result<ChatCompletionResult, LlmHttpError>> + Send + 'a>>,
{
    let res = exec(base_url, api_key, payload.clone(), timeout_ms).await;
    if !had_thinking_params {
        return res;
    }
    match res {
        Err(ref err) if is_thinking_param_rejection(err) => {
            eprintln!(
                "[Thinking] {model} menolak parameter thinking, diulang tanpa parameter itu."
            );
            let mut stripped = payload;
            if let Some(obj) = stripped.as_object_mut() {
                obj.remove("thinking");
                obj.remove("reasoning_effort");
                obj.remove("enable_thinking");
            }
            exec(base_url, api_key, stripped, timeout_ms).await
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BotConfig, ProviderConfig};
    use serde_json::json;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn test_cfg() -> Arc<RwLock<ConfigStore>> {
        let mut data = BotConfig::default();
        data.model.default = Some("primary/model".into());
        data.model.provider = Some("p1".into());
        data.fallback_model.model = Some("fallback/model".into());
        data.fallback_model.provider = Some("p2".into());
        data.groq.model = Some("groq/text-only".into());
        data.providers = vec![
            ProviderConfig {
                name: "p1".into(),
                base_url: "https://p1.test/v1".into(),
                key_env: String::new(),
            },
            ProviderConfig {
                name: "p2".into(),
                base_url: "https://p2.test/v1".into(),
                key_env: String::new(),
            },
        ];
        Arc::new(RwLock::new(ConfigStore {
            path: PathBuf::from("none.yaml"),
            data,
            overrides: HashMap::new(),
            last_error: None,
        }))
    }

    #[tokio::test]
    async fn routes_primary_to_fallback_provider_and_flattens_non_vision() {
        let svc = LlmService::new_with_groq_keys(reqwest::Client::new(), test_cfg(), vec![]);
        let seen = Arc::new(Mutex::new(Vec::<(String, String, Value)>::new()));
        let seen_clone = Arc::clone(&seen);

        let result = svc
            .call_with_fallback_exec(
                |_| {
                    json!({
                        "messages": [{
                            "role": "user",
                            "content": [
                                {"type": "text", "text": "lihat ini"},
                                {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAA"}}
                            ]
                        }]
                    })
                },
                move |base, _key, payload, _timeout| {
                    let model = payload["model"].as_str().unwrap().to_string();
                    seen_clone
                        .lock()
                        .unwrap()
                        .push((base.to_string(), model.clone(), payload));
                    Box::pin(async move {
                        if model == "primary/model" {
                            Err(LlmHttpError {
                                status: Some(500),
                                message: "upstream 500".into(),
                                retry_after_secs: None,
                                is_network: false,
                            })
                        } else {
                            Ok(ChatCompletionResult {
                                content: Some("<think>secret</think>jawaban fallback".into()),
                                finish_reason: Some("stop".into()),
                                prompt_tokens: 10,
                            })
                        }
                    })
                },
            )
            .await
            .unwrap();

        assert_eq!(result.content.as_deref(), Some("jawaban fallback"));
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "https://p1.test/v1");
        assert_eq!(calls[1].0, "https://p2.test/v1");
        // Both models are unknown text-only by fallback pattern -> array flattened to string
        assert!(calls[1].2["messages"][0]["content"].is_string());
        assert_eq!(calls[1].2["messages"][0]["content"], "lihat ini");
    }

    #[tokio::test]
    async fn rotates_groq_keys_on_429() {
        let mut cfg = BotConfig::default();
        cfg.groq.model = Some("groq/m".into());
        let store = Arc::new(RwLock::new(ConfigStore {
            path: PathBuf::from("none.yaml"),
            data: cfg,
            overrides: HashMap::new(),
            last_error: None,
        }));
        let svc = LlmService::new_with_groq_keys(
            reqwest::Client::new(),
            store,
            vec!["k1".into(), "k2".into()],
        );
        let keys = Arc::new(Mutex::new(Vec::<String>::new()));
        let keys_c = Arc::clone(&keys);

        let res = svc
            .call_with_fallback_exec(
                |_| json!({"messages": [{"role": "user", "content": "hi"}]}),
                move |_base, key, _payload, _t| {
                    let k = key.to_string();
                    keys_c.lock().unwrap().push(k.clone());
                    Box::pin(async move {
                        if k == "k1" {
                            Err(LlmHttpError {
                                status: Some(429),
                                message: "rate_limit".into(),
                                retry_after_secs: Some(30),
                                is_network: false,
                            })
                        } else {
                            Ok(ChatCompletionResult {
                                content: Some("from k2".into()),
                                finish_reason: Some("stop".into()),
                                prompt_tokens: 5,
                            })
                        }
                    })
                },
            )
            .await
            .unwrap();

        assert_eq!(res.content.as_deref(), Some("from k2"));
        assert_eq!(*keys.lock().unwrap(), vec!["k1", "k2"]);
    }

    #[tokio::test]
    async fn active_vision_provider_respects_catalog_and_cooldown() {
        use crate::llm::catalog::{ModelCapEntry, ThinkingInfo};

        let svc = LlmService::new_with_groq_keys(reqwest::Client::new(), test_cfg(), vec![]);
        let entry = |vision: bool, base: &str| ModelCapEntry {
            vision,
            video: false,
            provider_base_url: base.into(),
            thinking: ThinkingInfo {
                reasoning: false,
                format: None,
                can_disable: false,
                effort_supported: false,
                known: false,
            },
        };
        let mut p1 = HashMap::new();
        p1.insert("primary/model".into(), entry(true, "https://p1.test/v1"));
        let mut p2 = HashMap::new();
        p2.insert("fallback/model".into(), entry(false, "https://p2.test/v1"));
        svc.catalog.insert_cache("https://p1.test/v1", p1);
        svc.catalog.insert_cache("https://p2.test/v1", p2.clone());

        let active = svc.get_active_vision_provider().await;
        assert_eq!(
            active,
            Some((
                "https://p1.test/v1".into(),
                String::new(),
                "primary/model".into(),
            ))
        );

        svc.mark_model_unavailable("primary/model", "err");
        assert_eq!(svc.get_active_vision_provider().await, None);

        p2.insert("fallback/model".into(), entry(true, "https://p2.test/v1"));
        svc.catalog.insert_cache("https://p2.test/v1", p2);
        assert_eq!(
            svc.get_active_vision_provider().await,
            Some((
                "https://p2.test/v1".into(),
                String::new(),
                "fallback/model".into(),
            ))
        );
    }
}
