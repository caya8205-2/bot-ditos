use serenity::all::{
    ChannelId, Context, CreateEmbed, CreateEmbedFooter, CreateMessage, GuildId, Member,
    Timestamp, User,
};

use crate::config::{MAIN_GUILD_ID, WELCOME_CHANNEL_ID};

pub async fn on_join(ctx: Context, member: Member) {
    if member.guild_id.get() != MAIN_GUILD_ID {
        return;
    }
    let (guild_name, member_count, target_ch) = ctx
        .cache
        .guild(member.guild_id)
        .map(|g| {
            let ch = g
                .channels
                .contains_key(&ChannelId::new(WELCOME_CHANNEL_ID))
                .then_some(ChannelId::new(WELCOME_CHANNEL_ID))
                .or(g.system_channel_id);
            (g.name.clone(), g.member_count, ch)
        })
        .unwrap_or_else(|| ("Server".into(), 0, Some(ChannelId::new(WELCOME_CHANNEL_ID))));

    let Some(channel_id) = target_ch else {
        return;
    };

    let avatar = member.user.face();
    let embed = CreateEmbed::new()
        .title("👋 Selamat Datang!")
        .description(format!(
            "Halo <@{}>!\nSelamat datang di **{guild_name}**.\nCoba `d!help` buat liat list command yang gwe punya.",
            member.user.id.get()
        ))
        .color(0x57f287)
        .thumbnail(avatar)
        .field("Akun", member.user.tag(), true)
        .field("User ID", member.user.id.get().to_string(), true)
        .field("Member ke-", member_count.to_string(), true)
        .footer(CreateEmbedFooter::new("Welcome to the server 🌟"))
        .timestamp(Timestamp::now());

    if let Err(e) = channel_id
        .send_message(&ctx.http, CreateMessage::new().embed(embed))
        .await
    {
        eprintln!("Welcome error: {e}");
    }
}

pub async fn on_leave(ctx: Context, guild_id: GuildId, user: User, member: Option<Member>) {
    if guild_id.get() != MAIN_GUILD_ID || user.bot {
        return;
    }
    let target_ch = ctx
        .cache
        .guild(guild_id)
        .and_then(|g| {
            g.channels
                .contains_key(&ChannelId::new(WELCOME_CHANNEL_ID))
                .then_some(ChannelId::new(WELCOME_CHANNEL_ID))
                .or(g.system_channel_id)
        })
        .or(Some(ChannelId::new(WELCOME_CHANNEL_ID)));

    let Some(channel_id) = target_ch else {
        return;
    };
    let joined_text = member
        .and_then(|m| m.joined_at)
        .map(|ts| ts.format("%e %B %Y %H:%M").to_string())
        .unwrap_or_else(|| "Tidak diketahui".into());

    let embed = CreateEmbed::new()
        .title("👋 Selamat Tinggal!")
        .description(format!(
            "Yah, **{}** keluar dari server.\nSemoga harimu menyenangkan di luar sana!",
            user.name
        ))
        .color(0xed4245)
        .thumbnail(user.face())
        .field("Akun", user.tag(), true)
        .field("Joined At", joined_text, true)
        .footer(CreateEmbedFooter::new("Goodbye! 👋"))
        .timestamp(Timestamp::now());

    if let Err(e) = channel_id
        .send_message(&ctx.http, CreateMessage::new().embed(embed))
        .await
    {
        eprintln!("Leave error: {e}");
    }
}
