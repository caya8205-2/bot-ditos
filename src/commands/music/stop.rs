use std::sync::Arc;

use serenity::all::{Context, CreateMessage, Message};

use crate::music::ui::{generate_music_embed, get_music_buttons};
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(q_arc) = state.music.queues.get(&gid).map(|q| Arc::clone(&*q)) else {
        msg.reply(&ctx.http, "Stop apaan, gada yang disetel").await?;
        return Ok(());
    };
    let (embed, buttons) = {
        let mut q = q_arc.lock().await;
        q.songs.clear();
        q.now_playing = None;
        q.stop_on_idle = true;
        q.abort_producer();
        if let Some(ref handle) = q.current_track {
            let _ = handle.stop();
        }
        (generate_music_embed(&q), get_music_buttons(q.paused))
    };
    msg.channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .content("⏹ Musik distop, antrian dihapus. (Bot stay di voice)")
                .embed(embed)
                .components(buttons),
        )
        .await?;
    Ok(())
}
