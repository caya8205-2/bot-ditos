use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use dashmap::DashSet;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ColorType, Rgb, RgbImage};
use regex::Regex;
use serde_json::json;
use tokio::process::Command;

use crate::config::ConfigStore;
use crate::llm::catalog::ModelCatalog;
use crate::llm::client::{chat_completions, ChatCompletionResult, LlmHttpError};
use crate::llm::thinking::{build_thinking_params, is_thinking_param_rejection, strip_reasoning};

const DEFAULT_FRAME_COUNT: usize = 4;
const GRID_COLUMNS: u32 = 2;
const FRAME_MAX_DIM: u32 = 640;
const VIDEO_MAX_TOKENS: u32 = 8192;

#[derive(Debug, Clone)]
pub struct EncodedVideo {
    pub data_url: String,
    pub mime_type: String,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub struct FrameGrid {
    pub data_url: String,
    pub frames: usize,
}

pub struct VideoVisionManager {
    http: reqwest::Client,
    config: Arc<RwLock<ConfigStore>>,
    catalog: Arc<ModelCatalog>,
    unsupported_models: DashSet<String>,
}

impl VideoVisionManager {
    pub fn new(
        http: reqwest::Client,
        config: Arc<RwLock<ConfigStore>>,
        catalog: Arc<ModelCatalog>,
    ) -> Self {
        Self {
            http,
            config,
            catalog,
            unsupported_models: DashSet::new(),
        }
    }

    pub fn is_available(&self) -> bool {
        let cfg = self.config.read().unwrap();
        let (_, base_url, _) = cfg.get_video_provider();
        let model = cfg.get_target_value("vision_video").0.unwrap_or_default();
        !base_url.is_empty() && !model.is_empty()
    }

    pub async fn fetch_video_as_data_url(&self, video_url: &str) -> anyhow::Result<EncodedVideo> {
        let (download_max, target_bytes, max_duration, max_height) = {
            let cfg = self.config.read().unwrap();
            let v = &cfg.data.vision_video;
            (v.download_max_bytes, v.target_bytes, v.max_duration_s, v.max_height)
        };

        let res = self
            .http
            .get(video_url)
            .timeout(Duration::from_secs(120))
            .header("User-Agent", "BotDitos/3.0 (+discord)")
            .send()
            .await?;
        if !res.status().is_success() {
            anyhow::bail!("Download video gagal: HTTP {}", res.status());
        }
        let content_type = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .unwrap_or("video/mp4")
            .to_string();

        if let Some(len) = res.content_length() {
            if len as usize > download_max {
                anyhow::bail!("Video terlalu besar untuk diunduh ({len} bytes > {download_max})");
            }
        }
        let original = res.bytes().await?.to_vec();
        if original.len() > download_max {
            anyhow::bail!("Video terlalu besar untuk diunduh ({} bytes > {download_max})", original.len());
        }

        let orig_mb = original.len() as f64 / 1_048_576.0;
        if original.len() <= target_bytes {
            println!(
                "[VisionVideo] Video diunduh: {orig_mb:.2}MB ({content_type}), langsung kirim tanpa kompresi."
            );
            return Ok(EncodedVideo {
                data_url: format!("data:{content_type};base64,{}", BASE64.encode(&original)),
                mime_type: content_type,
                bytes: original.len(),
            });
        }

        println!(
            "[VisionVideo] Video diunduh: {orig_mb:.2}MB (> target {:.1}MB), mengompres...",
            target_bytes as f64 / 1_048_576.0
        );
        let compressed = compress_video(&original, target_bytes, max_duration, max_height).await?;
        let comp_bytes = compressed.len();
        println!(
            "[VisionVideo] Dikompres {orig_mb:.2}MB -> {:.2}MB",
            comp_bytes as f64 / 1_048_576.0
        );
        Ok(EncodedVideo {
            data_url: format!("data:video/mp4;base64,{}", BASE64.encode(&compressed)),
            mime_type: "video/mp4".into(),
            bytes: comp_bytes,
        })
    }

