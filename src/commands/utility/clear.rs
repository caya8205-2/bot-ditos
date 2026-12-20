use serenity::all::{Context, Message};

use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    state.channel_history.remove(&msg.channel_id);
    msg.reply(&ctx.http, "Oke, jurus lupa ingatan.. done.")
        .await?;
    Ok(())
}
