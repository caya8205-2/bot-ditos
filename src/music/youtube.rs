use std::sync::{Arc, OnceLock};

use innertube_rs::{FormatFilter, FormatType, Innertube, QualityPreference, SearchResultItem};
use regex::Regex;
use tokio::sync::Mutex;

use crate::db::now_ms;

const URL_EXPIRY_MS: i64 = (5 * 60 + 45) * 60 * 1000;

#[derive(Debug, Clone)]
pub struct TrackCandidate {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration: i64,
    pub thumbnail: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedAudio {
    pub url: String,
    pub expiry: i64,
}

#[derive(Debug, Clone)]
pub struct YoutubePlaylist {
    pub name: String,
    pub tracks: Vec<TrackCandidate>,
}

pub struct YoutubeService {
    client: Mutex<Option<Arc<Innertube>>>,
}

impl Default for YoutubeService {
    fn default() -> Self {
        Self::new()
    }
}

impl YoutubeService {
    pub fn new() -> Self {
        Self {
            client: Mutex::new(None),
        }
    }

    async fn get_client(&self) -> anyhow::Result<Arc<Innertube>> {
        let mut guard = self.client.lock().await;
        if let Some(ref c) = *guard {
            return Ok(Arc::clone(c));
        }
        let yt = Arc::new(Innertube::new().await.map_err(|e| anyhow::anyhow!("innertube-rs init error: {e}"))?);
        *guard = Some(Arc::clone(&yt));
        Ok(yt)
    }

    pub async fn search_tracks(&self, query: &str, limit: usize) -> Vec<TrackCandidate> {
        let Ok(yt) = self.get_client().await else {
            eprintln!("[youtubeResolver:search] init failed for \"{query}\"");
            return Vec::new();
        };
        let results = match yt.search(query, None).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[youtubeResolver:search] failed for \"{query}\": {e}");
                return Vec::new();
            }
        };
        let mut tracks = Vec::new();
        for item in results.items {
            if tracks.len() >= limit {
                break;
            }
            if let SearchResultItem::Video(v) = item {
                if !is_youtube_video_id(&v.video_id) {
                    continue;
                }
                let thumb = v
                    .thumbnails
                    .iter()
                    .max_by_key(|t| t.width)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                tracks.push(TrackCandidate {
                    id: v.video_id,
                    title: v.title,
                    artist: if v.author.is_empty() {
                        "Unknown".into()
                    } else {
                        v.author
                    },
                    duration: v.duration.as_deref().map(parse_duration_str).unwrap_or(0),
                    thumbnail: thumb,
                });
            }
        }
        println!("[youtubeResolver:search] \"{query}\" -> {} results", tracks.len());
        tracks
    }

    pub async fn get_youtube_track(&self, url_or_id: &str) -> anyhow::Result<TrackCandidate> {
        let video_id = extract_video_id(url_or_id);
        let yt = self.get_client().await?;
        let resp = yt
            .get_video_info(&video_id)
            .await
            .map_err(|e| anyhow::anyhow!("innertube-rs info error: {e}"))?;
        let details = resp
            .video_details
            .ok_or_else(|| anyhow::anyhow!("Video details kosong untuk {video_id}"))?;
        let thumb = details
            .thumbnail
            .and_then(|c| c.thumbnails.into_iter().max_by_key(|t| t.width))
            .map(|t| t.url)
            .unwrap_or_default();
        Ok(TrackCandidate {
            id: details.video_id,
            title: details.title,
            artist: if details.author.is_empty() {
                "Unknown".into()
            } else {
                details.author
            },
            duration: details.length_seconds.parse::<i64>().unwrap_or(0),
            thumbnail: thumb,
        })
    }

    pub async fn get_youtube_playlist_tracks(&self, url: &str, limit: usize) -> anyhow::Result<YoutubePlaylist> {
        let playlist_id = extract_playlist_id(url);
        let yt = self.get_client().await?;
        let pl = yt
            .get_playlist(&playlist_id)
            .await
            .map_err(|e| anyhow::anyhow!("innertube-rs playlist error: {e}"))?;
        let default_author = pl.author.unwrap_or_else(|| "Unknown".into());
        let mut tracks = Vec::new();
        for v in pl.videos {
            if tracks.len() >= limit {
                break;
            }
            if !is_youtube_video_id(&v.id) {
                continue;
            }
            let duration = v
                .duration_ms
                .map(|ms| (ms / 1000) as i64)
                .or_else(|| v.duration.as_deref().map(parse_duration_str))
                .unwrap_or(0);
            tracks.push(TrackCandidate {
                id: v.id,
                title: v.title,
                artist: if v.author.is_empty() {
                    default_author.clone()
                } else {
                    v.author
                },
                duration,
                thumbnail: v.thumbnail.unwrap_or_default(),
            });
        }
        Ok(YoutubePlaylist {
            name: if pl.title.is_empty() {
                "YouTube Playlist".into()
            } else {
                pl.title
            },
            tracks,
        })
    }

    pub async fn resolve_audio_url(&self, video_id: &str) -> anyhow::Result<ResolvedAudio> {
        let yt = self.get_client().await?;
        let filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: None,
        };
        let url = yt
            .get_stream_url(video_id, &filter)
            .await
            .map_err(|e| anyhow::anyhow!("innertube-rs stream error for {video_id}: {e}"))?;
        Ok(ResolvedAudio {
            url,
            expiry: now_ms() + URL_EXPIRY_MS,
        })
    }
}

pub fn extract_video_id(input: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(input) {
        if parsed.host_str().is_some_and(|h| h.contains("youtu.be")) {
            if let Some(seg) = parsed.path().trim_start_matches('/').split('/').next() {
                if !seg.is_empty() {
                    return seg.to_string();
                }
            }
        }
        if parsed.path().starts_with("/shorts/") {
            if let Some(seg) = parsed.path().split('/').nth(2) {
                if !seg.is_empty() {
                    return seg.to_string();
                }
            }
        }
        for (k, v) in parsed.query_pairs() {
            if k == "v" && !v.is_empty() {
                return v.into_owned();
            }
        }
    }
    input.to_string()
}

pub fn extract_playlist_id(input: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(input) {
        for (k, v) in parsed.query_pairs() {
            if k == "list" && !v.is_empty() {
                return v.into_owned();
            }
        }
    }
    input.to_string()
}

pub fn is_youtube_video_id(id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9_-]{11}$").unwrap())
        .is_match(id)
}

fn parse_duration_str(s: &str) -> i64 {
    let parts: Vec<i64> = s
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<i64>().ok())
        .collect();
    match parts.as_slice() {
        [secs] => *secs,
        [mins, secs] => mins * 60 + secs,
        [hours, mins, secs] => hours * 3600 + mins * 60 + secs,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_youtube_ids_and_durations() {
        assert_eq!(extract_video_id("https://www.youtube.com/watch?v=fhzKLBZJC3w&t=10"), "fhzKLBZJC3w");
        assert_eq!(extract_video_id("https://youtu.be/fhzKLBZJC3w?si=abc"), "fhzKLBZJC3w");
        assert_eq!(extract_video_id("https://youtube.com/shorts/fhzKLBZJC3w"), "fhzKLBZJC3w");
        assert_eq!(extract_playlist_id("https://www.youtube.com/playlist?list=PL12345"), "PL12345");
        assert!(is_youtube_video_id("fhzKLBZJC3w"));
        assert!(!is_youtube_video_id("too_short"));
        assert_eq!(parse_duration_str("3:45"), 225);
        assert_eq!(parse_duration_str("1:02:03"), 3723);
    }
}