    async fn chat_with_thinking(
        &self,
        base_url: &str,
        api_key: &str,
        model: &str,
        mut payload: serde_json::Value,
        timeout_ms: u64,
    ) -> Result<ChatCompletionResult, LlmHttpError> {
        let thinking = {
            let cfg = self.config.read().unwrap();
            build_thinking_params(&self.catalog, &cfg, model, None)
        };
        let has_thinking = !thinking.is_empty();
        if has_thinking {
            if let Some(obj) = payload.as_object_mut() {
                for (k, v) in &thinking {
                    obj.insert(k.clone(), v.clone());
                }
            }
        }
        match chat_completions(&self.http, base_url, api_key, &payload, timeout_ms).await {
            Ok(res) => Ok(res),
            Err(e) if has_thinking && is_thinking_param_rejection(&e) => {
                if let Some(obj) = payload.as_object_mut() {
                    for k in thinking.keys() {
                        obj.remove(k);
                    }
                }
                chat_completions(&self.http, base_url, api_key, &payload, timeout_ms).await
            }
            Err(e) => Err(e),
        }
    }

    pub async fn analyze_video(&self, video_url: &str, filename: &str) -> Option<String> {
        if !self.is_available() {
            return None;
        }
        let (base_url, api_key, model, timeout_ms, min_prompt_tokens) = {
            let cfg = self.config.read().unwrap();
            let (_, b, k) = cfg.get_video_provider();
            let m = cfg.get_target_value("vision_video").0.unwrap_or_default();
            (
                b,
                k,
                m,
                cfg.data.vision_video.timeout_ms,
                cfg.data.vision_video.min_prompt_tokens,
            )
        };
        if self.unsupported_models.contains(&model) {
            println!(
                "[VisionVideo] Skip {model} (ditandai tidak mendukung video, pakai jalur grid frame)."
            );
            return None;
        }

        println!("[VisionVideo] Memproses video dengan {model}...");
        let video = match self.fetch_video_as_data_url(video_url).await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[VisionVideo] Gagal siapkan video: {e}");
                return None;
            }
        };

        let prompt = "Deskripsikan isi video ini secara detail tapi ringkas, dalam bahasa Indonesia. Sebutkan apa yang terjadi, urutan kejadian penting, objek/orang yang muncul, dan teks yang terlihat di layar (jika ada). Fokus ke hal yang penting saja.";
        let parts = [
            (
                "video_url",
                json!({"type": "video_url", "video_url": {"url": video.data_url}}),
            ),
            (
                "file",
                json!({"type": "file", "file": {"filename": filename, "file_data": video.data_url}}),
            ),
        ];

