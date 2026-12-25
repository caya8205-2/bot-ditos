use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use dashmap::DashMap;
use serde_json::Value;

use crate::config::{normalize_base_url, read_env, ConfigStore};
use crate::db::now_ms;

const FAILED_PROVIDER_TTL_MS: i64 = 5 * 60 * 1000;

const FALLBACK_VISION_PATTERNS: &[&str] = &[
    "vision", "-vl", "vl-", "/vl", "_vl", "gemini", "gpt-4o", "gpt-4.5", "gpt-5", "claude-3",
    "claude-sonnet", "claude-opus", "claude-haiku", "pixtral", "llava", "gemma-3", "minicpm-v",
    "internvl", "glm-4", "glm-5", "omni",
];

const FALLBACK_VIDEO_PATTERNS: &[&str] = &[
    "gemini-2.5", "gemini-3", "gemini-4", "glm-5", "glm-4.5v", "glm-4.6v", "glm-4v-plus",
    "qwen2.5-vl", "qwen3-vl", "internvl", "minicpm-v", "llava-video", "video-llava", "omni",
];

#[derive(Debug, Clone)]
pub struct ThinkingInfo {
    pub reasoning: bool,
    pub format: Option<String>,
    pub can_disable: bool,
    pub effort_supported: bool,
    pub known: bool,
}

#[derive(Debug, Clone)]
pub struct ModelCapEntry {
    pub vision: bool,
    pub video: bool,
    pub provider_base_url: String,
    pub thinking: ThinkingInfo,
}

#[derive(Debug, Clone)]
pub struct CatalogProvider {
    pub base_url: String,
    pub api_key: String,
    pub label: String,
}

#[derive(Debug, Clone)]
struct CachedCatalog {
    at_ms: i64,
    by_id: HashMap<String, ModelCapEntry>,
}

pub struct ModelCatalog {
    cache: DashMap<String, CachedCatalog>,
    failed_until: DashMap<String, i64>,
    cold_warm_started: AtomicBool,
}

impl Default for ModelCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelCatalog {
    pub fn new() -> Self {
        Self {
            cache: DashMap::new(),
            failed_until: DashMap::new(),
            cold_warm_started: AtomicBool::new(false),
        }
    }

    pub fn get_catalog_providers(&self, config: &ConfigStore) -> Vec<CatalogProvider> {
        let mut providers = Vec::new();
        let mut seen = HashSet::new();
        let mut push = |base_url: String, api_key: String, label: String| {
            let norm = normalize_base_url(&base_url);
            if !norm.is_empty() && seen.insert(norm.clone()) {
                providers.push(CatalogProvider {
                    base_url: norm,
                    api_key,
                    label,
                });
            }
        };

        let (v_base, v_key) = config.get_vision_provider();
        push(v_base, v_key, "vision-provider".into());

        if let Some(active) = config.get_active_provider() {
            push(active.base_url, active.api_key, "main-router".into());
        }
        let main_env = read_env(&["NINER_BASE_URL", "9ROUTER_BASE_URL"]);
        if !main_env.is_empty() {
            push(
                main_env,
                read_env(&["NINER_API_KEY", "9ROUTER_API_KEY"]),
                "main-router".into(),
            );
        }

        if let Some(fb) = config.get_fallback_provider() {
            push(fb.base_url, fb.api_key, "fallback-provider".into());
        }

        for p in &config.data.providers {
            if let Some(resolved) = config.get_provider_by_name(&p.name) {
                push(resolved.base_url, resolved.api_key, p.name.clone());
            }
        }
        providers
    }

