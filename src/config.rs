use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const OWNER_ID: u64 = 756_989_869_108_101_243;
pub const ERROR_CHANNEL_ID: u64 = 1_442_006_544_030_896_138;
pub const MAIN_GUILD_ID: u64 = 1_110_264_688_102_617_141;
pub const WELCOME_CHANNEL_ID: u64 = 1_442_463_723_385_126_933;

pub const MAX_USER_NOTES: usize = 20;
pub const MAX_GLOBAL_NOTES: usize = 20;
pub const MAX_CHANNEL_HISTORY: usize = 50;
pub const MAX_CHANNEL_CONTEXT: usize = 10;

pub const DEFAULT_PREFIX: &str = "d!";
pub const TEMP_DIR: &str = "./temp";
pub const DB_FILE: &str = "./data/bot.db";
pub const AUDIO_CACHE_DIR: &str = "./data/cache/audio";

pub struct SoundboardClip {
    pub key: &'static str,
    pub title: &'static str,
    pub file: &'static str,
}

pub const SOUNDBOARD_CLIPS: &[SoundboardClip] = &[
    SoundboardClip {
        key: "acumalaka",
        title: "Acumalaka",
        file: "./sounds/acumalaka.mp3",
    },
    SoundboardClip {
        key: "tengkorak",
        title: "Tengkorak Rawr",
        file: "./sounds/tengkorak-rawr.mp3",
    },
    SoundboardClip {
        key: "ahlele",
        title: "Ahleleele ahlelas",
        file: "./sounds/ahlele.mp3",
    },
    SoundboardClip {
        key: "ahaha",
        title: "aha aha aha",
        file: "./sounds/ninjalaughing.mp3",
    },
];

