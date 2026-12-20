use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::music::player::seek_audio;
use crate::state::AppState;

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
    let offset: f64 = match args.first() {
        Some(a) => match a.parse::<i64>() {
            Ok(v) if v > 0 => v as f64,
            _ => {
                msg.reply(&ctx.http, "Jumlah detik harus angka positif. Contoh: `d!rw 10`")
                    .await?;
                return Ok(());
            }
        },
        None => 10.0,
    };
    let elapsed = {
        let q = q_arc.lock().await;
        if q.now_playing.is_none() {
            msg.reply(&ctx.http, "Gak ada lagu yang lagi diputar.").await?;
            return Ok(());
        }
        q.elapsed_seconds()
    };
    msg.reply(&ctx.http, format!("⏪ Mundur **-{offset:.0}s** ke belakang..."))
        .await?;
    seek_audio(ctx, state, gid, (elapsed - offset).max(0.0)).await;
    Ok(())
}
