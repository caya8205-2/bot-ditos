use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::music::player::seek_audio;
use crate::state::AppState;

pub fn parse_timestamp(s: &str) -> Option<u64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if t.chars().all(|c| c.is_ascii_digit()) {
        return t.parse::<u64>().ok();
    }
    let parts: Option<Vec<u64>> = t.split(':').map(|p| p.parse::<u64>().ok()).collect();
    match parts?.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

pub async fn execute(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(q_arc) = state.music.queues.get(&gid).map(|q| Arc::clone(&*q)) else {
        msg.reply(&ctx.http, "Gak ada lagu yang lagi diputar.").await?;
        return Ok(());
    };
    if q_arc.lock().await.now_playing.is_none() {
        msg.reply(&ctx.http, "Gak ada lagu yang lagi diputar.").await?;
        return Ok(());
    }
    let Some(input) = args.first() else {
        msg.reply(
            &ctx.http,
            "Kasih timestamp dong! Contoh: `d!seek 02:30` atau `d!seek 90`",
        )
        .await?;
        return Ok(());
    };
    let Some(target) = parse_timestamp(input) else {
        msg.reply(
            &ctx.http,
            "Format timestamp gak valid. Gunakan format detik (`90`) atau mm:ss (`01:30`).",
        )
        .await?;
        return Ok(());
    };
    msg.reply(
        &ctx.http,
        format!("⏩ Lompat ke posisi `{}:{:02}`...", target / 60, target % 60),
    )
    .await?;
    seek_audio(ctx, state, gid, target as f64).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_seconds_mmss_and_hhmmss() {
        assert_eq!(parse_timestamp("90"), Some(90));
        assert_eq!(parse_timestamp("01:30"), Some(90));
        assert_eq!(parse_timestamp("1:02:03"), Some(3723));
        assert_eq!(parse_timestamp("abc"), None);
    }
}