        for (label, part) in parts {
            let payload = json!({
                "model": model,
                "messages": [{
                    "role": "user",
                    "content": [
                        {"type": "text", "text": prompt},
                        part
                    ]
                }],
                "max_tokens": VIDEO_MAX_TOKENS
            });
            match self
                .chat_with_thinking(&base_url, &api_key, &model, payload, timeout_ms)
                .await
            {
                Ok(res) => {
                    println!("[VisionVideo] Diterima via format \"{label}\"");
                    let text = res.content.as_deref().map(strip_reasoning).unwrap_or_default();
                    let finish = res.finish_reason.as_deref().unwrap_or("unknown");
                    if res.prompt_tokens < min_prompt_tokens {
                        self.unsupported_models.insert(model.clone());
                        eprintln!(
                            "[VisionVideo] Video tidak ikut diproses oleh {model}: prompt_tokens={} (min={min_prompt_tokens}).",
                            res.prompt_tokens
                        );
                        return None;
                    }
                    if looks_like_video_refusal(&text) {
                        self.unsupported_models.insert(model.clone());
                        eprintln!("[VisionVideo] Model {model} menolak memproses video.");
                        return None;
                    }
                    if text.is_empty() {
                        // Do not blacklist: video tokens were processed, likely exhausted output/reasoning budget.
                        eprintln!(
                            "[VisionVideo] Respons kosong dari {model} (finish={finish}, prompt_tokens={}).",
                            res.prompt_tokens
                        );
                        return None;
                    }
                    if finish == "length" {
                        eprintln!(
                            "[VisionVideo] Peringatan: deskripsi video terpotong oleh batas max_tokens ({VIDEO_MAX_TOKENS})."
                        );
                    }
                    println!(
                        "[VisionVideo] Selesai ({:.2}MB) -> {} karakter (prompt_tokens={}, finish={finish})",
                        video.bytes as f64 / 1_048_576.0,
                        text.len(),
                        res.prompt_tokens
                    );
                    return Some(text);
                }
                Err(e) => {
                    let msg = e.to_string().to_lowercase();
                    let is_rate = e.is_rate_limit()
                        || msg.contains("rate limit")
                        || msg.contains("quota")
                        || msg.contains("balance");
                    let is_format = !is_rate
                        && (msg.contains("invalid input")
                            || msg.contains("unsupported")
                            || msg.contains("not support")
                            || msg.contains("video_url")
                            || msg.contains("file_data"));
                    if is_format {
                        eprintln!("[VisionVideo] Format \"{label}\" ditolak {model}: {e}");
                        continue;
                    }
                    // Transient error (429/5xx/timeout): do not mark model unsupported.
                    eprintln!("[VisionVideo] Gagal ({model}): {e}");
                    return None;
                }
            }
        }
        self.unsupported_models.insert(model);
        None
    }

    pub async fn analyze_image_grid(&self, data_url: &str) -> Option<String> {
        if !self.is_available() {
            return None;
        }
        let (base_url, api_key, model, timeout_ms) = {
            let cfg = self.config.read().unwrap();
            let (_, b, k) = cfg.get_video_provider();
            let m = cfg.get_target_value("vision_video").0.unwrap_or_default();
            (b, k, m, cfg.data.vision_video.timeout_ms)
        };
        println!("[VisionVideo] Menganalisis grid frame dengan {model}...");
        let payload = json!({
            "model": model,
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": "Gambar ini berisi beberapa frame yang diambil dari sebuah video, tersusun sebagai grid. Jelaskan isi videonya secara detail tapi ringkas dalam bahasa Indonesia: apa yang terjadi, objek/orang yang muncul, suasana, dan teks yang terlihat di layar."},
                    {"type": "image_url", "image_url": {"url": data_url}}
                ]
            }],
            "max_tokens": VIDEO_MAX_TOKENS
        });
        let res = match self
            .chat_with_thinking(&base_url, &api_key, &model, payload, timeout_ms)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[VisionVideo] Gagal analisis grid frame ({model}): {e}");
                return None;
            }
        };
        let text = res.content.as_deref().map(strip_reasoning).unwrap_or_default();
        let finish = res.finish_reason.as_deref().unwrap_or("unknown");
        if text.is_empty() {
            eprintln!(
                "[VisionVideo] Respons grid frame kosong dari {model} (finish={finish}, prompt_tokens={}).",
                res.prompt_tokens
            );
            None
        } else {
            if finish == "length" {
                eprintln!(
                    "[VisionVideo] Peringatan: deskripsi grid frame terpotong oleh batas max_tokens ({VIDEO_MAX_TOKENS})."
                );
            }
            Some(text)
        }
    }

    pub async fn extract_frame_grid(&self, video_url: &str) -> Option<FrameGrid> {
        let max_bytes = self.config.read().unwrap().data.vision_video.download_max_bytes;
        let res = self
            .http
            .get(video_url)
            .timeout(Duration::from_secs(120))
            .header("User-Agent", "BotDitos/3.0 (+discord)")
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let bytes = res.bytes().await.ok()?;
        if bytes.len() > max_bytes {
            return None;
        }
        extract_frame_grid_from_bytes(&bytes).await
    }
}

