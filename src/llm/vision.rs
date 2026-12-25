use std::io::Cursor;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use dashmap::DashSet;
use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, ColorType, Rgb, RgbImage, RgbaImage};
use serde_json::json;

use crate::config::ConfigStore;
use crate::llm::catalog::ModelCatalog;
use crate::llm::client::chat_completions;
use crate::llm::thinking::{
    build_thinking_params, is_thinking_param_rejection, is_thinking_unavoidable, strip_reasoning,
};
use crate::llm::video_vision::{compose_rgb_grid, extract_frame_grid_from_bytes};

pub const DEFAULT_DESCRIBE_PROMPT: &str =
    "Deskripsikan gambar ini dengan detail tapi jangan kepanjangan dalam bahasa Indonesia. Fokus ke hal-hal penting yang ada di gambar.";

pub const DEFAULT_GIF_DESCRIBE_PROMPT: &str =
    "Gambar ini berisi beberapa frame dari sebuah GIF animasi dalam grid 2x2 berurutan (kiri-atas -> kanan-atas -> kiri-bawah -> kanan-bawah). Deskripsikan isi dan gerakan/ekspresi GIF ini secara singkat dalam bahasa Indonesia.";

pub const DEFAULT_OCR_PROMPT: &str =
    "Extract all text from this image exactly as it appears. Do not add any commentary or explanation, just the text itself. If there is no text, reply exactly: [No text found]";

