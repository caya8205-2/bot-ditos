use serenity::all::{ButtonStyle, CreateActionRow, CreateButton, CreateEmbed};

use crate::music::player::GuildQueue;

pub fn generate_music_embed(queue: &GuildQueue) -> CreateEmbed {
    let vol_pct = (queue.volume * 100.0).round() as i32;
    let vc_text = format!("<#{}>", queue.voice_channel_id.get());

    let Some(ref track) = queue.now_playing else {
        return CreateEmbed::new()
            .title("🎧 Ditos Music Player (Idle)")
            .description("Gak ada lagu yang lagi diputer. Tambahin lagu atau klik tombol di bawah.")
            .field("📻 Voice Channel", vc_text, true)
            .field("🔊 Volume", format!("{vol_pct}%"), true)
            .field("🎶 Antrian", "Kosong", false)
            .color(0x95a5a6);
    };

    let upcoming: Vec<String> = queue
        .songs
        .iter()
        .skip(1)
        .take(5)
        .enumerate()
        .map(|(i, s)| format!("`{}.` {}", i + 1, s.title))
        .collect();
    let queue_len = queue.songs.len().saturating_sub(1);
    let mut queue_text = if upcoming.is_empty() {
        "Tidak ada lagu berikutnya.".to_string()
    } else {
        upcoming.join("\n")
    };
    if queue_len > upcoming.len() {
        queue_text.push_str(&format!("\n… dan {} lagu lagi", queue_len - upcoming.len()));
    }

    let is_spotify_direct = track.is_spotify_direct();
    let badge = if is_spotify_direct {
        "🟢 **Spotify Direct (320kbps)**\n"
    } else {
        ""
    };
    let req_line = if track.requested_by.is_empty() {
        String::new()
    } else {
        format!("\n👤 **Requested by:** {}", track.requested_by)
    };
    let url_line = track.url.as_deref().unwrap_or("");

    let mut embed = CreateEmbed::new()
        .title("🎧 Ditos Music Player")
        .description(format!(
            "**Sedang diputar**\n{badge}▶ **{}**\n{url_line}\n\n{req_line}",
            track.title
        ))
        .field("📻 Voice Channel", vc_text, true)
        .field("🔊 Volume", format!("{vol_pct}%"), true)
        .field(format!("🎶 Antrian ({queue_len} lagu)"), queue_text, false)
        .color(if is_spotify_direct { 0x1DB954 } else { 0xFF0000 });

    if let Some(ref thumb) = track.thumbnail {
        if !thumb.is_empty() {
            embed = embed.thumbnail(thumb);
        }
    }
    embed
}

pub fn get_music_buttons(paused: bool) -> Vec<CreateActionRow> {
    let play_btn = if paused {
        CreateButton::new("music_resume")
            .label("▶ Resume")
            .style(ButtonStyle::Success)
    } else {
        CreateButton::new("music_pause")
            .label("⏸ Pause")
            .style(ButtonStyle::Primary)
    };

    let row1 = CreateActionRow::Buttons(vec![
        CreateButton::new("music_seek_minus_10")
            .label("⏪ -10s")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_seek_minus_5")
            .label("◀ -5s")
            .style(ButtonStyle::Secondary),
        play_btn,
        CreateButton::new("music_seek_plus_5")
            .label("▶ +5s")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_seek_plus_10")
            .label("⏩ +10s")
            .style(ButtonStyle::Secondary),
    ]);

    let row2 = CreateActionRow::Buttons(vec![
        CreateButton::new("music_prev")
            .label("⏮ Prev")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_skip")
            .label("⏭ Skip")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_vol_down")
            .label("🔉 -10%")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_vol_up")
            .label("🔊 +10%")
            .style(ButtonStyle::Secondary),
    ]);

    let row3 = CreateActionRow::Buttons(vec![
        CreateButton::new("music_stop")
            .label("⏹ Stop")
            .style(ButtonStyle::Danger),
        CreateButton::new("music_leave")
            .label("⏏ Leave")
            .style(ButtonStyle::Secondary),
    ]);

    vec![row1, row2, row3]
}