    pub async fn load_catalog(
        &self,
        http: &reqwest::Client,
        provider: &CatalogProvider,
        ttl_ms: u64,
    ) -> Option<HashMap<String, ModelCapEntry>> {
        if let Some(cached) = self.cache.get(&provider.base_url) {
            if now_ms() - cached.at_ms < ttl_ms as i64 {
                return Some(cached.by_id.clone());
            }
        }
        if self
            .failed_until
            .get(&provider.base_url)
            .is_some_and(|u| now_ms() < *u)
        {
            return self.cache.get(&provider.base_url).map(|c| c.by_id.clone());
        }

        let is_initial = !self.cache.contains_key(&provider.base_url);
        let url = format!("{}/models", provider.base_url.trim_end_matches('/'));
        let mut req = http.get(&url).timeout(Duration::from_secs(15));
        if !provider.api_key.is_empty() {
            req = req.bearer_auth(&provider.api_key);
        }

        match req.send().await {
            Ok(res) if res.status().is_success() => {
                if let Ok(json) = res.json::<Value>().await {
                    if let Some(by_id) = parse_catalog_response(&json, &provider.base_url) {
                        self.failed_until.remove(&provider.base_url);
                        if is_initial {
                            let video_count = by_id.values().filter(|m| m.video).count();
                            println!(
                                "[ModelCatalog] {}: {} model dimuat ({} video-capable)",
                                provider.label,
                                by_id.len(),
                                video_count
                            );
                        }
                        self.cache.insert(
                            provider.base_url.clone(),
                            CachedCatalog {
                                at_ms: now_ms(),
                                by_id: by_id.clone(),
                            },
                        );
                        return Some(by_id);
                    }
                }
                self.failed_until
                    .insert(provider.base_url.clone(), now_ms() + FAILED_PROVIDER_TTL_MS);
            }
            Ok(res) => {
                self.failed_until
                    .insert(provider.base_url.clone(), now_ms() + FAILED_PROVIDER_TTL_MS);
                eprintln!("[ModelCatalog] {} gagal: HTTP {}", provider.label, res.status());
            }
            Err(e) => {
                self.failed_until
                    .insert(provider.base_url.clone(), now_ms() + FAILED_PROVIDER_TTL_MS);
                eprintln!("[ModelCatalog] {} gagal: {e}", provider.label);
            }
        }

        self.cache.get(&provider.base_url).map(|c| c.by_id.clone())
    }

    #[cfg(test)]
    pub fn insert_cache(&self, base_url: &str, by_id: HashMap<String, ModelCapEntry>) {
        self.cache.insert(
            normalize_base_url(base_url),
            CachedCatalog {
                at_ms: now_ms(),
                by_id,
            },
        );
    }

