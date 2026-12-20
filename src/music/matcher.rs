use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;

use crate::db::{Db, SpotifyYoutubeMatch};
use crate::music::youtube::{TrackCandidate, YoutubeService};

const POSITIVE_TITLE_KEYWORDS: &[&str] = &[
    "official", "official mv", "official audio", "official video", "official music video",
    "official lyric video", "music video", "lyric video", "mv", "original",
];

const POSITIVE_CHANNEL_KEYWORDS: &[&str] = &["official", "vevo", "topic"];

const NEGATIVE_KEYWORDS: &[&str] = &[
    "reaction", "reacts", "react", "first time hearing", "first time", "watching", "review",
    "breakdown", "analysis", "commentary", "trailer", "movie", "film", "scene", "clip", "clips",
    "shorts", "cover", "covered", "covers", "covering", "covered by", "ai cover", "piano cover",
    "piano version", "piano arrangement", "piano instrumental", "piano solo", "instrumental cover",
    "guitar cover", "guitar instrumental", "drum cover", "drums cover", "drum cam",
    "drum playthrough", "drum performance", "violin cover", "orchestra cover", "orchestral cover",
    "acoustic", "acoustic cover", "acoustic version", "acoustic arrangement", "backing track",
    "backtrack", "minus one", "off vocal", "no vocal", "no vocals", "sheet music", "synthesia",
    "parody", "meme", "karaoke", "カラオケ", "instrumental", "sped up", "slowed", "nightcore",
    "tutorial", "performance", "8d",
];

const INSTRUMENTAL_COVER_KEYWORDS: &[&str] = &[
    "piano cover", "piano version", "piano arrangement", "piano instrumental", "piano solo",
    "instrumental cover", "guitar cover", "guitar instrumental", "drum cover", "drums cover",
    "drum cam", "drum playthrough", "drum performance", "violin cover", "orchestra cover",
    "orchestral cover", "acoustic", "acoustic cover", "acoustic version", "acoustic arrangement",
    "backing track", "backtrack", "minus one", "off vocal", "no vocal", "no vocals", "sheet music",
    "synthesia",
];

const FAN_UPLOAD_KEYWORDS: &[&str] = &[
    "lyrics", "rom", "eng sub", "sub indo", "translation", "translated", "中文", "翻譯", "字幕",
    "sings", "singing", "sung by", "covered by",
];

const LIVE_VERSION_KEYWORDS: &[&str] = &[
    "live", "live version", "live performance", "concert", "stage", "showcase", "tour",
];

const ALTERNATE_VERSION_KEYWORDS: &[&str] = &[
    "tv version", "tv ver", "tv size", "television version", "short version", "anime version",
    "opening version", "ending version", "op version", "ed version",
];

#[derive(Debug, Clone)]
pub struct SpotifyTrackQuery {
    pub spotify_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub duration: i64,
}

#[derive(Debug, Clone)]
pub struct ScoredCandidate {
    pub track: TrackCandidate,
    pub score: i64,
    pub reasons: Vec<String>,
}

