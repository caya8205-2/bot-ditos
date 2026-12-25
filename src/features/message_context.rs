use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};
use serenity::all::{Attachment, Context, Message};

use crate::llm::vision::ProcessedImage;
use crate::state::{AppState, HistoryEntry, ReplyMeta};

pub const MAX_IMAGES_PER_PROMPT: usize = 3;
pub const MAX_VIDEOS_PER_PROMPT: usize = 1;
const DESCRIPTION_CACHE_LIMIT: usize = 60;
const PROCESSED_IMAGE_CACHE_LIMIT: usize = 12;
const VIDEO_CACHE_LIMIT: usize = 6;

#[derive(Debug, Clone)]
pub struct ImageCandidate {
    pub url: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct VideoCandidate {
    pub url: String,
    pub filename: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct ImageEntry {
    pub label: String,
    pub data_url: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CachedVideo {
    pub mode: &'static str, // "direct" | "description" | "frames"
    pub data_url: Option<String>,
    pub description: Option<String>,
    pub frame_count: usize,
}

#[derive(Debug, Clone)]
pub struct VideoEntry {
    pub label: String,
    pub inner: CachedVideo,
}

struct BoundedMap<V> {
    items: VecDeque<(String, V)>,
    limit: usize,
}

impl<V: Clone> BoundedMap<V> {
    fn new(limit: usize) -> Self {
        Self {
            items: VecDeque::new(),
            limit,
        }
    }

    fn get(&self, key: &str) -> Option<V> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    fn insert(&mut self, key: String, val: V) {
        self.items.retain(|(k, _)| k != &key);
        self.items.push_back((key, val));
        while self.items.len() > self.limit {
            self.items.pop_front();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEmojiRef {
    pub id: String,
    pub name: String,
    pub animated: bool,
}

impl CustomEmojiRef {
    pub fn raw_tag(&self) -> String {
        if self.animated {
            format!("<a:{}:{}>", self.name, self.id)
        } else {
            format!("<:{}:{}>", self.name, self.id)
        }
    }
}

pub struct MediaContextCache {
    descriptions: Mutex<BoundedMap<String>>,
    processed_images: Mutex<BoundedMap<ProcessedImage>>,
    videos: Mutex<BoundedMap<CachedVideo>>,
}

impl Default for MediaContextCache {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaContextCache {
    pub fn new() -> Self {
        Self {
            descriptions: Mutex::new(BoundedMap::new(DESCRIPTION_CACHE_LIMIT)),
            processed_images: Mutex::new(BoundedMap::new(PROCESSED_IMAGE_CACHE_LIMIT)),
            videos: Mutex::new(BoundedMap::new(VIDEO_CACHE_LIMIT)),
        }
    }
}

pub fn is_image_attachment(att: &Attachment) -> bool {
    if att
        .content_type
        .as_deref()
        .is_some_and(|ct| ct.starts_with("image/"))
    {
        return true;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\.(png|jpe?g|gif|webp|bmp|avif)$").unwrap())
        .is_match(&att.filename)
}

pub fn is_video_attachment(att: &Attachment) -> bool {
    if att
        .content_type
        .as_deref()
        .is_some_and(|ct| ct.starts_with("video/"))
    {
        return true;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\.(mp4|mov|webm|mkv|avi|m4v)$").unwrap())
        .is_match(&att.filename)
}

pub fn get_image_attachments(msg: &Message) -> Vec<&Attachment> {
    msg.attachments.iter().filter(|a| is_image_attachment(a)).collect()
}

pub fn get_video_attachments(msg: &Message) -> Vec<&Attachment> {
    msg.attachments.iter().filter(|a| is_video_attachment(a)).collect()
}

/// Collect image and GIF URLs from both attachments and embeds (Tenor/Giphy `gifv` and `image`).
pub fn get_message_image_urls(msg: &Message) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |url: String| {
        if !url.is_empty() && seen.insert(url.clone()) {
            urls.push(url);
        }
    };

    for att in get_image_attachments(msg) {
        push(att.url.clone());
    }
    for embed in &msg.embeds {
        match embed.kind.as_deref() {
            Some("gifv") => {
                if let Some(ref v) = embed.video {
                    if !v.url.is_empty() {
                        push(v.url.clone());
                        continue;
                    }
                    if let Some(ref p) = v.proxy_url {
                        push(p.clone());
                        continue;
                    }
                }
                if let Some(ref t) = embed.thumbnail {
                    push(t.url.clone());
                }
            }
            Some("image") => {
                if let Some(ref i) = embed.image {
                    push(i.url.clone());
                } else if let Some(ref t) = embed.thumbnail {
                    push(t.url.clone());
                }
            }
            _ => {}
        }
    }
    urls
}

/// Refetch once after a short delay when a Tenor/Giphy/GIF link arrived before Discord populated embeds.
pub async fn resolve_message_with_embeds(ctx: &Context, msg: &Message) -> Message {
    if msg.embeds.is_empty() {
        let lower = msg.content.to_lowercase();
        let maybe_gif_link = lower.contains("tenor.com")
            || lower.contains("giphy.com")
            || lower.contains("klipy.com")
            || lower.contains(".gif");
        if maybe_gif_link {
            tokio::time::sleep(Duration::from_millis(800)).await;
            if let Ok(refetched) = msg.channel_id.message(&ctx.http, msg.id).await {
                return refetched;
            }
        }
    }
    msg.clone()
}

pub fn extract_custom_emojis(text: &str) -> Vec<CustomEmojiRef> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"<(a?):([a-zA-Z0-9_]{1,64}):(\d{15,22})>").unwrap());
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for caps in re.captures_iter(text) {
        let id = caps[3].to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(CustomEmojiRef {
            animated: &caps[1] == "a",
            name: caps[2].to_string(),
            id,
        });
    }
    out
}

/// Build custom emoji context lines, analyzing uncached emojis from current/reply text once via vision.
pub async fn build_emoji_context(
    state: &AppState,
    current_text: &str,
    ref_text: Option<&str>,
    history: &[HistoryEntry],
) -> (Vec<String>, usize, usize) {
    const MAX_LEARN_PER_MSG: usize = 5;
    const MAX_TOTAL_LINES: usize = 6;
    const EMOJI_PROMPT: &str = "Ini custom emoji/stiker kecil dari Discord. Jelaskan ekspresi, karakter, atau maknanya secara sangat singkat (maksimal 12 kata) dalam bahasa Indonesia.";

    let mut primary = extract_custom_emojis(current_text);
    if let Some(rt) = ref_text {
        for e in extract_custom_emojis(rt) {
            if !primary.iter().any(|x| x.id == e.id) {
                primary.push(e);
            }
        }
    }

    let mut active_vision: Option<Option<(String, String, String)>> = None;
    let mut seen_ids = HashSet::new();
    let mut lines = Vec::new();
    let mut newly_learned = 0usize;
    let mut cache_hits = 0usize;

    for emoji in primary.into_iter().take(MAX_LEARN_PER_MSG) {
        seen_ids.insert(emoji.id.clone());
        if let Some(desc) = state.db.get_emoji_description(&emoji.id) {
            cache_hits += 1;
            lines.push(format!("- {} = {desc}", emoji.raw_tag()));
            continue;
        }
        if active_vision.is_none() {
            active_vision = Some(state.llm.get_active_vision_provider().await);
        }
        let active_provider = active_vision.as_ref().and_then(Option::as_ref);
        if active_provider.is_none() && !state.vision.is_available() {
            continue;
        }

        let png_url = format!("https://cdn.discordapp.com/emojis/{}.png?size=128", emoji.id);
        let processed = if emoji.animated {
            let gif_url = format!("https://cdn.discordapp.com/emojis/{}.gif?size=128", emoji.id);
            match state.vision.fetch_and_process_image(&gif_url, None).await {
                Ok(p) => Ok(p),
                Err(_) => state.vision.fetch_and_process_image(&png_url, None).await,
            }
        } else {
            state.vision.fetch_and_process_image(&png_url, None).await
        };
        let processed = match processed {
            Ok(p) => p,
            Err(e) => {
                eprintln!(
                    "[EmojiCache] Gagal unduh/proses emoji :{}: ({}): {e}",
                    emoji.name, emoji.id
                );
                continue;
            }
        };

        // Small 128x128 emojis can use <100 prompt tokens on native-res ViTs.
        let (desc, source) = if let Some((base_url, api_key, model)) = active_provider {
            let d = state
                .vision
                .describe_processed_with_provider(
                    &processed,
                    base_url,
                    api_key,
                    model,
                    Some(EMOJI_PROMPT),
                    300,
                    Some(0),
                )
                .await;
            (d, model.as_str())
        } else {
            let d = state
                .vision
                .describe_processed_with_fallback(&processed, Some(EMOJI_PROMPT), 300, Some(0))
                .await;
            (d, "vision-manager")
        };

        if let Some(d) = desc {
            let clean = d.split_whitespace().collect::<Vec<_>>().join(" ");
            state
                .db
                .upsert_emoji_description(&emoji.id, &emoji.name, emoji.animated, &clean);
            println!(
                "[EmojiCache] Menganalisis emoji baru :{}: ({}) via {source} -> {clean}",
                emoji.name, emoji.id
            );
            newly_learned += 1;
            lines.push(format!("- {} = {clean}", emoji.raw_tag()));
        }
    }

    // History emojis are strictly cache-only (no extra vision API calls).
    for m in history.iter().rev() {
        if lines.len() >= MAX_TOTAL_LINES {
            break;
        }
        for emoji in extract_custom_emojis(&m.content) {
            if lines.len() >= MAX_TOTAL_LINES {
                break;
            }
            if !seen_ids.insert(emoji.id.clone()) {
                continue;
            }
            if let Some(desc) = state.db.get_emoji_description(&emoji.id) {
                cache_hits += 1;
                lines.push(format!("- {} = {desc}", emoji.raw_tag()));
            }
        }
    }

    (lines, newly_learned, cache_hits)
}

pub async fn resolve_referenced_message(ctx: &Context, msg: &Message) -> Option<Message> {
    if let Some(ref m) = msg.referenced_message {
        return Some((**m).clone());
    }
    let ref_info = msg.message_reference.as_ref()?;
    let ref_msg_id = ref_info.message_id?;
    let ch_id = ref_info.channel_id;
    ch_id.message(&ctx.http, ref_msg_id).await.ok()
}

pub fn build_history_meta(
    msg: &Message,
    referenced: Option<&Message>,
) -> (Vec<String>, Vec<String>, Option<ReplyMeta>) {
    let image_urls = get_message_image_urls(msg);
    let video_urls: Vec<String> = get_video_attachments(msg)
        .into_iter()
        .map(|a| a.url.clone())
        .collect();
    let reply_to = msg.message_reference.as_ref().and_then(|r| {
        let mid = r.message_id?.get().to_string();
        let target = referenced.or(msg.referenced_message.as_deref());
        Some(ReplyMeta {
            message_id: mid,
            username: target.map(|t| t.author.name.clone()),
            content: target
                .map(|t| t.content.trim().chars().take(240).collect::<String>())
                .filter(|s| !s.is_empty()),
        })
    });
    (image_urls, video_urls, reply_to)
}

pub fn prompt_references_image(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(gambar|gmbr|foto|pic|pict|picture|image|img|gif|animasi|emote|emoji|screenshot|screen\s?shot|ss|meme|thumbnail|poster|liat|lihat|ngeliat|kelihatan|keliatan|kelihatannya|baca\s+lagi|baca\s+ulang|cek\s+lagi|perhatiin|yang\s+tadi|yg\s+tadi|yang\s+barusan|yg\s+barusan|yang\s+ini|yg\s+ini|yang\s+itu|yg\s+itu|ini\s+apa|itu\s+apa|tulisan|teks\s+di|warna)\b",
        )
        .unwrap()
    });
    re.is_match(text)
}

fn truncate_snippet(text: &str, max_len: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return String::new();
    }
    if clean.chars().count() > max_len {
        let head: String = clean.chars().take(max_len.saturating_sub(3)).collect();
        format!("{head}...")
    } else {
        clean
    }
}

pub fn collect_image_candidates(
    msg_author: &str,
    current_urls: &[String],
    ref_author: Option<&str>,
    ref_content: Option<&str>,
    ref_urls: &[String],
    history: &[HistoryEntry],
    prompt_text: &str,
    history_mode: &str,
    max_images: usize,
    seen_history_urls: Option<&HashSet<String>>,
) -> Vec<ImageCandidate> {
    let mode = match history_mode.trim().to_lowercase().as_str() {
        "always" => "always",
        "off" => "off",
        _ => "keyword",
    };
    let allow_history = mode == "always" || (mode == "keyword" && prompt_references_image(prompt_text));

    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    for (idx, url) in current_urls.iter().enumerate() {
        if url.is_empty() || candidates.len() >= max_images || !seen.insert(url.clone()) {
            continue;
        }
        let label = if current_urls.len() > 1 {
            format!("Gambar #{} pada pesan {msg_author} SEKARANG (FOKUS UTAMA)", idx + 1)
        } else {
            format!("Gambar pada pesan {msg_author} SEKARANG (FOKUS UTAMA)")
        };
        candidates.push(ImageCandidate {
            url: url.clone(),
            label,
        });
    }

    if !ref_urls.is_empty() && candidates.len() < max_images {
        let ra = ref_author.unwrap_or("user");
        let snip = truncate_snippet(ref_content.unwrap_or(""), 80);
        let suffix = if snip.is_empty() {
            String::new()
        } else {
            format!(" (teks: \"{snip}\")")
        };
        for url in ref_urls {
            if url.is_empty() || candidates.len() >= max_images || !seen.insert(url.clone()) {
                continue;
            }
            candidates.push(ImageCandidate {
                url: url.clone(),
                label: format!("Gambar pada pesan {ra} yang sedang direply{suffix}"),
            });
        }
    }

    let remaining = max_images.saturating_sub(candidates.len());
    let include_unseen = mode != "off" && seen_history_urls.is_some();
    if (allow_history || include_unseen) && remaining > 0 {
        let mut picked_rev: Vec<(String, String, String)> = Vec::new();
        'outer: for m in history.iter().rev() {
            for url in m.image_urls.iter().rev() {
                if url.is_empty() {
                    continue;
                }
                if !allow_history && seen_history_urls.is_some_and(|s| s.contains(url)) {
                    continue;
                }
                if !seen.insert(url.clone()) {
                    continue;
                }
                picked_rev.push((
                    url.clone(),
                    m.username.clone(),
                    truncate_snippet(&m.content, 80),
                ));
                if picked_rev.len() >= remaining {
                    break 'outer;
                }
            }
        }
        picked_rev.reverse();
        let total = picked_rev.len();
        for (idx, (url, username, snip)) in picked_rev.into_iter().enumerate() {
            let text_note = if snip.is_empty() {
                ", tanpa teks".to_string()
            } else {
                format!(", teks: \"{snip}\"")
            };
            let order_note = if total > 1 {
                let pos = if idx == 0 {
                    "lebih awal"
                } else if idx + 1 == total {
                    "lebih baru"
                } else {
                    "urutan tengah"
                };
                format!(" #{} ({pos}{text_note})", idx + 1)
            } else if !snip.is_empty() {
                format!(" (teks: \"{snip}\")")
            } else {
                String::new()
            };
            candidates.push(ImageCandidate {
                url,
                label: format!("Referensi gambar sebelumnya dari {username}{order_note}"),
            });
        }
    }

