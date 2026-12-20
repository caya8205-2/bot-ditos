use std::io::Cursor;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use dashmap::DashSet;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::ColorType;
use serde_json::json;

use crate::config::ConfigStore;
use crate::llm::catalog::ModelCatalog;
use crate::llm::client::chat_completions;

pub const DEFAULT_DESCRIBE_PROMPT: &str =
    "Deskripsikan gambar ini dengan detail tapi jangan kepanjangan dalam bahasa Indonesia. Fokus ke hal-hal penting yang ada di gambar.";

pub const DEFAULT_OCR_PROMPT: &str =
    "Extract all text from this image exactly as it appears. Do not add any commentary or explanation, just the text itself. If there is no text, reply exactly: [No text found]";

#[derive(Debug, Clone)]
pub struct ProcessedImage {
    pub data_url: String,
}

pub struct VisionManager {
    http: reqwest::Client,
    config: Arc<RwLock<ConfigStore>>,
    catalog: Arc<ModelCatalog>,
    failed_models: DashSet<String>,
}

impl VisionManager {
    pub fn new(
        http: reqwest::Client,
        config: Arc<RwLock<ConfigStore>>,
        catalog: Arc<ModelCatalog>,
    ) -> Self {
        Self {
            http,
            config,
            catalog,
            failed_models: DashSet::new(),
        }
    }

    pub fn is_available(&self) -> bool {
        let cfg = self.config.read().unwrap();
        !cfg.get_vision_provider().0.is_empty()
    }

