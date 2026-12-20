use std::collections::VecDeque;
use std::io::{ErrorKind as IoErrorKind, Read, Result as IoResult, Seek, SeekFrom};
use std::path::Path;
use std::process::Stdio;
use tokio::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use serenity::all::{ChannelId, Context, CreateMessage, GuildId, Http};
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::{AudioStream, File as SongbirdFile, Input, LiveInput};
use songbird::tracks::TrackHandle;
use symphonia::core::io::MediaSource;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio::task::AbortHandle;

use crate::config::find_soundboard_clip;
use crate::llm::video_vision::ffmpeg_bin;
use crate::music::audio_cache::{
    commit_audio_cache, discard_temp_audio_cache, get_audio_file_path, get_temp_audio_file_path,
    has_audio_cache,
};
use crate::music::matcher::{match_spotify_track_to_youtube, SpotifyTrackQuery};
use crate::music::ui::{generate_music_embed, get_music_buttons};
use crate::state::AppState;

pub const PREBUFFER_BYTES: usize = 96 * 1024;
pub const PREBUFFER_TIMEOUT_MS: u64 = 5_000;

const YT_IOS_UA: &str =
    "com.google.ios.youtube/19.45.4 (iPhone16,2; U; CPU iOS 18_1_0 like Mac OS X; US)";

#[derive(Debug, Clone)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub duration: i64,
    pub video_id: Option<String>,
    pub spotify_id: Option<String>,
    pub source: &'static str, // "youtube" | "spotify" | "lazy"
    pub url: Option<String>,
    pub stream_url: Option<String>,
    pub thumbnail: Option<String>,
    pub requested_by: String,
}

impl Song {
    pub fn is_spotify_direct(&self) -> bool {
        self.source == "spotify" || (self.spotify_id.is_some() && self.video_id.is_none())
    }
}

pub struct GuildQueue {
    pub voice_channel_id: ChannelId,
    pub text_channel_id: ChannelId,
    pub songs: VecDeque<Song>,
    pub now_playing: Option<Song>,
    pub previous_history: Vec<Song>,
    pub volume: f32,
    pub paused: bool,
    pub stop_on_idle: bool,
    pub is_seeking: bool,
    pub is_previous_action: bool,
    pub playback_start: Option<Instant>,
    pub seek_offset_secs: f64,
    pub playback_gen: u64,
    pub current_track: Option<TrackHandle>,
    pub current_producer: Option<AbortHandle>,
    pub current_cache_vid: Option<String>,
}

impl GuildQueue {
    pub fn new(voice_channel_id: ChannelId, text_channel_id: ChannelId) -> Self {
        Self {
            voice_channel_id,
            text_channel_id,
            songs: VecDeque::new(),
            now_playing: None,
            previous_history: Vec::new(),
            volume: 1.0,
            paused: false,
            stop_on_idle: false,
            is_seeking: false,
            is_previous_action: false,
            playback_start: None,
            seek_offset_secs: 0.0,
            playback_gen: 0,
            current_track: None,
            current_producer: None,
            current_cache_vid: None,
        }
    }

    pub fn elapsed_seconds(&self) -> f64 {
        let running = self
            .playback_start
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        (self.seek_offset_secs + running).max(0.0)
    }

    pub fn abort_producer(&mut self) {
        if let Some(h) = self.current_producer.take() {
            h.abort();
        }
    }
}

struct SyncChannelSource {
    rx: std::sync::Mutex<Receiver<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    _abort_on_drop: Option<AbortHandle>,
}

impl Read for SyncChannelSource {
    fn read(&mut self, out: &mut [u8]) -> IoResult<usize> {
        while self.pos >= self.buf.len() {
            let chunk = self
                .rx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .blocking_recv();
            match chunk {
                Some(chunk) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    self.buf = chunk;
                    self.pos = 0;
                }
                None => return Ok(0),
            }
        }
        let avail = &self.buf[self.pos..];
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        self.pos += n;
        Ok(n)
    }
}

impl Seek for SyncChannelSource {
    fn seek(&mut self, _pos: SeekFrom) -> IoResult<u64> {
        Err(IoErrorKind::Unsupported.into())
    }
}

impl MediaSource for SyncChannelSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl Drop for SyncChannelSource {
    fn drop(&mut self) {
        if let Some(h) = self._abort_on_drop.take() {
            h.abort();
        }
    }
}