pub(crate) async fn extract_frame_grid_from_bytes(bytes: &[u8]) -> Option<FrameGrid> {
    let tmp_dir = make_temp_dir("ditos-vid")?;
    let input_path = tmp_dir.join("input.mp4");
    if tokio::fs::write(&input_path, bytes).await.is_err() {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return None;
    }

    let (duration, _) = probe_media(&input_path).await;
    let dur_label = duration
        .map(|d| format!("{d:.1}s"))
        .unwrap_or_else(|| "unknown".into());
    println!(
        "[VisionVideo] Fallback ekstraksi {DEFAULT_FRAME_COUNT} frame (ukuran: {:.2}MB, durasi: {dur_label})...",
        bytes.len() as f64 / 1_048_576.0
    );
    let mut timestamps = Vec::new();
    if let Some(dur) = duration.filter(|&d| d > 0.5) {
        for i in 0..DEFAULT_FRAME_COUNT {
            let t = dur * ((i + 1) as f64 / (DEFAULT_FRAME_COUNT + 1) as f64);
            timestamps.push(t.clamp(0.0, (dur - 0.1).max(0.0)));
        }
    } else {
        timestamps.push(0.0);
    }

    let ffmpeg = ffmpeg_bin();
    let mut frame_bytes = Vec::new();
    for (i, ts) in timestamps.iter().enumerate() {
        let out_path = tmp_dir.join(format!("frame-{i}.jpg"));
        let status = run_ffmpeg(
            &ffmpeg,
            &[
                "-ss".to_string(),
                format!("{ts:.2}"),
                "-i".to_string(),
                input_path.to_string_lossy().to_string(),
                "-frames:v".to_string(),
                "1".to_string(),
                "-vf".to_string(),
                format!("scale={FRAME_MAX_DIM}:-2"),
                "-y".to_string(),
                out_path.to_string_lossy().to_string(),
            ],
            30_000,
        )
        .await;
        if status.is_ok() {
            if let Ok(buf) = tokio::fs::read(&out_path).await {
                if !buf.is_empty() {
                    frame_bytes.push(buf);
                }
            }
        }
    }
    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;

    if frame_bytes.is_empty() {
        return None;
    }

    let grid = tokio::task::spawn_blocking(move || compose_frame_grid(frame_bytes))
        .await
        .ok()
        .flatten();
    if let Some(ref g) = grid {
        println!("[VisionVideo] Grid {} frame siap.", g.frames);
    }
    grid
}

fn compose_frame_grid(raw_frames: Vec<Vec<u8>>) -> Option<FrameGrid> {
    let mut imgs: Vec<RgbImage> = Vec::new();
    for buf in raw_frames {
        if let Ok(img) = image::load_from_memory(&buf) {
            imgs.push(img.to_rgb8());
        }
    }
    compose_rgb_grid(imgs, FRAME_MAX_DIM)
}

pub(crate) fn compose_rgb_grid(imgs: Vec<RgbImage>, cell_max_dim: u32) -> Option<FrameGrid> {
    let resized_imgs: Vec<RgbImage> = imgs
        .into_iter()
        .map(|img| {
            if img.width() > cell_max_dim || img.height() > cell_max_dim {
                image::DynamicImage::ImageRgb8(img)
                    .resize(cell_max_dim, cell_max_dim, FilterType::Triangle)
                    .to_rgb8()
            } else {
                img
            }
        })
        .collect();
    if resized_imgs.is_empty() {
        return None;
    }
    let cell_w = resized_imgs
        .iter()
        .map(|i| i.width())
        .max()
        .unwrap_or(cell_max_dim);
    let cell_h = resized_imgs
        .iter()
        .map(|i| i.height())
        .max()
        .unwrap_or(cell_max_dim);
    let rows = (resized_imgs.len() as u32).div_ceil(GRID_COLUMNS);
    let mut canvas = RgbImage::from_pixel(cell_w * GRID_COLUMNS, cell_h * rows, Rgb([20, 20, 20]));

    for (i, frame) in resized_imgs.iter().enumerate() {
        let ox = ((i as u32) % GRID_COLUMNS) * cell_w;
        let oy = ((i as u32) / GRID_COLUMNS) * cell_h;
        image::imageops::overlay(&mut canvas, frame, ox as i64, oy as i64);
    }

    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut out), 82);
    enc.encode(
        canvas.as_raw(),
        canvas.width(),
        canvas.height(),
        ColorType::Rgb8.into(),
    )
    .ok()?;
    Some(FrameGrid {
        data_url: format!("data:image/jpeg;base64,{}", BASE64.encode(&out)),
        frames: resized_imgs.len(),
    })
}