    candidates
}

pub fn format_history_lines(messages: &[HistoryEntry]) -> Vec<String> {
    messages
        .iter()
        .map(|m| {
            let text = m.content.trim();
            if is_rp_action(text) {
                return format!("{}: [aksi RP]", m.username);
            }
            let mut bits = Vec::new();
            if let Some(ref r) = m.reply_to {
                let target = r
                    .username
                    .as_deref()
                    .map(|u| format!("@{u}"))
                    .unwrap_or_else(|| "pesan lain".into());
                let snip = r
                    .content
                    .as_deref()
                    .map(|c| {
                        let s: String = c.chars().take(120).collect();
                        format!(": \"{s}\"")
                    })
                    .unwrap_or_default();
                bits.push(format!("(membalas {target}{snip})"));
            }
            if !m.image_urls.is_empty() {
                if m.image_urls.len() > 1 {
                    bits.push(format!("[mengirim {} gambar]", m.image_urls.len()));
                } else {
                    bits.push("[mengirim gambar]".into());
                }
            }
            let suffix = if bits.is_empty() {
                String::new()
            } else {
                format!(" {}", bits.join(" "))
            };
            let body = if !text.is_empty() {
                text
            } else if !bits.is_empty() {
                ""
            } else {
                "[pesan kosong]"
            };
            format!("{}{suffix}: {body}", m.username)
                .trim_end()
                .to_string()
        })
        .collect()
}

