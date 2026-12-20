use std::sync::Arc;

use serenity::all::{Context, CreateMessage, Message};

use crate::commands::fun::soundboard::get_user_voice_channel;
use crate::music::player::{get_or_create_queue, play_local_sound};
use crate::music::ui::{generate_music_embed, get_music_buttons};
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(vc_id) = get_user_voice_channel(ctx, msg) else {
        msg.reply(&ctx.http, "Minimal kalo mau command ini lu di vois dulu bos")
            .await?;
        return Ok(());
    };
    let q_arc = get_or_create_queue(ctx, state, gid, vc_id, msg.channel_id).await?;
    play_local_sound(ctx, &ctx.http, gid, vc_id, "tengkorak", msg.channel_id).await;
    let (embed, buttons) = {
        let q = q_arc.lock().await;
        (generate_music_embed(&q), get_music_buttons(q.paused))
    };
    msg.channel_id
        .send_message(&ctx.http, CreateMessage::new().embed(embed).components(buttons))
        .await?;
    Ok(())
}