#[derive(Debug, Clone)]
pub struct ProcessedImage {
    pub data_url: String,
    pub is_animated_grid: bool,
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
        let (raw_bytes, content_type) = if image_url.starts_with("data:image/") {
            let (meta, b64) = image_url
                .split_once(',')
                .ok_or_else(|| anyhow::anyhow!("Invalid data URL"))?;
            let ct = meta
                .strip_prefix("data:")
                .and_then(|s| s.split(';').next())
                .unwrap_or("image/png")
                .to_lowercase();
            (BASE64.decode(b64)?, ct)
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
            let ct = res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split(';').next())
                .unwrap_or("")
                .trim()
                .to_lowercase();
            (res.bytes().await?.to_vec(), ct)
        };

        // Discord gifv embeds (Tenor/Giphy) point to MP4/WebM URLs.
        let path_lower = image_url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_lowercase();
        let is_video = content_type.starts_with("video/")
            || path_lower.ends_with(".mp4")
            || path_lower.ends_with(".webm");
        if is_video {
            let grid = extract_frame_grid_from_bytes(&raw_bytes)
                .await
                .ok_or_else(|| anyhow::anyhow!("Gagal mengekstrak frame dari GIF video"))?;
            return Ok(ProcessedImage {
                data_url: grid.data_url,
                is_animated_grid: true,
            });
        }

        let is_gif = raw_bytes.starts_with(b"GIF87a")
            || raw_bytes.starts_with(b"GIF89a")
            || content_type == "image/gif";
        let processed = tokio::task::spawn_blocking(move || -> anyhow::Result<ProcessedImage> {
            if is_gif {
                if let Some(grid_img) = decode_gif_to_grid_or_single(&raw_bytes, limit) {
                    return Ok(grid_img);
                }
            }
            let img = image::load_from_memory(&raw_bytes)?;
            let resized = if img.width() > limit || img.height() > limit {
                img.resize(limit, limit, FilterType::Triangle)
            } else {
                img
            };
            let rgb = rgba_to_rgb_on_bg(&resized.to_rgba8());
            let mut out = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(Cursor::new(&mut out), 85);
            encoder.encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ColorType::Rgb8.into(),
            )?;
            Ok(ProcessedImage {
                data_url: format!("data:image/jpeg;base64,{}", BASE64.encode(&out)),
                is_animated_grid: false,
            })
        })
        .await??;

        Ok(processed)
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
        let processed = match self.fetch_and_process_image(image_url, None).await {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[VisionManager] Gagal unduh/proses gambar: {e}");
                return None;
            }
        };
        self.describe_processed_with_fallback(&processed, prompt, max_tokens, None)
            .await
    }

    pub async fn describe_processed_with_fallback(
        &self,
        processed: &ProcessedImage,
        prompt: Option<&str>,
        max_tokens: u32,
        min_prompt_tokens_override: Option<u64>,
    ) -> Option<String> {
        if !self.is_available() {
            eprintln!("[VisionManager] Vision provider belum diset di config.yaml.");
            return None;
        }
        let (base_url, api_key, preferred, max_attempts) = {
            let cfg = self.config.read().unwrap();
            let (b, k) = cfg.get_vision_provider();
            let target = cfg.get_target_value("vision").0.unwrap_or_default();
            let model = if target.is_empty() {
                std::env::var("VISION_MODEL").unwrap_or_default()
            } else {
                target
            };
            (b, k, model, cfg.data.vision.max_attempts)
        };

        if !preferred.is_empty() {
            if let Some(text) = self
                .describe_processed_with_provider(
                    processed,
                    &base_url,
                    &api_key,
                    &preferred,
                    prompt,
                    max_tokens,
                    min_prompt_tokens_override,
                )
                .await
            {
                return Some(text);
            }
            eprintln!("[VisionManager] Model pilihan ({preferred}) gagal, mencoba kandidat lain.");
        }

        let candidates = self.get_candidates().await;
        for model in candidates.into_iter().take(max_attempts) {
            if model == preferred || self.failed_models.contains(&model) {
                continue;
            }
            if let Some(text) = self
                .describe_processed_with_provider(
                    processed,
                    &base_url,
                    &api_key,
                    &model,
                    prompt,
                    max_tokens,
                    min_prompt_tokens_override,
                )
                .await
            {
                return Some(text);
            }
            self.failed_models.insert(model);
        }
        None
    }

    pub async fn describe_processed_with_provider(
        &self,
        processed: &ProcessedImage,
        base_url: &str,
        api_key: &str,
        model: &str,
        prompt: Option<&str>,
        max_tokens: u32,
        min_prompt_tokens_override: Option<u64>,
    ) -> Option<String> {
        let (timeout_ms, min_prompt_tokens, thinking, unavoidable) = {
            let cfg = self.config.read().unwrap();
            (
                cfg.data.vision.timeout_ms,
                min_prompt_tokens_override.unwrap_or(cfg.data.vision.min_prompt_tokens),
                build_thinking_params(&self.catalog, &cfg, model, None),
                is_thinking_unavoidable(&self.catalog, &cfg, model),
            )
        };
        let effective_max_tokens = if unavoidable {
            max_tokens.max(800)
        } else {
            max_tokens
        };
        let default_prompt = if processed.is_animated_grid {
            DEFAULT_GIF_DESCRIBE_PROMPT
        } else {
            DEFAULT_DESCRIBE_PROMPT
        };
        let mut payload = json!({
            "model": model,
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": prompt.unwrap_or(default_prompt)},
                    {"type": "image_url", "image_url": {"url": processed.data_url}}
                ]
            }],
            "max_tokens": effective_max_tokens
        });
        if let Some(obj) = payload.as_object_mut() {
            for (k, v) in &thinking {
                obj.insert(k.clone(), v.clone());
            }
        }

        let res = match chat_completions(&self.http, base_url, api_key, &payload, timeout_ms).await {
            Ok(r) => Ok(r),
            Err(e) if !thinking.is_empty() && is_thinking_param_rejection(&e) => {
                if let Some(obj) = payload.as_object_mut() {
                    for k in thinking.keys() {
                        obj.remove(k);
                    }
                }
                chat_completions(&self.http, base_url, api_key, &payload, timeout_ms).await
            }
            Err(e) => Err(e),
        };

        let res = match res {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[VisionManager] Gagal ({model}): {e}");
                return None;
            }
        };

        let text = res.content.as_deref().map(strip_reasoning).unwrap_or_default();
        if text.is_empty() {
            eprintln!(
                "[VisionManager] Respons kosong dari {model} (prompt_tokens={}, finish_reason={:?}).",
                res.prompt_tokens, res.finish_reason
            );
            return None;
        }
        if min_prompt_tokens > 0 && res.prompt_tokens > 0 && res.prompt_tokens < min_prompt_tokens {
            eprintln!(
                "[VisionManager] Gambar tidak ikut diproses (prompt_tokens={} < {min_prompt_tokens}) pada model {model}",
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

// Blend transparent PNG/GIF pixels over Discord dark grey so emojis stay legible.
fn rgba_to_rgb_on_bg(rgba: &RgbaImage) -> RgbImage {
    const BG: [f32; 3] = [49.0, 51.0, 56.0];
    let (w, h) = rgba.dimensions();
    let mut rgb = RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = px[3] as f32 / 255.0;
        let r = (px[0] as f32 * a + BG[0] * (1.0 - a)).round() as u8;
        let g = (px[1] as f32 * a + BG[1] * (1.0 - a)).round() as u8;
        let b = (px[2] as f32 * a + BG[2] * (1.0 - a)).round() as u8;
        rgb.put_pixel(x, y, Rgb([r, g, b]));
    }
    rgb
}

fn decode_gif_to_grid_or_single(raw_bytes: &[u8], limit: u32) -> Option<ProcessedImage> {
    let decoder = GifDecoder::new(Cursor::new(raw_bytes)).ok()?;
    let frames = decoder.into_frames().collect_frames().ok()?;
    let n = frames.len();
    if n < 2 {
        return None;
    }

    let indices: Vec<usize> = if n >= 6 {
        vec![n / 10, (n * 37) / 100, (n * 63) / 100, (n * 90) / 100]
    } else {
        let take = n.min(4);
        (0..take)
            .map(|i| (i * (n - 1)) / (take - 1).max(1))
            .collect()
    };

    let mut picked = Vec::new();
    for idx in indices {
        if let Some(frame) = frames.get(idx) {
            picked.push(rgba_to_rgb_on_bg(frame.buffer()));
        }
    }
    let cell_max = (limit / 2).clamp(256, 512);
    let grid = compose_rgb_grid(picked, cell_max)?;
    Some(ProcessedImage {
        data_url: grid.data_url,
        is_animated_grid: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba};

    #[test]
    fn decode_gif_builds_2x2_jpeg_grid() {
        let colors = [
            Rgba([255, 0, 0, 255]),
            Rgba([0, 255, 0, 255]),
            Rgba([0, 0, 255, 255]),
            Rgba([255, 255, 0, 255]),
        ];
        let frames: Vec<Frame> = colors
            .into_iter()
            .map(|c| {
                let buf = RgbaImage::from_pixel(32, 32, c);
                Frame::from_parts(buf, 0, 0, Delay::from_numer_denom_ms(100, 1))
            })
            .collect();
        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            enc.encode_frames(frames).unwrap();
        }

        let processed = decode_gif_to_grid_or_single(&gif_bytes, 1024).unwrap();
        assert!(processed.is_animated_grid);
        let b64 = processed
            .data_url
            .strip_prefix("data:image/jpeg;base64,")
            .unwrap();
        let jpeg = BASE64.decode(b64).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    }
}
