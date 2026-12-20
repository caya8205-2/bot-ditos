use std::io::{ErrorKind as IoErrorKind, Read, Result as IoResult, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use librespot::core::session::Session;
use librespot::core::SpotifyUri;
use librespot::playback::audio_backend::{Sink, SinkError, SinkResult};
use librespot::playback::config::{Bitrate, PlayerConfig};
use librespot::playback::convert::Converter;
use librespot::playback::decoder::AudioPacket;
use librespot::playback::mixer::NoOpVolume;
use librespot::playback::player::Player;
use regex::Regex;
use serde::Deserialize;
use songbird::input::{Input, RawAdapter};
use symphonia::core::io::MediaSource;
use tokio::sync::{Mutex, RwLock};

use crate::db::now_ms;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotifyResourceKind {
    Track,
    Playlist,
    Album,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSpotifyUrl {
    pub kind: SpotifyResourceKind,
    pub id: String,
}

pub fn is_spotify_url(query: &str) -> bool {
    query.contains("spotify.com/") || query.starts_with("spotify:")
}

pub fn parse_spotify_url(query: &str) -> Option<ParsedSpotifyUrl> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    static URI_RE: OnceLock<Regex> = OnceLock::new();

    let caps = URL_RE
        .get_or_init(|| Regex::new(r"(?i)spotify\.com/(track|playlist|album)/([a-zA-Z0-9]+)").unwrap())
        .captures(query)
        .or_else(|| {
            URI_RE
                .get_or_init(|| Regex::new(r"(?i)^spotify:(track|playlist|album):([a-zA-Z0-9]+)").unwrap())
                .captures(query)
        })?;
    let kind = match caps[1].to_lowercase().as_str() {
        "track" => SpotifyResourceKind::Track,
        "playlist" => SpotifyResourceKind::Playlist,
        "album" => SpotifyResourceKind::Album,
        _ => return None,
    };
    Some(ParsedSpotifyUrl {
        kind,
        id: caps[2].to_string(),
    })
}

/// Match `spotstream` CLI's cache dir so existing saved credentials work without re-pairing.
pub fn resolve_cache_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("SPOTSTREAM_CACHE_DIR") {
        if !env_dir.trim().is_empty() {
            return PathBuf::from(env_dir.trim());
        }
    }
    if let Some(mut local_dir) = dirs::data_local_dir() {
        local_dir.push("spotstream");
        local_dir.push("cache");
        return local_dir;
    }
    PathBuf::from(".spotstream_cache")
}

struct F32ChannelSink {
    tx: SyncSender<Vec<u8>>,
}