    pub async fn fetch_and_process_image(
        &self,
        image_url: &str,
        max_dim_override: Option<u32>,
    ) -> anyhow::Result<ProcessedImage> {
        let limit = max_dim_override.unwrap_or_else(|| self.config.read().unwrap().data.vision.max_dimension);
        let raw_bytes = if image_url.starts_with("data:image/") {
            let b64 = image_url
                .split_once(',')
                .map(|(_, data)| data)
                .ok_or_else(|| anyhow::anyhow!("Invalid data URL"))?;
            BASE64.decode(b64)?
        } else {
            let res = self
                .http
                .get(image_url)
                .timeout(Duration::from_secs(20))
                .header("User-Agent", "BotDitos/3.0 (+discord)")
                .send()
                .await?;
            if !res.status().is_success() {
                anyhow::bail!("Gagal unduh gambar: HTTP {}", res.status());
            }
            res.bytes().await?.to_vec()
        };

        let data_url = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
            let img = image::load_from_memory(&raw_bytes)?;
            let resized = if img.width() > limit || img.height() > limit {
                img.resize(limit, limit, FilterType::Triangle)
            } else {
                img
            };
            let rgb = resized.to_rgb8();
            let mut out = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(Cursor::new(&mut out), 85);
            encoder.encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ColorType::Rgb8.into(),
            )?;
            Ok(format!("data:image/jpeg;base64,{}", BASE64.encode(&out)))
        })
        .await??;

        Ok(ProcessedImage { data_url })
    }

    async fn get_candidates(&self) -> Vec<String> {
        let (base_url, api_key, ttl_ms) = {
            let cfg = self.config.read().unwrap();
            let (b, k) = cfg.get_vision_provider();
            (b, k, cfg.data.model_catalog.ttl_ms)
        };
        if base_url.is_empty() {
            return Vec::new();
        }
        let provider = crate::llm::catalog::CatalogProvider {
            base_url,
            api_key,
            label: "vision-manager".into(),
        };
        let Some(cat) = self.catalog.load_catalog(&self.http, &provider, ttl_ms).await else {
            return Vec::new();
        };
        let mut candidates: Vec<String> = cat
            .into_iter()
            .filter(|(_, info)| info.vision)
            .map(|(id, _)| id)
            .collect();
        let is_free = |id: &str| id.to_lowercase().contains("free");
        let is_fast = |id: &str| {
            let l = id.to_lowercase();
            l.contains("flash") || l.contains("mini") || l.contains("small") || l.contains("lite")
        };
        candidates.sort_by(|a, b| {
            is_free(b)
                .cmp(&is_free(a))
                .then_with(|| is_fast(b).cmp(&is_fast(a)))
                .then_with(|| a.cmp(b))
        });
        candidates
    }

    pub async fn describe_image(
        &self,
        image_url: &str,
        prompt: Option<&str>,
        max_tokens: u32,
    ) -> Option<String> {
        if !self.is_available() {
            eprintln!("[VisionManager] Vision provider belum diset di config.yaml.");
            return None;
        }
        let (preferred, max_attempts) = {
            let cfg = self.config.read().unwrap();
            let target = cfg.get_target_value("vision").0.unwrap_or_default();
            let model = if target.is_empty() {
                std::env::var("VISION_MODEL").unwrap_or_default()
            } else {
                target
            };
            (model, cfg.data.vision.max_attempts)
        };

        if !preferred.is_empty() {
            if let Some(text) = self.try_describe(image_url, prompt, &preferred, max_tokens).await {
                return Some(text);
            }
            eprintln!("[VisionManager] Model pilihan ({preferred}) gagal, mencoba kandidat lain.");
        }

        let candidates = self.get_candidates().await;
        for model in candidates.into_iter().take(max_attempts) {
            if model == preferred || self.failed_models.contains(&model) {
                continue;
            }
            if let Some(text) = self.try_describe(image_url, prompt, &model, max_tokens).await {
                return Some(text);
            }
            self.failed_models.insert(model);
        }
        None
    }

    async fn try_describe(
        &self,
        image_url: &str,
        prompt: Option<&str>,
        model: &str,
        max_tokens: u32,
    ) -> Option<String> {
        let processed = self.fetch_and_process_image(image_url, None).await.ok()?;
        let (base_url, api_key, timeout_ms, min_prompt_tokens) = {
            let cfg = self.config.read().unwrap();
            let (b, k) = cfg.get_vision_provider();
            (
                b,
                k,
                cfg.data.vision.timeout_ms,
                cfg.data.vision.min_prompt_tokens,
            )
        };
        let payload = json!({
            "model": model,
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": prompt.unwrap_or(DEFAULT_DESCRIBE_PROMPT)},
                    {"type": "image_url", "image_url": {"url": processed.data_url}}
                ]
            }],
            "max_tokens": max_tokens
        });

        let res = match chat_completions(&self.http, &base_url, &api_key, &payload, timeout_ms).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[VisionManager] Gagal ({model}): {e}");
                return None;
            }
        };

        let text = res.content.unwrap_or_default().trim().to_string();
        if text.is_empty() {
            return None;
        }
        if res.prompt_tokens > 0 && res.prompt_tokens < min_prompt_tokens {
            eprintln!(
                "[VisionManager] Gambar tidak ikut diproses (prompt_tokens={}) pada model {model}",
                res.prompt_tokens
            );
            return None;
        }
        if looks_like_image_refusal(&text) {
            eprintln!("[VisionManager] Model {model} menolak input gambar.");
            return None;
        }
        Some(text)
    }

    pub async fn extract_text_from_image(&self, image_url: &str, instruction: Option<&str>) -> Option<String> {
        self.describe_image(image_url, Some(instruction.unwrap_or(DEFAULT_OCR_PROMPT)), 1500)
            .await
    }
}

fn looks_like_image_refusal(text: &str) -> bool {
    let l = text.to_lowercase();
    (l.contains("tidak dapat melihat") || l.contains("tidak bisa melihat"))
        || l.contains("tidak mendukung gambar")
        || l.contains("tidak mendukung pemrosesan gambar")
        || l.contains("cannot see the image")
        || l.contains("cannot view the image")
        || l.contains("cannot process the image")
        || (l.contains("not support") && l.contains("image"))
}