fn normalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.to_lowercase().chars() {
        if ch.is_alphanumeric() || ch.is_whitespace() {
            out.push(ch);
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn words(value: &str) -> Vec<String> {
    normalize(value)
        .split_whitespace()
        .filter(|w| w.chars().count() > 1)
        .map(String::from)
        .collect()
}

fn has_keyword(text: &str, keyword: &str) -> bool {
    if keyword.chars().count() <= 3 || !keyword.contains(' ') {
        text.split_whitespace().any(|w| w == keyword)
    } else {
        text.contains(keyword)
    }
}

fn keyword_allowed(keyword: &str, spotify_title: &str) -> bool {
    has_keyword(&normalize(spotify_title), keyword)
}

fn split_artist_names(value: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i),|&|\band\b|\bfeat\b|\bfeaturing\b|\sx\s").unwrap())
        .split(value)
        .map(normalize)
        .filter(|p| p.chars().count() > 1)
        .collect()
}

fn has_date_like_title(value: &str) -> bool {
    static RE1: OnceLock<Regex> = OnceLock::new();
    static RE2: OnceLock<Regex> = OnceLock::new();
    static RE3: OnceLock<Regex> = OnceLock::new();
    let r1 = RE1.get_or_init(|| Regex::new(r"\b(?:19|20)\d{2}[./-]\d{1,2}(?:[./-]\d{1,2})?\b").unwrap());
    let r2 = RE2.get_or_init(|| Regex::new(r"\b\d{1,2}[./-]\d{1,2}[./-](?:19|20)\d{2}\b").unwrap());
    let r3 = RE3.get_or_init(|| Regex::new(r"(?:19|20)\d{2}年\d{1,2}月(?:\d{1,2}日)?").unwrap());
    r1.is_match(value) || r2.is_match(value) || r3.is_match(value)
}

fn has_live_visual_signal(value: &str) -> bool {
    let l = value.to_lowercase();
    l.contains("live映像") || l.contains("ライブ映像") || l.contains("ライブ") || l.contains("公演")
}

pub fn score_candidate(spotify: &SpotifyTrackQuery, candidate: &TrackCandidate) -> ScoredCandidate {
    let sp_title = normalize(&spotify.title);
    let cand_title = normalize(&candidate.title);
    let cand_artist = normalize(&candidate.artist);
    let sp_compact = sp_title.replace(' ', "");
    let cand_compact = cand_title.replace(' ', "");
    let combined = format!("{cand_title} {cand_artist}");
    let mut reasons = Vec::new();
    let mut score: i64 = 0;
    let mut has_artist_match = false;

    let title_words = words(&spotify.title);
    let matched = title_words.iter().filter(|w| cand_title.contains(w.as_str())).count();
    if matched > 0 {
        score += matched as i64 * 10;
    }
    if !title_words.is_empty() && ((matched as f64 / title_words.len() as f64) >= 0.67 || matched >= 3) {
        reasons.push(format!("title-word-match:{matched}/{}", title_words.len()));
    }

    for artist in split_artist_names(&spotify.artist) {
        if cand_artist.contains(&artist) {
            has_artist_match = true;
            score += 90;
            reasons.push("artist-channel-match".into());
        } else if !artist.is_empty() && combined.contains(&artist) {
            score += 45;
            reasons.push("artist-match".into());
        }
    }

    if !sp_title.is_empty() && cand_title.contains(&sp_title) {
        score += 60;
        reasons.push("title-phrase".into());
    }
    if sp_compact.chars().count() >= 2 && sp_compact != sp_title && cand_compact.contains(&sp_compact) {
        score += 60;
        reasons.push("title-compact".into());
    }

    for kw in POSITIVE_TITLE_KEYWORDS {
        if has_keyword(&cand_title, kw) {
            score += if kw.starts_with("official") {
                110
            } else if *kw == "mv" || *kw == "music video" {
                60
            } else if *kw == "original" {
                45
            } else {
                30
            };
            reasons.push(format!("positive-title:{kw}"));
        }
    }

    for kw in POSITIVE_CHANNEL_KEYWORDS {
        if has_keyword(&cand_artist, kw) {
            score += if *kw == "official" { 80 } else { 55 };
            reasons.push(format!("positive-channel:{kw}"));
        }
    }

    for kw in NEGATIVE_KEYWORDS {
        if has_keyword(&combined, kw) && !keyword_allowed(kw, &spotify.title) {
            if (*kw == "film" || *kw == "movie") && has_artist_match {
                reasons.push(format!("ignored-negative:{kw}"));
                continue;
            }
            let penalty = if INSTRUMENTAL_COVER_KEYWORDS.contains(kw) {
                240
            } else if kw.contains("react") {
                250
            } else {
                120
            };
            score -= penalty;
            reasons.push(format!("negative:{kw}"));
        }
    }

    let has_official = has_keyword(&cand_title, "official")
        || has_keyword(&cand_artist, "official")
        || has_keyword(&cand_artist, "topic")
        || has_keyword(&cand_artist, "vevo");
    for kw in FAN_UPLOAD_KEYWORDS {
        if has_keyword(&combined, kw) && !has_official {
            score -= if kw.contains("sing") { 120 } else { 65 };
            reasons.push(format!("fan-upload:{kw}"));
        }
    }

    for kw in LIVE_VERSION_KEYWORDS {
        if has_keyword(&combined, kw) && !keyword_allowed(kw, &spotify.title) {
            score -= if *kw == "tour" { 260 } else { 180 };
            reasons.push(format!("live-version:{kw}"));
        }
    }

    for kw in ALTERNATE_VERSION_KEYWORDS {
        if has_keyword(&combined, kw) && !keyword_allowed(kw, &spotify.title) {
            score -= 220;
            reasons.push(format!("alternate-version:{kw}"));
        }
    }

    if !has_date_like_title(&spotify.title) && has_date_like_title(&candidate.title) {
        score -= 170;
        reasons.push("date-in-title".into());
    }
    if has_live_visual_signal(&candidate.title) && !has_live_visual_signal(&spotify.title) {
        score -= 210;
        reasons.push("live-visual".into());
    }

    if spotify.duration > 0 && candidate.duration > 0 {
        let diff = (candidate.duration - spotify.duration).abs();
        if diff <= 5 {
            score += 90;
            reasons.push("duration-close".into());
        } else if diff <= 15 {
            score += 50;
            reasons.push("duration-near".into());
        } else if diff >= 45 {
            score -= if diff >= 90 { 110 } else { 70 };
            reasons.push("duration-far".into());
        }
    }

    ScoredCandidate {
        track: candidate.clone(),
        score,
        reasons,
    }
}

fn has_artist_channel_match(c: &ScoredCandidate) -> bool {
    c.reasons.iter().any(|r| r == "artist-channel-match")
}

fn has_title_evidence(c: &ScoredCandidate) -> bool {
    c.reasons.iter().any(|r| {
        r == "title-phrase" || r == "title-compact" || r.starts_with("title-word-match:")
    })
}

pub fn is_acceptable_candidate(c: &ScoredCandidate) -> bool {
    c.score >= 100 && has_title_evidence(c)
}

fn strip_punctuation(value: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[!?.…]+").unwrap())
        .replace_all(value, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_suffix(value: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*[-–~|]\s*[^-–~|]+$").unwrap())
        .replace(value, "")
        .trim()
        .to_string()
}

pub async fn match_spotify_track_to_youtube(
    db: &Db,
    yt: &YoutubeService,
    sem: &tokio::sync::Semaphore,
    spotify: &SpotifyTrackQuery,
) -> Option<SpotifyYoutubeMatch> {
    if let Some(ref sp_id) = spotify.spotify_id {
        if let Some(cached) = db.get_match(sp_id) {
            let rescored = score_candidate(
                spotify,
                &TrackCandidate {
                    id: cached.youtube_id.clone(),
                    title: cached.youtube_title.clone().unwrap_or_default(),
                    artist: cached.youtube_artist.clone().unwrap_or_default(),
                    duration: 0,
                    thumbnail: String::new(),
                },
            );
            if cached.score >= 100 && is_acceptable_candidate(&rescored) {
                return Some(cached);
            }
            db.delete_match(sp_id);
        }
    }

    let title_only = strip_punctuation(&spotify.title);
    let artist_only = strip_punctuation(&spotify.artist);
    let canonical = strip_punctuation(&format!("{} - {}", spotify.title, spotify.artist));
    let ascii_title: String = title_only.chars().filter(|c| c.is_ascii()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let ascii_artist: String = artist_only.chars().filter(|c| c.is_ascii()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let ascii_title_only = strip_suffix(&ascii_title);

    let mut seen = HashSet::new();
    let queries: Vec<String> = [
        canonical,
        title_only,
        format!("{ascii_title} {artist_only}"),
        format!("{ascii_title} {ascii_artist}"),
        ascii_title,
        ascii_title_only.clone(),
        format!("{ascii_title_only} {artist_only}"),
        format!("{ascii_title_only} {ascii_artist}"),
        artist_only,
        ascii_artist,
    ]
    .into_iter()
    .map(|q| q.trim().to_string())
    .filter(|q| !q.is_empty() && seen.insert(q.clone()))
    .collect();

    let _permit = sem.acquire().await.ok()?;
    for query in queries {
        let candidates = yt.search_tracks(&query, 12).await;
        let mut ranked: Vec<ScoredCandidate> = candidates
            .iter()
            .map(|c| score_candidate(spotify, c))
            .collect();
        ranked.sort_by(|a, b| {
            has_artist_channel_match(b)
                .cmp(&has_artist_channel_match(a))
                .then_with(|| b.score.cmp(&a.score))
        });
        if let Some(best) = ranked.into_iter().next() {
            if is_acceptable_candidate(&best) {
                let entry = SpotifyYoutubeMatch {
                    spotify_id: spotify.spotify_id.clone().unwrap_or_default(),
                    youtube_id: best.track.id,
                    youtube_title: Some(best.track.title),
                    youtube_artist: Some(best.track.artist),
                    score: best.score,
                };
                if !entry.spotify_id.is_empty() {
                    db.upsert_match(&entry);
                }
                return Some(entry);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_official_above_cover_and_reaction() {
        let sp = SpotifyTrackQuery {
            spotify_id: Some("sp1".into()),
            title: "SPECIALZ".into(),
            artist: "King Gnu".into(),
            duration: 238,
        };
        let official = TrackCandidate {
            id: "fhzKLBZJC3w".into(),
            title: "King Gnu - SPECIALZ (Official Music Video)".into(),
            artist: "King Gnu official YouTube Channel".into(),
            duration: 239,
            thumbnail: String::new(),
        };
        let cover = TrackCandidate {
            id: "cov12345678".into(),
            title: "SPECIALZ Piano Cover".into(),
            artist: "Random Pianist".into(),
            duration: 238,
            thumbnail: String::new(),
        };
        let reaction = TrackCandidate {
            id: "rct12345678".into(),
            title: "REACTION to King Gnu SPECIALZ!".into(),
            artist: "Reactor Guy".into(),
            duration: 600,
            thumbnail: String::new(),
        };

        let s_off = score_candidate(&sp, &official);
        let s_cov = score_candidate(&sp, &cover);
        let s_rct = score_candidate(&sp, &reaction);
        assert!(is_acceptable_candidate(&s_off));
        assert!(s_off.score > s_cov.score);
        assert!(!is_acceptable_candidate(&s_cov));
        assert!(!is_acceptable_candidate(&s_rct));
    }

    #[test]
    fn compact_cjk_match_and_tv_size_penalty() {
        let sp = SpotifyTrackQuery {
            spotify_id: None,
            title: "青のすみか".into(),
            artist: "キタニタツヤ".into(),
            duration: 197,
        };
        let full = TrackCandidate {
            id: "aaaaaaaaaaa".into(),
            title: "キタニタツヤ - 青のすみか Official MV".into(),
            artist: "キタニタツヤ official".into(),
            duration: 197,
            thumbnail: String::new(),
        };
        let tv = TrackCandidate {
            id: "bbbbbbbbbbb".into(),
            title: "青のすみか TV Size".into(),
            artist: "Anime Clips".into(),
            duration: 90,
            thumbnail: String::new(),
        };
        assert!(score_candidate(&sp, &full).score > score_candidate(&sp, &tv).score);
        assert!(!is_acceptable_candidate(&score_candidate(&sp, &tv)));
    }
}