pub fn is_rp_action(text: &str) -> bool {
    text.len() >= 2 && text.starts_with('*') && text.ends_with('*') && !text.contains('\n')
}

pub fn filter_channel_history(messages: &[HistoryEntry]) -> Vec<HistoryEntry> {
    messages
        .iter()
        .filter(|m| {
            let is_bot_name = m.username.contains("Bot");
            let is_our_bot = matches!(m.username.as_str(), "Bot Ditos" | "Bot Tia" | "Kumarine");
            if is_bot_name && !is_our_bot {
                return false;
            }
            if is_rp_action(m.content.trim()) {
                return false;
            }
            true
        })
        .cloned()
        .collect()
}

pub async fn build_image_context(state: &AppState, candidates: &[ImageCandidate]) -> Vec<ImageEntry> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let active_model = state.llm.get_active_chat_model_info().model;
    let direct_vision = state
        .llm
        .catalog
        .is_vision_supported_async(&state.http, &state.config, &active_model)
        .await;

    for cand in candidates {
        if entries.len() >= MAX_IMAGES_PER_PROMPT || !seen.insert(&cand.url) {
            continue;
        }
        if let Some(cached) = state
            .message_ctx_cache
            .processed_images
            .lock()
            .unwrap()
            .get(&cand.url)
        {
            let label = if cached.is_animated_grid {
                format!("{} (GIF animasi, 4 frame urut kiri-atas ke kanan-bawah)", cand.label)
            } else {
                cand.label.clone()
            };
            entries.push(ImageEntry {
                label,
                data_url: Some(cached.data_url),
                description: None,
            });
            continue;
        }
        if let Some(desc) = state
            .message_ctx_cache
            .descriptions
            .lock()
            .unwrap()
            .get(&cand.url)
        {
            entries.push(ImageEntry {
                label: cand.label.clone(),
                data_url: None,
                description: Some(desc),
            });
            continue;
        }

        if direct_vision {
            match state.vision.fetch_and_process_image(&cand.url, None).await {
                Ok(processed) => {
                    let label = if processed.is_animated_grid {
                        format!("{} (GIF animasi, 4 frame urut kiri-atas ke kanan-bawah)", cand.label)
                    } else {
                        cand.label.clone()
                    };
                    state
                        .message_ctx_cache
                        .processed_images
                        .lock()
                        .unwrap()
                        .insert(cand.url.clone(), processed.clone());
                    entries.push(ImageEntry {
                        label,
                        data_url: Some(processed.data_url),
                        description: None,
                    });
                    continue;
                }
                Err(e) => {
                    eprintln!("[VisionContext] Direct vision gagal ({e}), fallback ke vision manager.");
                }
            }
        }

        if let Some(desc) = state.vision.describe_image(&cand.url, None, 1500).await {
            state
                .message_ctx_cache
                .descriptions
                .lock()
                .unwrap()
                .insert(cand.url.clone(), desc.clone());
            entries.push(ImageEntry {
                label: cand.label.clone(),
                data_url: None,
                description: Some(desc),
            });
        }
    }
    entries
}