struct TrackEndHandler {
    ctx: Context,
    state: Arc<AppState>,
    guild_id: GuildId,
    gen: u64,
}

#[serenity::async_trait]
impl VoiceEventHandler for TrackEndHandler {
    async fn act(&self, event_ctx: &EventContext<'_>) -> Option<Event> {
        let is_err = matches!(event_ctx, EventContext::Track(tracks) if tracks.iter().any(|(s, _)| matches!(s.playing, songbird::tracks::PlayMode::Errored(_))));
        let (should_advance, cache_to_commit, cache_to_discard) = {
            let q_arc = self
                .state
                .music
                .queues
                .get(&self.guild_id)
                .map(|q| Arc::clone(&*q))?;
            let mut q = q_arc.lock().await;
            if q.playback_gen != self.gen {
                return None;
            }
            if q.is_seeking {
                q.is_seeking = false;
                return None;
            }
            if q.is_previous_action {
                q.is_previous_action = false;
                let discard = q.current_cache_vid.take();
                (true, None, discard)
            } else if q.stop_on_idle {
                let discard = q.current_cache_vid.take();
                q.stop_on_idle = false;
                (false, None, discard)
            } else {
                let finished_vid = q.current_cache_vid.take();
                if let Some(np) = q.now_playing.clone() {
                    q.previous_history.push(np);
                }
                q.songs.pop_front();
                if is_err {
                    (true, None, finished_vid)
                } else {
                    (true, finished_vid, None)
                }
            }
        };

        if let Some(vid) = cache_to_commit {
            let _ = tokio::task::spawn_blocking(move || commit_audio_cache(&vid)).await;
        }
        if let Some(vid) = cache_to_discard {
            discard_temp_audio_cache(&vid);
        }
        if should_advance {
            let ctx = self.ctx.clone();
            let state = Arc::clone(&self.state);
            let gid = self.guild_id;
            tokio::spawn(async move {
                play_next(&ctx, &state, gid).await;
            });
        }
        None
    }
}

pub async fn get_or_create_queue(
    ctx: &Context,
    state: &AppState,
    guild_id: GuildId,
    voice_channel_id: ChannelId,
    text_channel_id: ChannelId,
) -> anyhow::Result<Arc<Mutex<GuildQueue>>> {
    let manager = songbird::get(ctx)
        .await
        .ok_or_else(|| anyhow::anyhow!("Songbird voice manager belum terdaftar"))?;
    let call_lock = manager.join(guild_id, voice_channel_id).await?;
    {
        let mut call = call_lock.lock().await;
        let _ = call.deafen(false).await;
    }

    if let Some(existing) = state.music.queues.get(&guild_id) {
        return Ok(Arc::clone(&*existing));
    }
    let q = Arc::new(Mutex::new(GuildQueue::new(voice_channel_id, text_channel_id)));
    state.music.queues.insert(guild_id, Arc::clone(&q));
    Ok(q)
}

pub async fn get_stream_url(state: &AppState, song: &Song) -> anyhow::Result<String> {
    let video_id = song
        .video_id
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("Song tidak memiliki video_id"))?;

    if let Some(hit) = state.music.prefetch.get_prefetched(video_id) {
        println!("[Music] Prefetch hit -> instant start: {}", song.title);
        state.music.prefetch.consume(video_id);
        return Ok(hit.audio_url);
    }

    if let Some(cached) = state.music.db.get_song_by_id(video_id) {
        if cached.is_url_fresh() {
            if let Some(url) = cached.audio_url {
                println!("[Music] Cache hit: {}", song.title);
                return Ok(url);
            }
        }
    }

    println!("[Music] Resolving stream: {}", song.title);
    let audio = state.music.youtube.resolve_audio_url(video_id).await?;
    if state.music.db.get_song_by_id(video_id).is_some() {
        state.music.db.refresh_song_url(video_id, &audio.url);
    } else {
        let song_url = song
            .url
            .clone()
            .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={video_id}"));
        state.music.db.upsert_song(
            &song_url,
            video_id,
            &song.title,
            &song.artist,
            song.duration,
            song.thumbnail.as_deref().unwrap_or(""),
            &audio.url,
            song.spotify_id.as_deref(),
        );
    }
    Ok(audio.url)
}

