use serenity::all::{ChannelId, Context, Message};

use crate::music::player::play_local_sound;

pub fn get_user_voice_channel(ctx: &Context, msg: &Message) -> Option<ChannelId> {
    let gid = msg.guild_id?;
    ctx.cache
        .guild(gid)
        .and_then(|g| g.voice_states.get(&msg.author.id).and_then(|vs| vs.channel_id))
}

pub async fn execute(ctx: &Context, msg: &Message, args: &[String]) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(vc_id) = get_user_voice_channel(ctx, msg) else {
        msg.reply(&ctx.http, "Masuk vois dulu dong kalo mau denger soundboard")
            .await?;
        return Ok(());
    };
    let Some(key) = args.first().map(|s| s.to_lowercase()) else {
        msg.reply(&ctx.http, "Pake gini ya: `d!sb <nama>`/`d!sb tengkorak`")
            .await?;
        return Ok(());
    };
    play_local_sound(ctx, &ctx.http, gid, vc_id, &key, msg.channel_id).await;
    Ok(())
}
