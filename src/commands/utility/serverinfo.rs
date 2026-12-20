use serenity::all::{ChannelType, Context, CreateEmbed, CreateEmbedFooter, Message, Timestamp};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let Some(guild_data) = ctx.cache.guild(gid).map(|g| {
        let bots = g.members.values().filter(|m| m.user.bot).count() as u64;
        let humans = g.member_count.saturating_sub(bots);
        let text_ch = g
            .channels
            .values()
            .filter(|c| c.kind == ChannelType::Text)
            .count();
        let voice_ch = g
            .channels
            .values()
            .filter(|c| c.kind == ChannelType::Voice)
            .count();
        (
            g.name.clone(),
            g.owner_id,
            g.member_count,
            humans,
            bots,
            g.channels.len(),
            text_ch,
            voice_ch,
            g.premium_tier,
            g.premium_subscription_count.unwrap_or(0),
            g.roles.len().saturating_sub(1),
            g.icon_url(),
            g.id.created_at(),
        )
    }) else {
        msg.reply(&ctx.http, "Gagal mengambil info server.").await?;
        return Ok(());
    };
    let (name, owner_id, member_count, humans, bots, ch_total, text_ch, voice_ch, tier, boosts, roles, icon, created_at) = guild_data;
    let days = (Timestamp::now().unix_timestamp() - created_at.unix_timestamp()) / 86_400;

    let mut embed = CreateEmbed::new()
        .title(format!("🏠 Server Info: {name}"))
        .color(0x5865F2)
        .field("🆔 Server ID", format!("`{}`", gid.get()), true)
        .field("👑 Owner", format!("<@{}>", owner_id.get()), true)
        .field(
            "📅 Dibuat",
            format!("{}\n*({days} hari lalu)*", created_at.format("%d %B %Y")),
            true,
        )
        .field(
            format!("👥 Members ({member_count})"),
            format!("👤 Human: {humans}\n🤖 Bot: {bots}"),
            true,
        )
        .field(
            format!("💬 Channels ({ch_total})"),
            format!("📝 Text: {text_ch}\n🔊 Voice: {voice_ch}"),
            true,
        )
        .field(
            "✨ Boost Level",
            format!("Level {:?} ({boosts} boosts)", tier),
            true,
        )
        .footer(CreateEmbedFooter::new(format!("Total Roles: {roles}")))
        .timestamp(Timestamp::now());
    if let Some(url) = icon {
        embed = embed.thumbnail(url);
    }
    reply_embed_and_save(ctx, state, msg, embed, format!("# Server Info: {name}"), None).await?;
    Ok(())
}