async fn resolve_lazy_song(state: &AppState, song: &mut Song) -> bool {
    if song.video_id.is_some() {
        return true;
    }
    if let Some(sp_id) = song.spotify_id.clone() {
        if state.music.spotify.is_ready().await {
            song.source = "spotify";
            return true;
        }
        let query = SpotifyTrackQuery {
            spotify_id: Some(sp_id),
            title: song.title.split(" - ").next().unwrap_or(&song.title).to_string(),
            artist: song.artist.clone(),
            duration: song.duration,
        };
        if let Some(matched) = match_spotify_track_to_youtube(
            &state.music.db,
            &state.music.youtube,
            &state.music.matcher_sem,
            &query,
        )
        .await
        {
            song.video_id = Some(matched.youtube_id.clone());
            song.url = Some(format!("https://www.youtube.com/watch?v={}", matched.youtube_id));
            if let Some(t) = matched.youtube_title {
                song.title = t;
            }
            if let Some(a) = matched.youtube_artist {
                song.artist = a;
            }
            song.source = "youtube";
            return true;
        }
    }

    if let Some(cached) = state.music.db.get_song_by_query(&song.title) {
        song.video_id = Some(cached.video_id.clone());
        if let Some(t) = cached.title {
            song.title = t;
        }
        if let Some(a) = cached.artist {
            song.artist = a;
        }
        song.source = "youtube";
        return true;
    }

    let results = state.music.youtube.search_tracks(&song.title, 5).await;
    if let Some(best) = results.into_iter().next() {
        song.video_id = Some(best.id.clone());
        song.url = Some(format!("https://www.youtube.com/watch?v={}", best.id));
        song.title = best.title;
        song.artist = best.artist;
        song.duration = best.duration;
        song.source = "youtube";
        return true;
    }
    false
}

pub fn play_next<'a>(
    ctx: &'a Context,
    state: &'a Arc<AppState>,
    guild_id: GuildId,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        let Some(q_arc) = state.music.queues.get(&guild_id).map(|q| Arc::clone(&*q)) else {
            return;
        };

        let (mut song, text_channel_id, volume) = {
            let mut q = q_arc.lock().await;
            q.abort_producer();
            let Some(s) = q.songs.front().cloned() else {
                if q.stop_on_idle {
                    q.stop_on_idle = false;
                    q.now_playing = None;
                    return;
                }
                q.now_playing = None;
                drop(q);
                if let Some(manager) = songbird::get(ctx).await {
                    let _ = manager.remove(guild_id).await;
                }
                state.music.queues.remove(&guild_id);
                return;
            };
            (s, q.text_channel_id, q.volume)
        };

        if song.source != "spotify" && song.video_id.is_none() {
            if !resolve_lazy_song(state, &mut song).await {
                let _ = text_channel_id
                    .say(
                        &ctx.http,
                        format!("⚠️ Gagal memutar **{}**, gak nemu di YouTube. Skip.", song.title),
                    )
                    .await;
                {
                    let mut q = q_arc.lock().await;
                    q.songs.pop_front();
                }
                return play_next(ctx, state, guild_id).await;
            }
            let mut q = q_arc.lock().await;
            if let Some(front) = q.songs.front_mut() {
                *front = song.clone();
            }
        }

        let input_res = build_song_input(state, &mut song, 0.0, true).await;
        let (input, producer_abort, cache_vid) = match input_res {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[Music] play_next error for {}: {e}", song.title);
                if let Some(ref vid) = song.video_id {
                    state.music.db.invalidate_song_url(vid);
                    discard_temp_audio_cache(vid);
                }
                {
                    let mut q = q_arc.lock().await;
                    q.songs.pop_front();
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                return play_next(ctx, state, guild_id).await;
            }
        };

        let Some(manager) = songbird::get(ctx).await else {
            return;
        };
        let Some(call_lock) = manager.get(guild_id) else {
            return;
        };

        let (gen, embed, buttons, upcoming_ids) = {
            let mut q = q_arc.lock().await;
            q.playback_gen += 1;
            let gen = q.playback_gen;
            q.now_playing = Some(song.clone());
            q.paused = false;
            q.is_seeking = false;
            q.seek_offset_secs = 0.0;
            q.playback_start = Some(Instant::now());
            q.current_producer = producer_abort;
            q.current_cache_vid = cache_vid;
            if let Some(front) = q.songs.front_mut() {
                front.stream_url = song.stream_url.clone();
            }
            let upcoming: Vec<String> = q
                .songs
                .iter()
                .skip(1)
                .take(3)
                .filter_map(|s| s.video_id.clone())
                .collect();
            (gen, generate_music_embed(&q), get_music_buttons(false), upcoming)
        };

        let track_handle = {
            let mut call = call_lock.lock().await;
            call.play_only_input(input)
        };
        let _ = track_handle.set_volume(volume);
        let _ = track_handle.add_event(
            Event::Track(TrackEvent::End),
            TrackEndHandler {
                ctx: ctx.clone(),
                state: Arc::clone(state),
                guild_id,
                gen,
            },
        );
        let _ = track_handle.add_event(
            Event::Track(TrackEvent::Error),
            TrackEndHandler {
                ctx: ctx.clone(),
                state: Arc::clone(state),
                guild_id,
                gen,
            },
        );

        {
            let mut q = q_arc.lock().await;
            q.current_track = Some(track_handle);
        }

        if let Some(ref vid) = song.video_id {
            state.music.db.record_play(vid);
        }

        let _ = text_channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new().embed(embed).components(buttons),
            )
            .await;

        if !upcoming_ids.is_empty() {
            state.music.prefetch.schedule(upcoming_ids);
        }
    })
}