pub fn find_soundboard_clip(key: &str) -> Option<&'static SoundboardClip> {
    SOUNDBOARD_CLIPS.iter().find(|c| c.key == key)
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct BotConfig {
    #[serde(default)]
    pub model: ModelConfig,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub fallback_model: FallbackModelConfig,
    #[serde(default)]
    pub groq: GroqConfig,
    #[serde(default)]
    pub prompt: PromptConfig,
    #[serde(default)]
    pub thinking: ThinkingConfig,
    #[serde(default)]
    pub cooldown: CooldownConfig,
    #[serde(default)]
    pub vision: VisionConfig,
    #[serde(default)]
    pub vision_video: VisionVideoConfig,
    #[serde(default)]
    pub model_catalog: ModelCatalogConfig,
    #[serde(default)]
    pub auto_chat: AutoChatConfig,
    #[serde(default)]
    pub prompt_metrics: PromptMetricsConfig,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ModelConfig {
    pub default: Option<String>,
    pub provider: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FallbackModelConfig {
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ProviderConfig {
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub key_env: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct GroqConfig {
    pub model: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PromptConfig {
    #[serde(default = "default_input_token_budget")]
    pub input_token_budget: usize,
}
impl Default for PromptConfig {
    fn default() -> Self {
        Self {
            input_token_budget: default_input_token_budget(),
        }
    }
}
fn default_input_token_budget() -> usize {
    6000
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThinkingConfig {
    #[serde(default = "default_true")]
    pub disable: bool,
    #[serde(default = "default_true")]
    pub never_use_as_reply: bool,
}
impl Default for ThinkingConfig {
    fn default() -> Self {
        Self {
            disable: true,
            never_use_as_reply: true,
        }
    }
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct CooldownConfig {
    #[serde(default = "default_cooldown_ms")]
    pub router_ms: u64,
    #[serde(default = "default_cooldown_ms")]
    pub groq_ms: u64,
}
impl Default for CooldownConfig {
    fn default() -> Self {
        Self {
            router_ms: default_cooldown_ms(),
            groq_ms: default_cooldown_ms(),
        }
    }
}
fn default_cooldown_ms() -> u64 {
    60_000
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionConfig {
    pub provider: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_vision_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_dimension")]
    pub max_dimension: u32,
    #[serde(default = "default_min_prompt_tokens")]
    pub min_prompt_tokens: u64,
    #[serde(default = "default_max_attempts")]
    pub max_attempts: usize,
    #[serde(default = "default_history_images")]
    pub history_images: String,
}
impl Default for VisionConfig {
    fn default() -> Self {
        Self {
            provider: None,
            model: String::new(),
            timeout_ms: default_vision_timeout(),
            max_dimension: default_max_dimension(),
            min_prompt_tokens: default_min_prompt_tokens(),
            max_attempts: default_max_attempts(),
            history_images: default_history_images(),
        }
    }
}
fn default_vision_timeout() -> u64 {
    60_000
}
fn default_max_dimension() -> u32 {
    1024
}
fn default_min_prompt_tokens() -> u64 {
    100
}
fn default_max_attempts() -> usize {
    3
}
fn default_history_images() -> String {
    "keyword".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct VisionVideoConfig {
    pub provider: Option<String>,
    #[serde(default)]
    pub no_passthrough_providers: Vec<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_video_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "default_download_max_bytes")]
    pub download_max_bytes: usize,
    #[serde(default = "default_target_bytes")]
    pub target_bytes: usize,
    #[serde(default = "default_max_duration_s")]
    pub max_duration_s: f64,
    #[serde(default = "default_max_height")]
    pub max_height: u32,
    #[serde(default = "default_min_prompt_tokens")]
    pub min_prompt_tokens: u64,
}
impl Default for VisionVideoConfig {
    fn default() -> Self {
        Self {
            provider: None,
            no_passthrough_providers: Vec::new(),
            model: String::new(),
            timeout_ms: default_video_timeout(),
            download_max_bytes: default_download_max_bytes(),
            target_bytes: default_target_bytes(),
            max_duration_s: default_max_duration_s(),
            max_height: default_max_height(),
            min_prompt_tokens: default_min_prompt_tokens(),
        }
    }
}
fn default_video_timeout() -> u64 {
    240_000
}
fn default_download_max_bytes() -> usize {
    104_857_600
}
fn default_target_bytes() -> usize {
    9_437_184
}
fn default_max_duration_s() -> f64 {
    90.0
}
fn default_max_height() -> u32 {
    480
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelCatalogConfig {
    #[serde(default = "default_catalog_ttl")]
    pub ttl_ms: u64,
}
impl Default for ModelCatalogConfig {
    fn default() -> Self {
        Self {
            ttl_ms: default_catalog_ttl(),
        }
    }
}
fn default_catalog_ttl() -> u64 {
    1_800_000
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IdleChatConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_min_idle")]
    pub min_idle_ms: u64,
    #[serde(default = "default_max_idle")]
    pub max_idle_ms: u64,
}
impl Default for IdleChatConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            min_idle_ms: default_min_idle(),
            max_idle_ms: default_max_idle(),
        }
    }
}
fn default_min_idle() -> u64 {
    1_200_000
}
fn default_max_idle() -> u64 {
    7_200_000
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AutoChatConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_reply_chance")]
    pub reply_chance: f64,
    #[serde(default = "default_min_msgs")]
    pub min_messages_between_replies: u32,
    #[serde(default = "default_reply_cooldown")]
    pub reply_cooldown_ms: u64,
    #[serde(default = "default_burst_window")]
    pub burst_window_ms: u64,
    #[serde(default)]
    pub idle_chat: IdleChatConfig,
    #[serde(default = "default_trigger_keywords")]
    pub trigger_keywords: Vec<String>,
    #[serde(default)]
    pub blacklisted_channels: Vec<String>,
}
impl Default for AutoChatConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            reply_chance: default_reply_chance(),
            min_messages_between_replies: default_min_msgs(),
            reply_cooldown_ms: default_reply_cooldown(),
            burst_window_ms: default_burst_window(),
            idle_chat: IdleChatConfig::default(),
            trigger_keywords: default_trigger_keywords(),
            blacklisted_channels: Vec::new(),
        }
    }
}
fn default_reply_chance() -> f64 {
    30.0
}
fn default_min_msgs() -> u32 {
    6
}
fn default_reply_cooldown() -> u64 {
    120_000
}
fn default_burst_window() -> u64 {
    2_500
}
pub fn default_trigger_keywords() -> Vec<String> {
    [
        "ditos", "bot", "ai", "gemini", "coding", "ngoding", "error", "bug", "help", "musik",
        "lagu", "game", "bot ditos", "anime", "gaming", "geming",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct PromptMetricsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
}
impl Default for PromptMetricsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub name: String,
    pub base_url: String,
    pub api_key: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelTargetMeta {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub section: &'static str,
    pub model_key: &'static str,
}

pub const MODEL_TARGETS: &[ModelTargetMeta] = &[
    ModelTargetMeta {
        key: "chat",
        label: "Chat",
        description: "Model utama untuk chat & auto-chat",
        section: "model",
        model_key: "default",
    },
    ModelTargetMeta {
        key: "vision",
        label: "Vision (gambar)",
        description: "Dipakai untuk deskripsi gambar dan OCR",
        section: "vision",
        model_key: "model",
    },
    ModelTargetMeta {
        key: "vision_video",
        label: "Vision (video)",
        description: "Dipakai kalau model chat tidak bisa video",
        section: "vision_video",
        model_key: "model",
    },
    ModelTargetMeta {
        key: "fallback",
        label: "Fallback",
        description: "Model cadangan sebelum jatuh ke Groq",
        section: "fallback_model",
        model_key: "model",
    },
];

pub fn get_model_target(key: &str) -> Option<ModelTargetMeta> {
    MODEL_TARGETS.iter().copied().find(|t| t.key == key)
}

#[derive(Debug, Clone)]
pub struct TargetOverride {
    pub model: String,
    pub provider: Option<String>,
}

pub struct ConfigStore {
    pub path: PathBuf,
    pub data: BotConfig,
    pub overrides: HashMap<String, TargetOverride>,
    pub last_error: Option<String>,
}

impl ConfigStore {
    pub fn load_default() -> Self {
        let path = std::env::var("BOT_CONFIG_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("config.yaml"));
        Self::load_from(path)
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut store = Self {
            path,
            data: BotConfig::default(),
            overrides: HashMap::new(),
            last_error: None,
        };
        store.reload();
        store
    }

    pub fn reload(&mut self) {
        match fs::read_to_string(&self.path) {
            Ok(text) => match serde_yaml::from_str::<BotConfig>(&text) {
                Ok(mut parsed) => {
                    if parsed.auto_chat.trigger_keywords.is_empty() {
                        parsed.auto_chat.trigger_keywords = default_trigger_keywords();
                    } else {
                        parsed.auto_chat.trigger_keywords = parsed
                            .auto_chat
                            .trigger_keywords
                            .into_iter()
                            .map(|k| k.to_lowercase())
                            .collect();
                    }
                    self.data = parsed;
                    self.last_error = None;
                }
                Err(e) => {
                    let msg = format!("Gagal parse config.yaml: {e}");
                    eprintln!("[Config] {msg}");
                    self.last_error = Some(msg);
                }
            },
            Err(e) => {
                let msg = format!("config.yaml tidak ditemukan di {}: {e}", self.path.display());
                eprintln!("[Config] {msg}");
                self.last_error = Some(msg);
            }
        }
    }

    pub fn get_provider_by_name(&self, name: &str) -> Option<ResolvedProvider> {
        let p = self.data.providers.iter().find(|p| p.name == name)?;
        Some(ResolvedProvider {
            name: p.name.clone(),
            base_url: normalize_base_url(&p.base_url),
            api_key: resolve_provider_key(&p.key_env),
        })
    }

    pub fn get_target_value(&self, target_key: &str) -> (Option<String>, Option<String>) {
        let ov = self.overrides.get(target_key);
        let (cfg_model, cfg_provider) = match target_key {
            "chat" => (self.data.model.default.clone(), self.data.model.provider.clone()),
            "vision" => (
                non_empty(&self.data.vision.model),
                self.data.vision.provider.clone(),
            ),
            "vision_video" => (
                non_empty(&self.data.vision_video.model),
                self.data.vision_video.provider.clone(),
            ),
            "fallback" => (
                self.data.fallback_model.model.clone(),
                self.data.fallback_model.provider.clone(),
            ),
            _ => return (None, None),
        };

        let mut model = ov.map(|o| o.model.clone()).or(cfg_model);
        let provider = ov.and_then(|o| o.provider.clone()).or(cfg_provider);

        if target_key == "chat" && model.is_none() {
            model = Some(std::env::var("NINER_MODEL").unwrap_or_else(|_| "auto".into()));
        }
        (model, provider)
    }

    pub fn get_active_model(&self) -> String {
        self.get_target_value("chat")
            .0
            .unwrap_or_else(|| "auto".into())
    }

    pub fn get_active_provider(&self) -> Option<ResolvedProvider> {
        if let Some(name) = self.get_target_value("chat").1 {
            if let Some(p) = self.get_provider_by_name(&name) {
                return Some(p);
            }
        }
        let env_url = read_env(&["NINER_BASE_URL", "9ROUTER_BASE_URL"]);
        if !env_url.is_empty() {
            return Some(ResolvedProvider {
                name: "env-default".into(),
                base_url: normalize_base_url(&env_url),
                api_key: read_env(&["NINER_API_KEY", "9ROUTER_API_KEY"]),
            });
        }
        None
    }

    pub fn get_fallback_provider(&self) -> Option<ResolvedProvider> {
        if let Some(name) = self.get_target_value("fallback").1 {
            if let Some(p) = self.get_provider_by_name(&name) {
                return Some(p);
            }
        }
        let env_url = read_env(&[
            "NINER_FALLBACK_BASE_URL",
            "9ROUTER_FALLBACK_BASE_URL",
            "NINER_BASE_URL_2",
            "9ROUTER_BASE_URL_2",
        ]);
        if !env_url.is_empty() {
            let api_key = read_env(&[
                "NINER_FALLBACK_API_KEY",
                "9ROUTER_FALLBACK_API_KEY",
                "NINER_API_KEY_2",
                "9ROUTER_API_KEY_2",
                "NINER_API_KEY",
                "9ROUTER_API_KEY",
            ]);
            return Some(ResolvedProvider {
                name: "env-fallback".into(),
                base_url: normalize_base_url(&env_url),
                api_key,
            });
        }
        None
    }

    pub fn get_vision_provider(&self) -> (String, String) {
        if let Some(name) = self.data.vision.provider.as_deref() {
            if let Some(p) = self.get_provider_by_name(name) {
                return (p.base_url, p.api_key);
            }
        }
        (
            normalize_base_url(&read_env(&["VISION_BASE_URL", "ZENMUX_BASE_URL"])),
            read_env(&["VISION_API_KEY", "ZENMUX_API_KEY"]),
        )
    }

    pub fn get_video_provider(&self) -> (Option<String>, String, String) {
        if let Some(name) = self.data.vision_video.provider.as_deref() {
            if let Some(p) = self.get_provider_by_name(name) {
                return (Some(p.name), p.base_url, p.api_key);
            }
        }
        (
            None,
            normalize_base_url(&read_env(&[
                "VISION_PROVIDER_BASE_URL",
                "ZENMUX_BASE_URL",
                "VISION_BASE_URL",
            ])),
            read_env(&["VISION_PROVIDER_API_KEY", "ZENMUX_API_KEY", "VISION_API_KEY"]),
        )
    }

    pub fn get_groq_model(&self) -> String {
        self.data
            .groq
            .model
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("GROQ_FALLBACK_MODEL").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "llama-3.3-70b-versatile".into())
    }

    pub fn get_input_token_budget(&self) -> usize {
        self.data.prompt.input_token_budget.max(1000)
    }

    pub fn get_no_passthrough_base_urls(&self) -> Vec<String> {
        self.data
            .vision_video
            .no_passthrough_providers
            .iter()
            .filter_map(|name| self.get_provider_by_name(name.trim()).map(|p| p.base_url))
            .collect()
    }

    pub fn set_target_model(
        &mut self,
        target_key: &str,
        model: &str,
        provider_name: Option<&str>,
        persist: bool,
    ) -> anyhow::Result<bool> {
        if get_model_target(target_key).is_none() {
            anyhow::bail!("Target model tidak dikenal: {target_key}");
        }
        if model.trim().is_empty() {
            anyhow::bail!("Nama model wajib diisi");
        }
        let (_, current_provider) = self.get_target_value(target_key);
        let final_provider = provider_name.map(String::from).or(current_provider);

        self.overrides.insert(
            target_key.to_string(),
            TargetOverride {
                model: model.to_string(),
                provider: final_provider.clone(),
            },
        );

        if persist {
            let saved = save_target_to_disk(&self.path, target_key, model, final_provider.as_deref())?;
            if saved {
                self.reload();
            }
            return Ok(saved);
        }
        Ok(true)
    }

    pub fn save_target(&mut self, target_key: &str, model: &str, provider_name: Option<&str>) -> bool {
        match save_target_to_disk(&self.path, target_key, model, provider_name) {
            Ok(true) => {
                self.overrides.insert(
                    target_key.to_string(),
                    TargetOverride {
                        model: model.to_string(),
                        provider: provider_name.map(String::from),
                    },
                );
                self.reload();
                println!("[Config] {target_key} disimpan ke config.yaml: {model}");
                true
            }
            Ok(false) => false,
            Err(e) => {
                eprintln!("[Config] Gagal menyimpan config.yaml: {e}");
                false
            }
        }
    }
}

/// Line-preserving YAML updater that keeps comments and unrelated sections intact.
pub fn save_target_to_disk(
    path: &Path,
    target_key: &str,
    model: &str,
    provider_name: Option<&str>,
) -> anyhow::Result<bool> {
    let target = get_model_target(target_key)
        .ok_or_else(|| anyhow::anyhow!("Target tidak dikenal: {target_key}"))?;

    let text = fs::read_to_string(path)?;
    let line_ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let header_prefix = format!("{}:", target.section);
    let model_prefix = format!("{}:", target.model_key);

    let mut in_section = false;
    let mut section_found = false;
    let mut wrote_model = false;
    let mut wrote_provider = false;

    for line in text.lines() {
        let trimmed_end = line.trim_end();
        let is_top_level = line.starts_with(|c: char| !c.is_whitespace());

        if trimmed_end == header_prefix {
            in_section = true;
            section_found = true;
            out.push(line.to_string());
            continue;
        }

        if in_section {
            if is_top_level {
                if !wrote_model {
                    out.push(format!("  {}: {model}", target.model_key));
                }
                if let Some(p) = provider_name {
                    if !wrote_provider {
                        out.push(format!("  provider: {p}"));
                    }
                }
                in_section = false;
                out.push(line.to_string());
                continue;
            }

            let trimmed = line.trim_start();
            if line.starts_with(|c: char| c.is_whitespace()) && trimmed.starts_with(&model_prefix) {
                out.push(format!("  {}: {model}", target.model_key));
                wrote_model = true;
                continue;
            }

            if line.starts_with(|c: char| c.is_whitespace()) && trimmed.starts_with("provider:") {
                if let Some(p) = provider_name {
                    out.push(format!("  provider: {p}"));
                    wrote_provider = true;
                } else {
                    out.push(line.to_string());
                }
                continue;
            }

            out.push(line.to_string());
            continue;
        }

        out.push(line.to_string());
    }

    if !section_found {
        out.push(String::new());
        out.push(format!("{}:", target.section));
        out.push(format!("  {}: {model}", target.model_key));
        if let Some(p) = provider_name {
            out.push(format!("  provider: {p}"));
        }
    } else if in_section {
        if !wrote_model {
            out.push(format!("  {}: {model}", target.model_key));
        }
        if let Some(p) = provider_name {
            if !wrote_provider {
                out.push(format!("  provider: {p}"));
            }
        }
    }

    fs::write(path, out.join(line_ending))?;
    Ok(true)
}

pub fn resolve_provider_key(key_env: &str) -> String {
    for name in key_env.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(val) = std::env::var(name) {
            if !val.is_empty() {
                return val;
            }
        }
    }
    String::new()
}

pub fn read_env(keys: &[&str]) -> String {
    for key in keys {
        if let Ok(val) = std::env::var(key) {
            if !val.is_empty() {
                return val;
            }
        }
    }
    String::new()
}

pub fn normalize_base_url(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

fn non_empty(s: &str) -> Option<String> {
    if s.trim().is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_save_preserves_comments_and_updates_target() {
        let dir = std::env::temp_dir().join(format!("ditos-cfg-test-{}", rand::random::<u32>()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        let initial = "# header comment\nmodel:\n  default: old/model\n  provider: zenmux\n# keep me\nfallback_model:\n  provider: 9router\n  model: old/fallback\n";
        fs::write(&path, initial).unwrap();

        save_target_to_disk(&path, "chat", "new/model", Some("openrouter")).unwrap();
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.contains("# header comment"));
        assert!(after.contains("# keep me"));
        assert!(after.contains("  default: new/model"));
        assert!(after.contains("  provider: openrouter"));
        assert!(after.contains("  model: old/fallback"));

        let store = ConfigStore::load_from(path.clone());
        assert_eq!(store.get_active_model(), "new/model");
        assert_eq!(store.get_target_value("chat").1.as_deref(), Some("openrouter"));
        assert_eq!(store.get_target_value("fallback").0.as_deref(), Some("old/fallback"));

        // Missing section is appended cleanly
        save_target_to_disk(&path, "vision", "dots/vision", Some("zenmux")).unwrap();
        let appended = fs::read_to_string(&path).unwrap();
        assert!(appended.contains("vision:\n  model: dots/vision\n  provider: zenmux"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn runtime_override_beats_disk_config() {
        let mut store = ConfigStore {
            path: PathBuf::from("nonexistent.yaml"),
            data: BotConfig::default(),
            overrides: HashMap::new(),
            last_error: None,
        };
        store.data.model.default = Some("disk/model".into());
        store.data.model.provider = Some("zenmux".into());
        assert_eq!(store.get_active_model(), "disk/model");

        store.set_target_model("chat", "live/model", Some("9router"), false).unwrap();
        assert_eq!(store.get_active_model(), "live/model");
        assert_eq!(store.get_target_value("chat").1.as_deref(), Some("9router"));
    }
}
