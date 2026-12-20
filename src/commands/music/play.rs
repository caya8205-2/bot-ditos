use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::commands::fun::soundboard::get_user_voice_channel;
use crate::music::matcher::{match_spotify_track_to_youtube, SpotifyTrackQuery};
use crate::music::player::{get_or_create_queue, play_next, Song};
use crate::music::spotify::{is_spotify_url, parse_spotify_url, SpotifyResourceKind};
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let Some(guild_id) = msg.guild_id else {
        return Ok(());
    };
    let Some(vc_id) = get_user_voice_channel(ctx, msg) else {
        msg.reply(&ctx.http, "Minimal kalo mau dengerin musik, lu di vois dulu bos")
            .await?;
        return Ok(());
    };
    let query = args.join(" ").trim().to_string();
    if query.is_empty() {
        msg.reply(
            &ctx.http,
            "Kasih judul atau link lagunya dong, contoh: `d!play blinding lights`",
        )
        .await?;
        return Ok(());
    }
    let requested_by = msg.author.tag();

    // 1. YouTube playlist
    let is_yt_playlist = query.contains("list=")
        && (query.contains("youtube.com") || query.contains("youtu.be"));
    if is_yt_playlist {
        msg.reply(&ctx.http, "Lagi ngambil data playlist, tunggu bentar...")
            .await?;
        match state.music.youtube.get_youtube_playlist_tracks(&query, 100).await {
            Ok(pl) => {
                let q_arc = get_or_create_queue(ctx, state, guild_id, vc_id, msg.channel_id).await?;
                let count = pl.tracks.len();
                let was_empty = {
                    let mut q = q_arc.lock().await;
                    let empty = q.songs.is_empty();
                    for t in pl.tracks {
                        q.songs.push_back(Song {
                            title: t.title,
                            artist: t.artist,
                            duration: t.duration,
                            video_id: Some(t.id.clone()),
                            spotify_id: None,
                            source: "youtube",
                            url: Some(format!("https://www.youtube.com/watch?v={}", t.id)),
                            stream_url: None,
                            thumbnail: (!t.thumbnail.is_empty()).then_some(t.thumbnail),
                            requested_by: requested_by.clone(),
                        });
                    }
                    empty
                };
                msg.channel_id
                    .say(
                        &ctx.http,
                        format!(
                            "✅ Berhasil nambahin playlist **{}** ({count} lagu) ke antrian.",
                            pl.name
                        ),
                    )
                    .await?;
                if was_empty {
                    play_next(ctx, state, guild_id).await;
                }
                return Ok(());
            }
            Err(e) => {
                eprintln!("[Play] Playlist fail: {e}");
                msg.channel_id
                    .say(&ctx.http, "Gagal baca sebagai playlist, nyoba mode single video...")
                    .await?;
            }
        }
    }

    // 2. Spotify (track / playlist / album)
    if is_spotify_url(&query) {
        let Some(parsed) = parse_spotify_url(&query) else {
            msg.reply(&ctx.http, "Link Spotify-nya gak valid").await?;
            return Ok(());
        };
        let spot_ready = state.music.spotify.is_ready().await;

        match parsed.kind {
            SpotifyResourceKind::Track => {
                let track = state.music.spotify_api.get_track(&parsed.id).await?;
                let artist_name = track
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let dur = (track.duration_ms / 1000) as i64;
                let thumb = track
                    .album
                    .and_then(|a| a.images.into_iter().next().map(|i| i.url));
                let q_arc = get_or_create_queue(ctx, state, guild_id, vc_id, msg.channel_id).await?;

                if spot_ready {
                    let song = Song {
                        title: track.name.clone(),
                        artist: artist_name,
                        duration: dur,
                        video_id: None,
                        spotify_id: Some(track.id.clone()),
                        source: "spotify",
                        url: Some(format!("https://open.spotify.com/track/{}", track.id)),
                        stream_url: None,
                        thumbnail: thumb,
                        requested_by,
                    };
                    let was_empty = {
                        let mut q = q_arc.lock().await;
                        let empty = q.songs.is_empty();
                        q.songs.push_back(song);
                        empty
                    };
                    msg.reply(
                        &ctx.http,
                        format!("Nambahin **{}** ke antrian (🟢 Spotify Direct 320kbps)", track.name),
                    )
                    .await?;
                    if was_empty {
                        play_next(ctx, state, guild_id).await;
                    }
                    return Ok(());
                }

                let sp_query = SpotifyTrackQuery {
                    spotify_id: Some(track.id.clone()),
                    title: track.name.clone(),
                    artist: artist_name.clone(),
                    duration: dur,
                };
                let Some(matched) = match_spotify_track_to_youtube(
                    &state.music.db,
                    &state.music.youtube,
                    &state.music.matcher_sem,
                    &sp_query,
                )
                .await
                else {
                    msg.reply(&ctx.http, format!("Gak nemu \"{}\" di YouTube", track.name))
                        .await?;
                    return Ok(());
                };
                let title = matched.youtube_title.unwrap_or_else(|| track.name.clone());
                let artist = matched.youtube_artist.unwrap_or(artist_name);
                let song = Song {
                    title: title.clone(),
                    artist,
                    duration: dur,
                    video_id: Some(matched.youtube_id.clone()),
                    spotify_id: Some(track.id),
                    source: "youtube",
                    url: Some(format!("https://www.youtube.com/watch?v={}", matched.youtube_id)),
                    stream_url: None,
                    thumbnail: thumb,
                    requested_by,
                };
                let was_empty = {
                    let mut q = q_arc.lock().await;
                    let empty = q.songs.is_empty();
                    q.songs.push_back(song);
                    empty
                };
                msg.reply(&ctx.http, format!("Nambahin **{title}** ke antrian (YouTube Fallback)"))
                    .await?;
                if was_empty {
                    play_next(ctx, state, guild_id).await;
                }
                return Ok(());
            }
            SpotifyResourceKind::Playlist => {
                let mut pl_name = "Spotify Playlist".to_string();
                let mut tracks = Vec::new();
                let q_arc = get_or_create_queue(ctx, state, guild_id, vc_id, msg.channel_id).await?;

                if spot_ready {
                    if let Ok(spot_pl) = state.music.spotify.get_playlist_info(&parsed.id).await {
                        if !spot_pl.tracks.is_empty() {
                            pl_name = spot_pl.name;
                            let ids: Vec<String> = spot_pl
                                .tracks
                                .into_iter()
                                .take(100)
                                .map(|t| t.id)
                                .collect();
                            if let Ok(full) = state.music.spotify_api.get_tracks(&ids).await {
                                tracks = full;
                            }
                        }
                    }
                }
                if tracks.is_empty() {
                    let pl = state.music.spotify_api.get_playlist(&parsed.id).await?;
                    pl_name = pl.name;
                    tracks = pl
                        .tracks
                        .items
                        .into_iter()
                        .filter_map(|i| i.track)
                        .take(100)
                        .collect();
                }
                if tracks.is_empty() {
                    msg.reply(&ctx.http, "Playlist ini kosong atau gak bisa dibaca.")
                        .await?;
                    return Ok(());
                }

                let count = tracks.len();
                let was_empty = {
                    let mut q = q_arc.lock().await;
                    let empty = q.songs.is_empty();
                    for t in tracks {
                        let artist = t
                            .artists
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let artist = if artist.is_empty() { "Unknown".into() } else { artist };
                        let dur = (t.duration_ms / 1000) as i64;
                        let thumb = t
                            .album
                            .and_then(|a| a.images.into_iter().next().map(|i| i.url));
                        if spot_ready {
                            q.songs.push_back(Song {
                                title: t.name,
                                artist,
                                duration: dur,
                                video_id: None,
                                spotify_id: Some(t.id.clone()),
                                source: "spotify",
                                url: Some(format!("https://open.spotify.com/track/{}", t.id)),
                                stream_url: None,
                                thumbnail: thumb,
                                requested_by: requested_by.clone(),
                            });
                        } else {
                            q.songs.push_back(Song {
                                title: format!("{} - {artist}", t.name),
                                artist,
                                duration: dur,
                                video_id: None,
                                spotify_id: Some(t.id),
                                source: "lazy",
                                url: None,
                                stream_url: None,
                                thumbnail: thumb,
                                requested_by: requested_by.clone(),
                            });
                        }
                    }
                    empty
                };
                let suffix = if spot_ready { ", 🟢 Spotify Direct 320kbps" } else { "" };
                msg.reply(
                    &ctx.http,
                    format!("✅ Berhasil nambahin playlist Spotify **{pl_name}** ({count} lagu{suffix})."),
                )
                .await?;
                if was_empty {
                    play_next(ctx, state, guild_id).await;
                }
                return Ok(());
            }
            SpotifyResourceKind::Album => {
                let album = state.music.spotify_api.get_album(&parsed.id).await?;
                let album_thumb = album.images.into_iter().next().map(|i| i.url);
                let q_arc = get_or_create_queue(ctx, state, guild_id, vc_id, msg.channel_id).await?;
                let count = album.tracks.items.len();
                let was_empty = {
                    let mut q = q_arc.lock().await;
                    let empty = q.songs.is_empty();
                    for t in album.tracks.items {
                        let artist = t
                            .artists
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let dur = (t.duration_ms / 1000) as i64;
                        if spot_ready {
                            q.songs.push_back(Song {
                                title: t.name,
                                artist,
                                duration: dur,
                                video_id: None,
                                spotify_id: Some(t.id.clone()),
                                source: "spotify",
                                url: Some(format!("https://open.spotify.com/track/{}", t.id)),
                                stream_url: None,
                                thumbnail: album_thumb.clone(),
                                requested_by: requested_by.clone(),
                            });
                        } else {
                            q.songs.push_back(Song {
                                title: format!("{} - {artist}", t.name),
                                artist,
                                duration: dur,
                                video_id: None,
                                spotify_id: Some(t.id),
                                source: "lazy",
                                url: None,
                                stream_url: None,
                                thumbnail: album_thumb.clone(),
                                requested_by: requested_by.clone(),
                            });
                        }
                    }
                    empty
                };
                let suffix = if spot_ready { ", 🟢 Spotify Direct 320kbps" } else { "" };
                msg.reply(
                    &ctx.http,
                    format!("✅ Berhasil nambahin album Spotify **{}** ({count} lagu{suffix}).", album.name),
                )
                .await?;
                if was_empty {
                    play_next(ctx, state, guild_id).await;
                }
                return Ok(());
            }
        }
    }

    // 3. Direct YouTube URL or search query
    let is_yt_url = query.contains("youtube.com/watch") || query.contains("youtu.be/");
    let cand = if is_yt_url {
        state.music.youtube.get_youtube_track(&query).await?
    } else {
        let results = state.music.youtube.search_tracks(&query, 10).await;
        let Some(first) = results.into_iter().next() else {
            msg.reply(&ctx.http, format!("Gak nemu lagu yang cocok untuk \"{query}\""))
                .await?;
            return Ok(());
        };
        first
    };

    let song_title = cand.title.clone();
    let song = Song {
        title: cand.title,
        artist: cand.artist,
        duration: cand.duration,
        video_id: Some(cand.id.clone()),
        spotify_id: None,
        source: "youtube",
        url: Some(format!("https://www.youtube.com/watch?v={}", cand.id)),
        stream_url: None,
        thumbnail: (!cand.thumbnail.is_empty()).then_some(cand.thumbnail),
        requested_by,
    };
    let q_arc = get_or_create_queue(ctx, state, guild_id, vc_id, msg.channel_id).await?;
    let (was_empty, upcoming) = {
        let mut q = q_arc.lock().await;
        let empty = q.songs.is_empty();
        q.songs.push_back(song);
        let ids: Vec<String> = q
            .songs
            .iter()
            .skip(1)
            .take(3)
            .filter_map(|s| s.video_id.clone())
            .collect();
        (empty, ids)
    };
    msg.reply(&ctx.http, format!("Nambahin **{song_title}** ke antrian"))
        .await?;

    if was_empty {
        play_next(ctx, state, guild_id).await;
    } else if !upcoming.is_empty() {
        state.music.prefetch.schedule(upcoming);
    }
    Ok(())
}