async fn build_song_input(
    state: &AppState,
    song: &mut Song,
    seek_secs: f64,
    allow_cache_write: bool,
) -> anyhow::Result<(Input, Option<AbortHandle>, Option<String>)> {
    if song.is_spotify_direct() {
        let sp_id = song
            .spotify_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("spotify_id kosong"))?;
        let start_ms = (seek_secs.max(0.0) * 1000.0) as u32;
        println!("[Music] Direct Spotify streaming (in-process librespot): {} ({sp_id}) @{start_ms}ms", song.title);
        let (input, _player) = state.music.spotify.create_stream_input(sp_id, start_ms).await?;
        return Ok((input, None, None));
    }

    let video_id = song
        .video_id
        .clone()
        .ok_or_else(|| anyhow::anyhow!("video_id kosong"))?;

    if has_audio_cache(&video_id) {
        println!("[Music] Local Audio Cache HIT: {}", song.title);
        let path = get_audio_file_path(&video_id);
        return Ok((Input::from(SongbirdFile::new(path)), None, None));
    }

    let stream_url = match song.stream_url.clone() {
        Some(u) => u,
        None => {
            let u = get_stream_url(state, song).await?;
            song.stream_url = Some(u.clone());
            u
        }
    };

    let video_url = song
        .url
        .clone()
        .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={video_id}"));
    let cache_path = if allow_cache_write && seek_secs == 0.0 {
        Some(get_temp_audio_file_path(&video_id))
    } else {
        None
    };

    let (input, abort_handle) = spawn_youtube_ffmpeg_pipeline(
        state.music.http.clone(),
        stream_url,
        video_url,
        seek_secs,
        cache_path.clone(),
    )
    .await?;

    let cache_vid = cache_path.map(|_| video_id);
    Ok((input, Some(abort_handle), cache_vid))
}