pub async fn build_video_context(
    state: &AppState,
    candidates: &[VideoCandidate],
    model_name: &str,
) -> Vec<VideoEntry> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let direct_video = state
        .llm
        .catalog
        .is_video_supported_async(&state.http, &state.config, model_name)
        .await;

    for cand in candidates {
        if entries.len() >= MAX_VIDEOS_PER_PROMPT || !seen.insert(&cand.url) {
            continue;
        }
        if let Some(cached) = state.message_ctx_cache.videos.lock().unwrap().get(&cand.url) {
            entries.push(VideoEntry {
                label: cand.label.clone(),
                inner: cached,
            });
            continue;
        }

        // Path 1: direct video to main model
        if direct_video {
            if let Ok(vid) = state.video_vision.fetch_video_as_data_url(&cand.url).await {
                let inner = CachedVideo {
                    mode: "direct",
                    data_url: Some(vid.data_url),
                    description: None,
                    frame_count: 0,
                };
                state
                    .message_ctx_cache
                    .videos
                    .lock()
                    .unwrap()
                    .insert(cand.url.clone(), inner.clone());
                entries.push(VideoEntry {
                    label: cand.label.clone(),
                    inner,
                });
                continue;
            }
        }

        // Path 2: vision_video manager (full video -> frame grid description)
        if state.video_vision.is_available() {
            let mut desc = state
                .video_vision
                .analyze_video(&cand.url, &cand.filename)
                .await;
            if desc.is_none() {
                if let Some(grid) = state.video_vision.extract_frame_grid(&cand.url).await {
                    desc = state.video_vision.analyze_image_grid(&grid.data_url).await;
                }
            }
            if let Some(description) = desc {
                let inner = CachedVideo {
                    mode: "description",
                    data_url: None,
                    description: Some(description),
                    frame_count: 0,
                };
                state
                    .message_ctx_cache
                    .videos
                    .lock()
                    .unwrap()
                    .insert(cand.url.clone(), inner.clone());
                entries.push(VideoEntry {
                    label: cand.label.clone(),
                    inner,
                });
                continue;
            }
        }

        // Path 3: raw frame grid sent as image part
        if let Some(grid) = state.video_vision.extract_frame_grid(&cand.url).await {
            let inner = CachedVideo {
                mode: "frames",
                data_url: Some(grid.data_url),
                description: None,
                frame_count: grid.frames,
            };
            state
                .message_ctx_cache
                .videos
                .lock()
                .unwrap()
                .insert(cand.url.clone(), inner.clone());
            entries.push(VideoEntry {
                label: cand.label.clone(),
                inner,
            });
        }
    }

    entries
}