    pub async fn warm_catalog(
        self: &Arc<Self>,
        http: reqwest::Client,
        config: Arc<RwLock<ConfigStore>>,
    ) {
        let (providers, ttl_ms) = {
            let cfg = config.read().unwrap();
            (self.get_catalog_providers(&cfg), cfg.data.model_catalog.ttl_ms)
        };
        let mut handles = Vec::new();
        for p in providers {
            let this = Arc::clone(self);
            let http = http.clone();
            handles.push(tokio::spawn(async move {
                this.load_catalog(&http, &p, ttl_ms).await;
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    }

    fn kick_cold_warm(self: &Arc<Self>, http: &reqwest::Client, config: &Arc<RwLock<ConfigStore>>) {
        if self.cold_warm_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = Arc::clone(self);
        let http = http.clone();
        let config = Arc::clone(config);
        tokio::spawn(async move {
            this.warm_catalog(http, config).await;
        });
    }

    pub fn find_cached(&self, config: &ConfigStore, model_name: &str) -> Option<ModelCapEntry> {
        if model_name.is_empty() {
            return None;
        }
        for p in self.get_catalog_providers(config) {
            if let Some(cached) = self.cache.get(&p.base_url) {
                if let Some(entry) = cached.by_id.get(model_name) {
                    return Some(entry.clone());
                }
            }
        }
        None
    }

    pub async fn lookup_model_capabilities(
        &self,
        http: &reqwest::Client,
        config: &Arc<RwLock<ConfigStore>>,
        model_name: &str,
    ) -> Option<ModelCapEntry> {
        if model_name.is_empty() {
            return None;
        }
        let (providers, ttl_ms) = {
            let cfg = config.read().unwrap();
            (self.get_catalog_providers(&cfg), cfg.data.model_catalog.ttl_ms)
        };
        for p in providers {
            if let Some(by_id) = self.load_catalog(http, &p, ttl_ms).await {
                if let Some(entry) = by_id.get(model_name) {
                    return Some(entry.clone());
                }
            }
        }
        None
    }

    pub fn lookup_thinking_info_sync(&self, config: &ConfigStore, model_name: &str) -> Option<ThinkingInfo> {
        let entry = self.find_cached(config, model_name)?;
        if entry.thinking.known {
            Some(entry.thinking)
        } else {
            None
        }
    }

    pub fn is_vision_supported_sync(
        self: &Arc<Self>,
        http: &reqwest::Client,
        config: &Arc<RwLock<ConfigStore>>,
        model_name: &str,
    ) -> bool {
        let hit = {
            let cfg = config.read().unwrap();
            self.find_cached(&cfg, model_name)
        };
        if let Some(entry) = hit {
            return entry.vision;
        }
        self.kick_cold_warm(http, config);
        is_vision_supported_fallback(model_name)
    }

    pub async fn is_vision_supported_async(
        &self,
        http: &reqwest::Client,
        config: &Arc<RwLock<ConfigStore>>,
        model_name: &str,
    ) -> bool {
        if let Some(entry) = self.lookup_model_capabilities(http, config, model_name).await {
            return entry.vision;
        }
        is_vision_supported_fallback(model_name)
    }

    pub fn is_video_supported_sync(
        self: &Arc<Self>,
        http: &reqwest::Client,
        config: &Arc<RwLock<ConfigStore>>,
        model_name: &str,
    ) -> bool {
        let (hit, active_blocked, blocked_urls) = {
            let cfg = config.read().unwrap();
            let blocked = cfg.get_no_passthrough_base_urls();
            let active_url = cfg.get_active_provider().map(|p| p.base_url);
            let active_blocked = active_url
                .as_deref()
                .is_some_and(|u| blocked.iter().any(|b| b == u));
            (self.find_cached(&cfg, model_name), active_blocked, blocked)
        };
        match hit {
            None => {
                self.kick_cold_warm(http, config);
                if active_blocked {
                    return false;
                }
                is_video_supported_fallback(model_name)
            }
            Some(entry) => {
                if !entry.video {
                    return false;
                }
                let entry_url = normalize_base_url(&entry.provider_base_url);
                !blocked_urls.iter().any(|b| b == &entry_url)
            }
        }
    }

    pub async fn is_video_supported_async(
        &self,
        http: &reqwest::Client,
        config: &Arc<RwLock<ConfigStore>>,
        model_name: &str,
    ) -> bool {
        let hit = self.lookup_model_capabilities(http, config, model_name).await;
        let (active_blocked, blocked_urls) = {
            let cfg = config.read().unwrap();
            let blocked = cfg.get_no_passthrough_base_urls();
            let active_url = cfg.get_active_provider().map(|p| p.base_url);
            let active_blocked = active_url
                .as_deref()
                .is_some_and(|u| blocked.iter().any(|b| b == u));
            (active_blocked, blocked)
        };
        match hit {
            None => {
                if active_blocked {
                    return false;
                }
                is_video_supported_fallback(model_name)
            }
            Some(entry) => {
                if !entry.video {
                    return false;
                }
                let entry_url = normalize_base_url(&entry.provider_base_url);
                !blocked_urls.iter().any(|b| b == &entry_url)
            }
        }
    }
}

pub fn parse_catalog_response(
    json: &Value,
    provider_base_url: &str,
) -> Option<HashMap<String, ModelCapEntry>> {
    let list = json
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| json.as_array())?;

    let mut by_id = HashMap::new();
    let base_url = normalize_base_url(provider_base_url);

    for item in list {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let inputs = item
            .get("input_modalities")
            .and_then(Value::as_array)
            .or_else(|| item.pointer("/architecture/input_modalities").and_then(Value::as_array));
        let has_input = |name: &str| {
            inputs
                .map(|arr| arr.iter().any(|v| v.as_str() == Some(name)))
                .unwrap_or(false)
        };
        let caps = item.get("capabilities");
        let vision = has_input("image")
            || caps
                .and_then(|c| c.get("vision"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let video = has_input("video")
            || caps
                .and_then(|c| c.get("videoInput"))
                .and_then(Value::as_bool)
                .unwrap_or(false);

        let reasoning_val = caps.and_then(|c| c.get("reasoning"));
        let thinking = ThinkingInfo {
            reasoning: reasoning_val.and_then(Value::as_bool).unwrap_or(false),
            format: caps
                .and_then(|c| c.get("thinkingFormat"))
                .and_then(Value::as_str)
                .map(String::from),
            can_disable: caps
                .and_then(|c| c.get("thinkingCanDisable"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            effort_supported: caps
                .and_then(|c| c.get("thinkingEffortSupported"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            known: reasoning_val.is_some(),
        };

        by_id.insert(
            id.to_string(),
            ModelCapEntry {
                vision,
                video,
                provider_base_url: base_url.clone(),
                thinking,
            },
        );
    }
    Some(by_id)
}

pub fn is_vision_supported_fallback(model_name: &str) -> bool {
    if model_name.is_empty() {
        return false;
    }
    let lower = model_name.to_lowercase();
    if lower.contains("deepseek") && !lower.contains("vl") {
        return false;
    }
    if lower.contains("gpt-3.5") || lower.contains("gpt-oss") || lower.contains("qwen2.5-coder") {
        return false;
    }
    FALLBACK_VISION_PATTERNS.iter().any(|p| lower.contains(p))
}

pub fn is_video_supported_fallback(model_name: &str) -> bool {
    if !is_vision_supported_fallback(model_name) {
        return false;
    }
    let lower = model_name.to_lowercase();
    FALLBACK_VIDEO_PATTERNS.iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BotConfig, ProviderConfig};
    use std::path::PathBuf;

    fn test_config() -> Arc<RwLock<ConfigStore>> {
        let mut data = BotConfig::default();
        data.model.default = Some("ag/gemini-3-flash".into());
        data.model.provider = Some("9router".into());
        data.vision_video.no_passthrough_providers = vec!["9router".into()];
        data.providers = vec![
            ProviderConfig {
                name: "9router".into(),
                base_url: "http://127.0.0.1:20128/v1".into(),
                key_env: String::new(),
            },
            ProviderConfig {
                name: "zenmux".into(),
                base_url: "https://zenmux.ai/api/v1".into(),
                key_env: String::new(),
            },
        ];
        Arc::new(RwLock::new(ConfigStore {
            path: PathBuf::from("nonexistent.yaml"),
            data,
            overrides: HashMap::new(),
            last_error: None,
        }))
    }

    #[test]
    fn parses_zenmux_and_9router_catalog_formats() {
        let zenmux = serde_json::json!({
            "data": [
                {"id": "qwen/qwen3-vl", "input_modalities": ["text", "image", "video"]},
                {"id": "meta/text-only", "input_modalities": ["text"]}
            ]
        });
        let map = parse_catalog_response(&zenmux, "https://zenmux.ai/api/v1/").unwrap();
        assert!(map["qwen/qwen3-vl"].vision);
        assert!(map["qwen/qwen3-vl"].video);
        assert!(!map["qwen/qwen3-vl"].thinking.known);
        assert!(!map["meta/text-only"].vision);

        let router = serde_json::json!({
            "data": [{
                "id": "ag/gemini-3-flash",
                "capabilities": {
                    "vision": true,
                    "videoInput": true,
                    "reasoning": true,
                    "thinkingFormat": "deepseek",
                    "thinkingCanDisable": true,
                    "thinkingEffortSupported": false
                }
            }]
        });
        let map2 = parse_catalog_response(&router, "http://127.0.0.1:20128/v1").unwrap();
        let entry = &map2["ag/gemini-3-flash"];
        assert!(entry.vision && entry.video);
        assert!(entry.thinking.known && entry.thinking.can_disable);
        assert_eq!(entry.thinking.format.as_deref(), Some("deepseek"));
    }

    #[test]
    fn no_passthrough_blocks_video_warm_and_cold() {
        let cfg = test_config();
        let catalog = Arc::new(ModelCatalog::new());
        let http = reqwest::Client::new();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();

        // Cold cache: blocked because active chat provider is 9router
        assert!(!catalog.is_video_supported_sync(&http, &cfg, "ag/gemini-3-flash"));

        // Warm cache: still blocked for 9router even when catalog claims videoInput=true
        let mut by_id = HashMap::new();
        by_id.insert(
            "ag/gemini-3-flash".into(),
            ModelCapEntry {
                vision: true,
                video: true,
                provider_base_url: "http://127.0.0.1:20128/v1".into(),
                thinking: ThinkingInfo {
                    reasoning: false,
                    format: None,
                    can_disable: false,
                    effort_supported: false,
                    known: false,
                },
            },
        );
        catalog.insert_cache("http://127.0.0.1:20128/v1", by_id);
        assert!(catalog.is_vision_supported_sync(&http, &cfg, "ag/gemini-3-flash"));
        assert!(!catalog.is_video_supported_sync(&http, &cfg, "ag/gemini-3-flash"));
    }
}