async fn compress_video(
    input: &[u8],
    target_bytes: usize,
    max_duration_s: f64,
    max_height: u32,
) -> anyhow::Result<Vec<u8>> {
    let tmp_dir = make_temp_dir("ditos-vcompress")
        .ok_or_else(|| anyhow::anyhow!("Gagal buat temp dir untuk kompresi video"))?;
    let input_path = tmp_dir.join("in.mp4");
    tokio::fs::write(&input_path, input).await?;

    let (duration, has_audio) = probe_media(&input_path).await;
    let dur_label = duration
        .map(|d| format!("{d:.1}"))
        .unwrap_or_else(|| "unknown".into());
    println!("[VisionVideo] Probe: durasi={dur_label}s, audio={has_audio}");
    let effective_dur = duration.map(|d| d.min(max_duration_s)).unwrap_or(max_duration_s).max(1.0);
    let audio_bps: u64 = 48 * 1024;
    let raw_video_bps = ((target_bytes as f64 * 0.85 * 8.0) / effective_dur) - audio_bps as f64;
    let base_bps = (raw_video_bps as i64).max((150 * 1024) as i64) as u64;

    let attempts = [
        (base_bps, max_height),
        ((base_bps as f64 * 0.6) as u64, max_height.min(360)),
        ((base_bps as f64 * 0.35) as u64, max_height.min(240)),
    ];

    let ffmpeg = ffmpeg_bin();
    let mut best: Option<Vec<u8>> = None;
    for (bps, height) in attempts {
        let out_path = tmp_dir.join(format!("out-{height}-{bps}.mp4"));
        let mut args = vec![
            "-i".to_string(),
            input_path.to_string_lossy().to_string(),
        ];
        if should_trim_duration(duration, max_duration_s) {
            args.extend(["-t".to_string(), format!("{max_duration_s:.2}")]);
        }
        args.extend([
            "-vf".to_string(),
            format!("scale=w=-2:h={height}:force_original_aspect_ratio=decrease,scale=trunc(iw/2)*2:trunc(ih/2)*2"),
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            "veryfast".to_string(),
            "-b:v".to_string(),
            bps.to_string(),
            "-maxrate".to_string(),
            ((bps as f64 * 1.2) as u64).to_string(),
            "-bufsize".to_string(),
            (bps * 2).to_string(),
        ]);
        if has_audio {
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                audio_bps.to_string(),
                "-ac".to_string(),
                "1".to_string(),
            ]);
        } else {
            args.push("-an".to_string());
        }
        args.extend([
            "-movflags".to_string(),
            "+faststart".to_string(),
            "-y".to_string(),
            out_path.to_string_lossy().to_string(),
        ]);

        match run_ffmpeg(&ffmpeg, &args, 180_000).await {
            Ok(()) => {
                if let Ok(buf) = tokio::fs::read(&out_path).await {
                    if buf.len() <= target_bytes {
                        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                        return Ok(buf);
                    }
                    println!(
                        "[VisionVideo] Percobaan {height}p@{}k = {:.2}MB, masih di atas target.",
                        bps / 1024,
                        buf.len() as f64 / 1_048_576.0
                    );
                    if best.as_ref().is_none_or(|b| buf.len() < b.len()) {
                        best = Some(buf);
                    }
                }
            }
            Err(e) => {
                eprintln!("[VisionVideo] Percobaan {height}p gagal: {e}");
            }
        }
    }

    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
    best.filter(|b| b.len() <= target_bytes)
        .ok_or_else(|| anyhow::anyhow!("Gagal mengompres video ke target {target_bytes} bytes"))
}

