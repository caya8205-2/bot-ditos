use std::sync::Arc;

use serenity::all::{
    Context, CreateActionRow, CreateButton, CreateEmbed, CreateMessage, Message, Permissions,
    Timestamp,
};

use crate::config::OWNER_ID;
use crate::state::AppState;

fn is_authorized(ctx: &Context, msg: &Message) -> bool {
    if msg.author.id.get() == OWNER_ID {
        return true;
    }
    let Some(gid) = msg.guild_id else {
        return false;
    };
    ctx.cache
        .guild(gid)
        .and_then(|g| {
            let member = g.members.get(&msg.author.id)?;
            Some(g.member_permissions(member).contains(Permissions::ADMINISTRATOR))
        })
        .unwrap_or(false)
}

pub async fn execute(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    if !is_authorized(ctx, msg) {
        msg.reply(
            &ctx.http,
            "Cuma owner atau admin yang bisa atur otorisasi Spotify.",
        )
        .await?;
        return Ok(());
    }

    let sub = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    if sub == "status" || msg.content.to_lowercase().contains("stat") {
        let ready = state.music.spotify.is_ready().await;
        let embed = CreateEmbed::new()
            .title("🟢 Status Spotstream (Spotify Direct)")
            .color(if ready { 0x1DB954 } else { 0xE74C3C })
            .field(
                "Status",
                if ready {
                    "✅ Terautentikasi & Siap Stream (320kbps)"
                } else {
                    "❌ Belum Terautentikasi"
                },
                true,
            )
            .field(
                "Cache Dir",
                format!("`{}`", state.music.spotify.cache_dir.display()),
                false,
            )
            .timestamp(Timestamp::now());
        msg.channel_id
            .send_message(&ctx.http, CreateMessage::new().embed(embed))
            .await?;
        return Ok(());
    }

    msg.reply(&ctx.http, "⏳ Menghubungi Spotify untuk meminta kode pairing...")
        .await?;
    let auth_data = match state.music.spotify.request_device_pairing().await {
        Ok(d) => d,
        Err(e) => {
            msg.reply(&ctx.http, format!("Gagal memulai pairing Spotify: {e}"))
                .await?;
            return Ok(());
        }
    };

    let pair_url = auth_data
        .verification_uri_complete
        .clone()
        .unwrap_or_else(|| format!("{}?code={}", auth_data.verification_uri, auth_data.user_code));

    let embed = CreateEmbed::new()
        .title("🔐 Otorisasi Spotify Premium (RFC 8628)")
        .color(0x1DB954)
        .description(format!(
            "Buka link di bawah ini, login dengan akun Spotify Premium kamu, lalu klik **Setuju / Approve**.\n\n\
🔑 **Kode:** `{}`\n\
🔗 **URL:** [{pair_url}]({pair_url})",
            auth_data.user_code
        ))
        .footer(serenity::all::CreateEmbedFooter::new(format!(
            "Kode kedaluwarsa dalam {} menit",
            (auth_data.expires_in as f64 / 60.0).round() as u64
        )))
        .timestamp(Timestamp::now());

    let row = CreateActionRow::Buttons(vec![
        CreateButton::new_link(&pair_url).label("Buka Halaman Pairing"),
    ]);

    let prompt_msg = msg
        .channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new().embed(embed).components(vec![row]),
        )
        .await?;

    let state_poll = Arc::clone(state);
    let http_poll = ctx.http.clone();
    let device_code = auth_data.device_code;
    let expires_in = auth_data.expires_in;
    let interval = auth_data.interval;
    tokio::spawn(async move {
        match state_poll
            .music
            .spotify
            .poll_device_pairing(&device_code, expires_in, interval)
            .await
        {
            Ok(()) => {
                let ok_embed = CreateEmbed::new()
                    .title("✅ Spotify Premium Terhubung!")
                    .color(0x1DB954)
                    .description("Sesi Spotify berhasil disimpan. Semua link Spotify sekarang akan di-stream langsung secara instan (320kbps).")
                    .timestamp(Timestamp::now());
                let _ = prompt_msg
                    .channel_id
                    .send_message(
                        &http_poll,
                        CreateMessage::new()
                            .reference_message(&prompt_msg)
                            .embed(ok_embed),
                    )
                    .await;
            }
            Err(e) => {
                let _ = prompt_msg
                    .reply(
                        &http_poll,
                        format!("⚠️ Otorisasi Spotify gagal atau kedaluwarsa: {e}"),
                    )
                    .await;
            }
        }
    });

    Ok(())
}
