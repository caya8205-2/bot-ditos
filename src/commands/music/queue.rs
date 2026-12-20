use std::sync::Arc;

use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message, Timestamp};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let q_opt = state.music.queues.get(&gid).map(|q| Arc::clone(&*q));
    let Some(q_arc) = q_opt else {
        let embed = CreateEmbed::new()
            .title("🎶 Antrian Musik")
            .color(0xFF9800)
            .description("Antrian kosong melompong. Tambah lagu pakai `d!play`!")
            .timestamp(Timestamp::now());
        reply_embed_and_save(ctx, state, msg, embed, "# Antrian Musik\nKosong".into(), None).await?;
        return Ok(());
    };
    let q = q_arc.lock().await;
    if q.songs.is_empty() {
        let embed = CreateEmbed::new()
            .title("🎶 Antrian Musik")
            .color(0xFF9800)
            .description("Antrian kosong melompong. Tambah lagu pakai `d!play`!")
            .timestamp(Timestamp::now());
        drop(q);
        reply_embed_and_save(ctx, state, msg, embed, "# Antrian Musik\nKosong".into(), None).await?;
        return Ok(());
    }

    let current = &q.songs[0];
    let upcoming: Vec<String> = q
        .songs
        .iter()
        .skip(1)
        .take(10)
        .enumerate()
        .map(|(i, s)| format!("**{}.** {} *(req by {})*", i + 1, s.title, s.requested_by))
        .collect();
    let list_text = if upcoming.is_empty() {
        "Belum ada lagu berikutnya...".to_string()
    } else {
        upcoming.join("\n")
    };
    let footer = if q.songs.len() > 11 {
        format!("...dan {} lagu lainnya.", q.songs.len() - 11)
    } else {
        format!("Total {} lagu di queue", q.songs.len())
    };
    let mut embed = CreateEmbed::new()
        .title("🎶 Antrian Musik")
        .color(0x1DB954)
        .field(
            "▶️ Now Playing",
            format!("**{}**\n*Requested by:* {}", current.title, current.requested_by),
            false,
        )
        .field(
            format!("📜 Next Queue ({} lagu)", q.songs.len().saturating_sub(1)),
            list_text,
            false,
        )
        .footer(CreateEmbedFooter::new(footer))
        .timestamp(Timestamp::now());
    if let Some(ref thumb) = current.thumbnail {
        if !thumb.is_empty() {
            embed = embed.thumbnail(thumb);
        }
    }
    let summary = format!("# Antrian Musik\nNow Playing: {}", current.title);
    drop(q);
    reply_embed_and_save(ctx, state, msg, embed, summary, None).await?;
    Ok(())
}
