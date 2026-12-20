use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(manager) = songbird::get(ctx).await else {
        msg.reply(&ctx.http, "Gwa aja gada di vois").await?;
        return Ok(());
    };
    if manager.get(gid).is_none() {
        msg.reply(&ctx.http, "Gwa aja gada di vois").await?;
        return Ok(());
    }
    if let Some((_, q_arc)) = state.music.queues.remove(&gid) {
        q_arc.lock().await.abort_producer();
    }
    let _ = manager.remove(gid).await;
    msg.reply(&ctx.http, "Nooo aku di kik :sob:").await?;
    Ok(())
}
