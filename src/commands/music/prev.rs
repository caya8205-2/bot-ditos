use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::music::player::play_previous;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(q_arc) = state.music.queues.get(&gid).map(|q| Arc::clone(&*q)) else {
        msg.reply(&ctx.http, "Gak ada musik yang lagi diputar.").await?;
        return Ok(());
    };
    if q_arc.lock().await.now_playing.is_none() {
        msg.reply(&ctx.http, "Gak ada musik yang lagi diputar.").await?;
        return Ok(());
    }
    if !play_previous(ctx, state, gid).await {
        msg.reply(&ctx.http, "Belum ada riwayat lagu sebelumnya.")
            .await?;
        return Ok(());
    }
    msg.reply(&ctx.http, "⏮ Memutar lagu sebelumnya...").await?;
    Ok(())
}