impl Sink for F32ChannelSink {
    fn write(&mut self, packet: AudioPacket, _converter: &mut Converter) -> SinkResult<()> {
        match packet {
            AudioPacket::Samples(samples) => {
                let mut bytes = Vec::with_capacity(samples.len() * 4);
                for s in samples {
                    bytes.extend_from_slice(&(s as f32).to_le_bytes());
                }
                self.tx
                    .send(bytes)
                    .map_err(|e| SinkError::OnWrite(e.to_string()))
            }
            AudioPacket::Raw(raw) => {
                // Convert s16le bytes into interleaved f32le for Songbird's RawAdapter.
                let mut bytes = Vec::with_capacity(raw.len() * 2);
                for pair in raw.chunks_exact(2) {
                    let v = i16::from_le_bytes([pair[0], pair[1]]) as f32 / i16::MAX as f32;
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                self.tx
                    .send(bytes)
                    .map_err(|e| SinkError::OnWrite(e.to_string()))
            }
        }
    }
}

struct ChannelMediaSource {
    rx: std::sync::Mutex<Receiver<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    _player: Arc<Player>,
}

impl Read for ChannelMediaSource {
    fn read(&mut self, out: &mut [u8]) -> IoResult<usize> {
        while self.pos >= self.buf.len() {
            let chunk = self
                .rx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .recv();
            match chunk {
                Ok(chunk) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let avail = &self.buf[self.pos..];
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        self.pos += n;
        Ok(n)
    }
}

impl Seek for ChannelMediaSource {
    fn seek(&mut self, _pos: SeekFrom) -> IoResult<u64> {
        Err(IoErrorKind::Unsupported.into())
    }
}

impl MediaSource for ChannelMediaSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl Drop for ChannelMediaSource {
    fn drop(&mut self) {
        self._player.stop();
    }
}

pub struct SpotifyService {
    pub cache_dir: PathBuf,
    session: Mutex<Option<Session>>,
    auth_cache: RwLock<(i64, Option<bool>)>,
}

impl Default for SpotifyService {
    fn default() -> Self {
        Self::new()
    }
}

impl SpotifyService {
    pub fn new() -> Self {
        Self {
            cache_dir: resolve_cache_dir(),
            session: Mutex::new(None),
            auth_cache: RwLock::new((0, None)),
        }
    }

    pub fn is_ready_sync(&self) -> bool {
        self.cache_dir.join("credentials.json").is_file()
    }

    pub async fn is_ready(&self) -> bool {
        let now = now_ms();
        {
            let guard = self.auth_cache.read().await;
            if let Some(status) = guard.1 {
                if now - guard.0 < 60_000 {
                    return status;
                }
            }
        }
        let ready = self.is_ready_sync();
        *self.auth_cache.write().await = (now, Some(ready));
        ready
    }

    pub async fn invalidate_auth_cache(&self) {
        *self.auth_cache.write().await = (0, None);
        *self.session.lock().await = None;
    }

    pub async fn request_device_pairing(&self) -> anyhow::Result<spotstream::DeviceAuthResponse> {
        spotstream::request_pairing_code().await
    }

    pub async fn poll_device_pairing(
        &self,
        device_code: &str,
        expires_in: u64,
        interval: u64,
    ) -> anyhow::Result<()> {
        tokio::fs::create_dir_all(&self.cache_dir).await?;
        spotstream::poll_and_save(&self.cache_dir, device_code, expires_in, interval).await?;
        self.invalidate_auth_cache().await;
        Ok(())
    }

    pub async fn get_playlist_info(&self, playlist_input: &str) -> anyhow::Result<spotstream::PlaylistInfo> {
        spotstream::fetch_playlist_info(&self.cache_dir, playlist_input).await
    }

    async fn ensure_session(&self) -> anyhow::Result<Session> {
        let mut guard = self.session.lock().await;
        if let Some(ref s) = *guard {
            if !s.is_invalid() {
                return Ok(s.clone());
            }
        }
        let session = spotstream::get_session(&self.cache_dir).await?;
        *guard = Some(session.clone());
        Ok(session)
    }

    /// Create an in-process Songbird audio input streaming 320kbps Spotify PCM directly from librespot.
    pub async fn create_stream_input(&self, track_input: &str, start_ms: u32) -> anyhow::Result<(Input, Arc<Player>)> {
        let track_id = spotstream::parse_track_id(track_input)?;
        let session = self.ensure_session().await?;

        let (tx, rx) = sync_channel::<Vec<u8>>(64);
        let player_config = PlayerConfig {
            bitrate: Bitrate::Bitrate320,
            gapless: false,
            ..Default::default()
        };

        let player = Player::new(player_config, session, Box::new(NoOpVolume), move || {
            Box::new(F32ChannelSink { tx })
        });
        let uri = SpotifyUri::Track { id: track_id };
        player.load(uri, true, start_ms);

        let source = ChannelMediaSource {
            rx: std::sync::Mutex::new(rx),
            buf: Vec::new(),
            pos: 0,
            _player: Arc::clone(&player),
        };
        let raw = RawAdapter::new(source, 44_100, 2);
        Ok((Input::from(raw), player))
    }
}

// ─── Spotify Web API (Client Credentials) ────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiImage {
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiArtist {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiAlbumRef {
    #[serde(default)]
    pub images: Vec<SpotifyApiImage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiTrack {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub artists: Vec<SpotifyApiArtist>,
    #[serde(default)]
    pub duration_ms: u64,
    pub album: Option<SpotifyApiAlbumRef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiPlaylistTrackItem {
    pub track: Option<SpotifyApiTrack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiPlaylistTracks {
    #[serde(default)]
    pub items: Vec<SpotifyApiPlaylistTrackItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiPlaylist {
    pub name: String,
    pub tracks: SpotifyApiPlaylistTracks,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiAlbumTracks {
    #[serde(default)]
    pub items: Vec<SpotifyApiTrack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyApiAlbum {
    pub name: String,
    #[serde(default)]
    pub images: Vec<SpotifyApiImage>,
    pub tracks: SpotifyApiAlbumTracks,
}

pub struct SpotifyWebApi {
    http: reqwest::Client,
    token: RwLock<Option<String>>,
}

impl SpotifyWebApi {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            token: RwLock::new(None),
        }
    }

    pub fn is_configured(&self) -> bool {
        let id = std::env::var("SPOTIFY_CLIENT_ID").unwrap_or_default();
        let secret = std::env::var("SPOTIFY_CLIENT_SECRET").unwrap_or_default();
        !id.is_empty() && !secret.is_empty()
    }

    pub async fn refresh_token(&self) -> anyhow::Result<()> {
        let id = std::env::var("SPOTIFY_CLIENT_ID").unwrap_or_default();
        let secret = std::env::var("SPOTIFY_CLIENT_SECRET").unwrap_or_default();
        if id.is_empty() || secret.is_empty() {
            return Ok(());
        }
        let res = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .basic_auth(id, Some(secret))
            .form(&[("grant_type", "client_credentials")])
            .timeout(Duration::from_secs(15))
            .send()
            .await?;
        if !res.status().is_success() {
            anyhow::bail!("Spotify token refresh HTTP {}", res.status());
        }
        let json: serde_json::Value = res.json().await?;
        let token = json
            .get("access_token")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("access_token tidak ditemukan"))?
            .to_string();
        *self.token.write().await = Some(token);
        println!("[Spotify] Token refreshed");
        Ok(())
    }

    async fn get_token(&self) -> anyhow::Result<String> {
        if let Some(t) = self.token.read().await.clone() {
            return Ok(t);
        }
        self.refresh_token().await?;
        self.token
            .read()
            .await
            .clone()
            .ok_or_else(|| anyhow::anyhow!("SPOTIFY_CLIENT_ID/SECRET belum dikonfigurasi"))
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> anyhow::Result<T> {
        let token = self.get_token().await?;
        let res = self
            .http
            .get(url)
            .bearer_auth(&token)
            .timeout(Duration::from_secs(15))
            .send()
            .await?;
        if res.status().as_u16() == 401 {
            self.refresh_token().await?;
            let retry_token = self.get_token().await?;
            let res2 = self
                .http
                .get(url)
                .bearer_auth(&retry_token)
                .timeout(Duration::from_secs(15))
                .send()
                .await?;
            if !res2.status().is_success() {
                anyhow::bail!("Spotify API HTTP {}", res2.status());
            }
            return Ok(res2.json::<T>().await?);
        }
        if !res.status().is_success() {
            anyhow::bail!("Spotify API HTTP {}", res.status());
        }
        Ok(res.json::<T>().await?)
    }

    pub async fn get_track(&self, id: &str) -> anyhow::Result<SpotifyApiTrack> {
        self.get_json(&format!("https://api.spotify.com/v1/tracks/{id}")).await
    }

    pub async fn get_tracks(&self, ids: &[String]) -> anyhow::Result<Vec<SpotifyApiTrack>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(50) {
            let joined = chunk.join(",");
            #[derive(Deserialize)]
            struct BatchResp {
                tracks: Vec<Option<SpotifyApiTrack>>,
            }
            if let Ok(resp) = self
                .get_json::<BatchResp>(&format!("https://api.spotify.com/v1/tracks?ids={joined}"))
                .await
            {
                out.extend(resp.tracks.into_iter().flatten());
            }
        }
        Ok(out)
    }

    pub async fn get_playlist(&self, id: &str) -> anyhow::Result<SpotifyApiPlaylist> {
        self.get_json(&format!("https://api.spotify.com/v1/playlists/{id}"))
            .await
    }

    pub async fn get_album(&self, id: &str) -> anyhow::Result<SpotifyApiAlbum> {
        self.get_json(&format!("https://api.spotify.com/v1/albums/{id}"))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spotify_urls_and_uris() {
        assert!(is_spotify_url("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=123"));
        assert!(is_spotify_url("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"));
        assert!(!is_spotify_url("https://youtube.com/watch?v=123"));

        let track = parse_spotify_url("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=123").unwrap();
        assert_eq!(track.kind, SpotifyResourceKind::Track);
        assert_eq!(track.id, "4cOdK2wGLETKBW3PvgPWqT");

        let pl = parse_spotify_url("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M").unwrap();
        assert_eq!(pl.kind, SpotifyResourceKind::Playlist);
        assert_eq!(pl.id, "37i9dQZF1DXcBWIGoYBM5M");
    }
}
