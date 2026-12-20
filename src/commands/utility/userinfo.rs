use serenity::all::{Context, CreateEmbed, Message, OnlineStatus, Timestamp};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let Some(gid) = msg.guild_id else {
        return Ok(());
    };
    let target = msg.mentions.first().unwrap_or(&msg.author);
    let info = ctx.cache.guild(gid).and_then(|g| {
        let member = g.members.get(&target.id)?;
        let display = member.display_name().to_string();
        let joined_at = member.joined_at;
        let role_names: Vec<String> = member
            .roles
            .iter()
            .filter_map(|rid| g.roles.get(rid).map(|r| r.name.clone()))
            .filter(|n| n != "@everyone")
            .collect();
        let status = match g.presences.get(&target.id).map(|p| p.status) {
            Some(OnlineStatus::Online) => "🟢 Online",
            Some(OnlineStatus::Idle) => "🟡 Idle",
            Some(OnlineStatus::DoNotDisturb) => "🔴 Do Not Disturb",
            _ => "⚫ Offline",
        };
        Some((display, joined_at, role_names, status))
    });

    let Some((display, joined_at, role_names, status)) = info else {
        msg.reply(&ctx.http, "User tidak ditemukan di server ini")
            .await?;
        return Ok(());
    };
    let now_s = Timestamp::now().unix_timestamp();
    let created = target.id.created_at();
    let created_days = (now_s - created.unix_timestamp()) / 86_400;
    let joined_txt = joined_at
        .map(|j| {
            let days = (now_s - j.unix_timestamp()) / 86_400;
            format!("{}\n*({days} hari lalu)*", j.format("%d %B %Y %H:%M"))
        })
        .unwrap_or_else(|| "Tidak diketahui".into());
    let mut roles_txt = if role_names.is_empty() {
        "Tidak ada role".into()
    } else {
        role_names.join(", ")
    };
    if roles_txt.len() > 500 {
        roles_txt = format!("{}...", &roles_txt.chars().take(500).collect::<String>());
    }

    let embed = CreateEmbed::new()
        .title(format!("👤 User Info: {}", target.tag()))
        .color(0x9B59B6)
        .thumbnail(target.face())
        .field("🆔 User ID", format!("`{}`", target.id.get()), true)
        .field("📛 Nickname", display, true)
        .field("📊 Status", status, true)
        .field(
            "📅 Akun Dibuat",
            format!("{}\n*({created_days} hari lalu)*", created.format("%d %B %Y %H:%M")),
            true,
        )
        .field("📥 Join Server", joined_txt, true)
        .field(format!("🎭 Roles ({})", role_names.len()), roles_txt, false)
        .timestamp(Timestamp::now());
    reply_embed_and_save(
        ctx,
        state,
        msg,
        embed,
        format!("# User Info: {}", target.tag()),
        None,
    )
    .await?;
    Ok(())
}