pub fn render_image_parts(entries: &[ImageEntry]) -> Vec<Value> {
    let mut parts = Vec::new();
    for e in entries {
        if let Some(ref data_url) = e.data_url {
            parts.push(json!({"type": "text", "text": format!("{}:", e.label)}));
            parts.push(json!({"type": "image_url", "image_url": {"url": data_url}}));
        } else if let Some(ref desc) = e.description {
            parts.push(json!({"type": "text", "text": format!("{}: [isi gambar: {desc}]", e.label)}));
        }
    }
    parts
}

pub fn render_video_parts(entries: &[VideoEntry]) -> Vec<Value> {
    let mut parts = Vec::new();
    for e in entries {
        if e.inner.mode == "direct" {
            if let Some(ref data_url) = e.inner.data_url {
                parts.push(json!({"type": "text", "text": format!("{}:", e.label)}));
                parts.push(json!({"type": "video_url", "video_url": {"url": data_url}}));
            }
        } else if e.inner.mode == "frames" {
            if let Some(ref data_url) = e.inner.data_url {
                parts.push(json!({
                    "type": "text",
                    "text": format!("{} (rangkaian {} frame dari video):", e.label, e.inner.frame_count)
                }));
                parts.push(json!({"type": "image_url", "image_url": {"url": data_url}}));
            }
        } else if let Some(ref desc) = e.inner.description {
            parts.push(json!({"type": "text", "text": format!("{}: [isi video: {desc}]", e.label)}));
        }
    }
    parts
}