fn should_trim_duration(duration: Option<f64>, max_duration_s: f64) -> bool {
    duration.is_none_or(|d| d > max_duration_s)
}

pub fn ffmpeg_bin() -> String {
    std::env::var("FFMPEG_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "ffmpeg".into())
}

async fn run_ffmpeg(bin: &str, args: &[String], timeout_ms: u64) -> anyhow::Result<()> {
    let child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let output = tokio::time::timeout(Duration::from_millis(timeout_ms), child.wait_with_output())
        .await??;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.chars().rev().take(250).collect::<Vec<_>>().into_iter().rev().collect();
        anyhow::bail!("ffmpeg exit {}: {tail}", output.status)
    }
}

async fn probe_media(path: &Path) -> (Option<f64>, bool) {
    let bin = ffmpeg_bin();
    let Ok(output) = Command::new(bin)
        .arg("-i")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
    else {
        return (None, false);
    };
    let text = String::from_utf8_lossy(&output.stderr);
    static DUR_RE: OnceLock<Regex> = OnceLock::new();
    static AUD_RE: OnceLock<Regex> = OnceLock::new();
    let dur_re = DUR_RE.get_or_init(|| Regex::new(r"Duration:\s*(\d+):(\d+):(\d+\.?\d*)").unwrap());
    let aud_re = AUD_RE.get_or_init(|| Regex::new(r"Stream #\d+:\d+.*: Audio:").unwrap());
    let duration = dur_re.captures(&text).and_then(|c| {
        let h: f64 = c.get(1)?.as_str().parse().ok()?;
        let m: f64 = c.get(2)?.as_str().parse().ok()?;
        let s: f64 = c.get(3)?.as_str().parse().ok()?;
        Some(h * 3600.0 + m * 60.0 + s)
    });
    (duration, aud_re.is_match(&text))
}

fn make_temp_dir(prefix: &str) -> Option<PathBuf> {
    let path = std::env::temp_dir().join(format!("{prefix}-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&path).ok()?;
    Some(path)
}

pub fn looks_like_video_refusal(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    let res = PATTERNS.get_or_init(|| {
        [
            r"tidak (bisa|dapat|mampu) (memproses|melihat|menonton|membuka|menerima|mengakses).{0,30}(video|file)",
            r"tidak menerima (video|file)",
            r"video (apa pun|tersebut|ini)?.{0,20}tidak (masuk|diterima|terkirim|sampai)",
            r"tidak (punya|memiliki) kemampuan.{0,40}(video|melihat|memproses)",
            r"(file|videonya?).{0,25}(tidak|gak|ga) (nyampe|sampai|masuk|terkirim)",
            r"cannot (process|view|watch|access|open).{0,30}(video|file)",
            r"not (able|support).{0,30}(video)",
            r"no video.{0,20}(received|provided|attached)",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    let lower = text.to_lowercase();
    res.iter().any(|re| re.is_match(&lower))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_video_refusal_phrases() {
        assert!(looks_like_video_refusal("Maaf, saya tidak bisa memproses video ini."));
        assert!(looks_like_video_refusal("I cannot process video attachments."));
        assert!(!looks_like_video_refusal("Videonya memperlihatkan kucing lompat dari meja."));
    }

    #[test]
    fn trim_duration_only_when_missing_or_exceeds_limit() {
        assert!(!should_trim_duration(Some(16.6), 90.0));
        assert!(!should_trim_duration(Some(90.0), 90.0));
        assert!(should_trim_duration(Some(95.0), 90.0));
        assert!(should_trim_duration(None, 90.0));
    }
}