async fn spawn_youtube_ffmpeg_pipeline(
    http: reqwest::Client,
    stream_url: String,
    video_url: String,
    seek_secs: f64,
    cache_temp_path: Option<std::path::PathBuf>,
) -> anyhow::Result<(Input, AbortHandle)> {
    let mut cmd = Command::new(ffmpeg_bin());
    if seek_secs > 0.0 {
        cmd.args(["-ss", &format!("{seek_secs:.0}")]);
    }
    cmd.args([
        "-i", "pipe:0",
        "-loglevel", "warning",
        "-c:a", "libopus",
        "-b:a", "128k",
        "-vbr", "on",
        "-frame_duration", "20",
        "-f", "ogg",
        "-ar", "48000",
        "-ac", "2",
        "pipe:1",
    ]);
    let mut ffmpeg = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let mut ffmpeg_stdin = ffmpeg
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("ffmpeg stdin missing"))?;
    let mut ffmpeg_stdout = ffmpeg
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("ffmpeg stdout missing"))?;

    // Check probe before handing off body so we seamlessly fall back to yt-dlp on 403.
    let probe_ok = probe_youtube_stream(&http, &stream_url).await;
    let source_handle = tokio::spawn(async move {
        let mut piped = false;
        if probe_ok {
            if let Ok(res) = http
                .get(&stream_url)
                .header("User-Agent", YT_IOS_UA)
                .header("Origin", "https://www.youtube.com")
                .header("Referer", "https://www.youtube.com")
                .send()
                .await
            {
                if res.status().is_success() {
                    let mut stream = res.bytes_stream();
                    piped = true;
                    while let Some(chunk) = stream.next().await {
                        match chunk {
                            Ok(bytes) => {
                                if ffmpeg_stdin.write_all(&bytes).await.is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
        }
        if !piped {
            println!("[Music] Streaming via yt-dlp fallback: {video_url}");
            let ytdlp_bin = std::env::var("YTDLP_BIN")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "yt-dlp".into());
            if let Ok(mut yt) = Command::new(ytdlp_bin)
                .args([
                    "-o", "-",
                    "-f", "bestaudio[acodec=opus]/bestaudio/18/best",
                    "--extractor-args", "youtube:player_client=default,android",
                    "--no-playlist",
                    "--no-warnings",
                    "--quiet",
                    &video_url,
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
            {
                if let Some(mut yt_out) = yt.stdout.take() {
                    let _ = tokio::io::copy(&mut yt_out, &mut ffmpeg_stdin).await;
                }
            }
        }
        drop(ffmpeg_stdin);
    });

    let (tx, rx) = mpsc::channel::<Vec<u8>>(1024);
    let (prebuf_tx, prebuf_rx) = tokio::sync::oneshot::channel::<()>();

    let pump_handle = tokio::spawn(async move {
        let mut cache_file = match cache_temp_path {
            Some(ref p) => tokio::fs::File::create(p).await.ok(),
            None => None,
        };
        let mut buf = vec![0u8; 16 * 1024];
        let mut total = 0usize;
        let mut notified = false;
        let mut prebuf_tx = Some(prebuf_tx);

        use tokio::io::AsyncReadExt;
        loop {
            match ffmpeg_stdout.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = buf[..n].to_vec();
                    total += n;
                    if let Some(ref mut f) = cache_file {
                        let _ = f.write_all(&chunk).await;
                    }
                    if tx.send(chunk).await.is_err() {
                        break;
                    }
                    if !notified && total >= PREBUFFER_BYTES {
                        notified = true;
                        if let Some(p) = prebuf_tx.take() {
                            let _ = p.send(());
                        }
                    }
                }
            }
        }
        if let Some(p) = prebuf_tx.take() {
            let _ = p.send(());
        }
        if let Some(mut f) = cache_file {
            let _ = f.flush().await;
        }
        let _ = ffmpeg.wait().await;
        source_handle.abort();
    });

    let abort_handle = pump_handle.abort_handle();
    let _ = tokio::time::timeout(Duration::from_millis(PREBUFFER_TIMEOUT_MS), prebuf_rx).await;

    let source = SyncChannelSource {
        rx: std::sync::Mutex::new(rx),
        buf: Vec::new(),
        pos: 0,
        _abort_on_drop: Some(abort_handle.clone()),
    };
    let input = Input::Live(
        LiveInput::Raw(AudioStream {
            input: Box::new(source),
        }),
        None,
    );
    Ok((input, abort_handle))
}

async fn probe_youtube_stream(http: &reqwest::Client, url: &str) -> bool {
    http.get(url)
        .header("User-Agent", YT_IOS_UA)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com")
        .header("Range", "bytes=0-1048576")
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

pub async fn seek_audio(
    ctx: &Context,
    state: &Arc<AppState>,
    guild_id: GuildId,
    target_secs: f64,
) -> bool {
    let safe_seek = target_secs.max(0.0).floor();
    let Some(q_arc) = state.music.queues.get(&guild_id).map(|q| Arc::clone(&*q)) else {
        return false;
    };

    let (mut song, volume, current_track) = {
        let q = q_arc.lock().await;
        let Some(np) = q.now_playing.clone() else {
            return false;
        };
        (np, q.volume, q.current_track.clone())
    };

    // Native instant seek when playing from local `.opus` disk cache.
    if let Some(ref vid) = song.video_id {
        if has_audio_cache(vid) {
            if let Some(ref handle) = current_track {
                if handle.seek(Duration::from_secs_f64(safe_seek)).result().is_ok() {
                    let mut q = q_arc.lock().await;
                    q.seek_offset_secs = safe_seek;
                    q.playback_start = Some(Instant::now());
                    return true;
                }
            }
        }
    }

    // Otherwise rebuild input starting at `safe_seek` (native librespot seek or ffmpeg -ss).
    let (input, producer_abort, _) = match build_song_input(state, &mut song, safe_seek, false).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[Music] seek_audio error: {e}");
            return false;
        }
    };

    let Some(manager) = songbird::get(ctx).await else {
        return false;
    };
    let Some(call_lock) = manager.get(guild_id) else {
        return false;
    };

    let gen = {
        let mut q = q_arc.lock().await;
        q.abort_producer();
        q.is_seeking = true;
        q.playback_gen += 1;
        q.seek_offset_secs = safe_seek;
        q.playback_start = Some(Instant::now());
        q.current_producer = producer_abort;
        q.current_cache_vid = None;
        q.playback_gen
    };

    let track_handle = {
        let mut call = call_lock.lock().await;
        call.play_only_input(input)
    };
    let _ = track_handle.set_volume(volume);
    let _ = track_handle.add_event(
        Event::Track(TrackEvent::End),
        TrackEndHandler {
            ctx: ctx.clone(),
            state: Arc::clone(state),
            guild_id,
            gen,
        },
    );
    let _ = track_handle.add_event(
        Event::Track(TrackEvent::Error),
        TrackEndHandler {
            ctx: ctx.clone(),
            state: Arc::clone(state),
            guild_id,
            gen,
        },
    );

    let mut q = q_arc.lock().await;
    q.current_track = Some(track_handle);
    q.is_seeking = false;
    true
}

pub async fn play_previous(ctx: &Context, state: &Arc<AppState>, guild_id: GuildId) -> bool {
    let Some(q_arc) = state.music.queues.get(&guild_id).map(|q| Arc::clone(&*q)) else {
        return false;
    };
    let has_prev = {
        let mut q = q_arc.lock().await;
        let Some(prev) = q.previous_history.pop() else {
            return false;
        };
        if let Some(np) = q.now_playing.clone() {
            q.songs.push_front(np);
        }
        q.songs.push_front(prev);
        q.is_previous_action = true;
        q.abort_producer();
        if let Some(ref handle) = q.current_track {
            let _ = handle.stop();
            true
        } else {
            q.is_previous_action = false;
            false
        }
    };
    if !has_prev {
        play_next(ctx, state, guild_id).await;
    }
    true
}

pub async fn play_local_sound(
    ctx: &Context,
    http: &Http,
    guild_id: GuildId,
    voice_channel_id: ChannelId,
    key: &str,
    text_channel_id: ChannelId,
) {
    let Some(clip) = find_soundboard_clip(key) else {
        let _ = text_channel_id
            .say(http, format!("Soundboard `{key}` belum ada."))
            .await;
        return;
    };
    if !Path::new(clip.file).is_file() {
        let _ = text_channel_id
            .say(http, format!("File soundboard untuk `{key}` nggak ketemu."))
            .await;
        return;
    }
    let Some(manager) = songbird::get(ctx).await else {
        return;
    };
    let Ok(call_lock) = manager.join(guild_id, voice_channel_id).await else {
        return;
    };
    let mut call = call_lock.lock().await;
    let _ = call.deafen(false).await;
    let _ = call.play_input(Input::from(SongbirdFile::new(clip.file)));
    drop(call);
    let _ = text_channel_id
        .say(http, format!("🗣️ 🔊 Soundboard: **{}**", clip.title))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_channel_source_reads_across_chunks_and_eof() {
        let (tx, rx) = mpsc::channel(4);
        tx.try_send(vec![1, 2, 3]).unwrap();
        tx.try_send(vec![4, 5]).unwrap();
        drop(tx);

        let mut src = SyncChannelSource {
            rx: std::sync::Mutex::new(rx),
            buf: Vec::new(),
            pos: 0,
            _abort_on_drop: None,
        };
        let mut out = [0u8; 4];
        assert_eq!(src.read(&mut out).unwrap(), 3);
        assert_eq!(&out[..3], &[1, 2, 3]);
        assert_eq!(src.read(&mut out).unwrap(), 2);
        assert_eq!(&out[..2], &[4, 5]);
        assert_eq!(src.read(&mut out).unwrap(), 0);
    }
}