const SERIOUS_SIGNALS: &[&str] = &[
    "meninggal", "wafat", "takziah", "duka", "musibah", "kecelakaan", "sakit", "opname",
    "rumah sakit", "rawat inap", "diagnosa", "depresi", "stress", "stres", "panik", "cemas",
    "anxiety", "sedih", "nangis", "curhat", "putus", "cerai", "patah hati", "bangkrut",
    "kehilangan", "phk", "dipecat", "utang", "hutang", "darurat", "urgent", "jangan becanda",
    "bukan bercanda", "serius nih", "kenapa begini", "gagal terus", "nyerah",
];

const HUMOR_SIGNALS: &[&str] = &[
    "wkwk", "wkwkwk", "haha", "hehe", "lol", "anjir", "anjay", "bjir", "kocak", "receh",
    "garing", "meme", "🗿", "💀", "😂", "🤣", "😭",
];

pub fn detect_conversation_tone(texts: &[&str]) -> &'static str {
    let blob = texts
        .iter()
        .filter(|t| !t.trim().is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if blob.is_empty() {
        return "neutral";
    }
    let serious_hits = SERIOUS_SIGNALS.iter().filter(|s| blob.contains(*s)).count();
    let humor_hits = HUMOR_SIGNALS.iter().filter(|s| blob.contains(*s)).count();
    if serious_hits > 0 && serious_hits >= humor_hits {
        "serious"
    } else if humor_hits > 0 {
        "humor"
    } else {
        "neutral"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_detection_and_history_gating() {
        assert_eq!(detect_conversation_tone(&["kakek baru meninggal tadi pagi", "sedih banget"]), "serious");
        assert_eq!(detect_conversation_tone(&["wkwkwk anjir receh banget", "🗿"]), "humor");
        assert_eq!(detect_conversation_tone(&["besok makan apa"]), "neutral");

        let history = vec![
            HistoryEntry {
                role: "user",
                username: "ali".into(),
                content: "gambar pertama".into(),
                image_urls: vec!["https://cdn/1.png".into()],
                video_urls: vec![],
                reply_to: None,
            },
            HistoryEntry {
                role: "user",
                username: "budi".into(),
                content: "gambar kedua".into(),
                image_urls: vec!["https://cdn/2.png".into()],
                video_urls: vec![],
                reply_to: None,
            },
        ];

        // Keyword mode without image reference skips history images
        let none = collect_image_candidates("c", &[], None, None, &[], &history, "halo guys", "keyword", 3, None);
        assert!(none.is_empty());

        // Keyword mode with image reference returns chronological order
        let with_kw = collect_image_candidates("c", &[], None, None, &[], &history, "liat gambar yg tadi", "keyword", 3, None);
        assert_eq!(with_kw.len(), 2);
        assert_eq!(with_kw[0].url, "https://cdn/1.png");
        assert!(with_kw[0].label.contains("#1"));
        assert_eq!(with_kw[1].url, "https://cdn/2.png");
        assert!(with_kw[1].label.contains("#2"));

        // Off mode always skips history
        let off = collect_image_candidates("c", &[], None, None, &[], &history, "liat gambar yg tadi", "off", 3, None);
        assert!(off.is_empty());
    }

    #[test]
    fn auto_chat_includes_unseen_history_images_once_unless_triggered() {
        let history = vec![
            HistoryEntry {
                role: "user",
                username: "andi".into(),
                content: "gambar pertama".into(),
                image_urls: vec!["https://cdn/1.png".into()],
                video_urls: vec![],
                reply_to: None,
            },
            HistoryEntry {
                role: "user",
                username: "budi".into(),
                content: "gambar kedua".into(),
                image_urls: vec!["https://cdn/2.png".into()],
                video_urls: vec![],
                reply_to: None,
            },
        ];

        let empty_seen = HashSet::new();
        let first = collect_image_candidates("c", &[], None, None, &[], &history, "wkwk", "keyword", 3, Some(&empty_seen));
        assert_eq!(first.len(), 2);

        let mut seen_1 = HashSet::new();
        seen_1.insert("https://cdn/1.png".to_string());
        let only_unseen = collect_image_candidates("c", &[], None, None, &[], &history, "wkwk", "keyword", 3, Some(&seen_1));
        assert_eq!(only_unseen.len(), 1);
        assert_eq!(only_unseen[0].url, "https://cdn/2.png");

        let mut seen_all = seen_1;
        seen_all.insert("https://cdn/2.png".to_string());
        let skipped = collect_image_candidates("c", &[], None, None, &[], &history, "wkwk", "keyword", 3, Some(&seen_all));
        assert!(skipped.is_empty());

        let triggered = collect_image_candidates("c", &[], None, None, &[], &history, "liat gambar yg tadi", "keyword", 3, Some(&seen_all));
        assert_eq!(triggered.len(), 2);

        let off = collect_image_candidates("c", &[], None, None, &[], &history, "wkwk", "off", 3, Some(&empty_seen));
        assert!(off.is_empty());
    }

    #[test]
    fn extracts_custom_emojis_and_gif_keyword() {
        let parsed = extract_custom_emojis(
            "mantap <:hebat:1292785452339957790> <a:joget:1398551165872115712> <:hebat:1292785452339957790> biasa aja",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed[0],
            CustomEmojiRef {
                id: "1292785452339957790".into(),
                name: "hebat".into(),
                animated: false,
            }
        );
        assert_eq!(
            parsed[1],
            CustomEmojiRef {
                id: "1398551165872115712".into(),
                name: "joget".into(),
                animated: true,
            }
        );
        assert!(prompt_references_image("liat gif tadi kocak"));
        assert!(prompt_references_image("maksud emoji itu apa"));
    }
}
