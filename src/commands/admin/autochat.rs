use serenity::all::{Context, Message};

use crate::config::OWNER_ID;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let action = args.first().map(|s| s.to_lowercase());
    let sub = args.get(1).map(|s| s.to_lowercase());

    if action.is_none() || action.as_deref() == Some("status") {
        let cfg = state.auto_chat_config.read().unwrap().clone();
        let status = if cfg.enabled { "🟢 **ON**" } else { "🔴 **OFF**" };
        let idle = if cfg.idle_chat.enabled {
            "✅ Enabled"
        } else {
            "❌ Disabled"
        };
        msg.reply(
            &ctx.http,
            format!(
                "**🤖 Auto-Chat Status**\n\n\
Status: {status}\n\
Reply Chance: {}%\n\
Min Messages Between: {}\n\
Cooldown: {} menit\n\
Idle Chat: {idle}\n\n\
Commands:\n\
`d!autochat on` - Enable auto-chat\n\
`d!autochat off` - Disable auto-chat\n\
`d!autochat idle [on|off]` - Toggle idle chat saat sepi\n\
`d!autochat config` - Show detailed config",
                cfg.reply_chance,
                cfg.min_messages_between_replies,
                cfg.reply_cooldown_ms as f64 / 60_000.0
            ),
        )
        .await?;
        return Ok(());
    }

    if msg.author.id.get() != OWNER_ID {
        msg.reply(&ctx.http, "Cuma owner yang bisa ubah setting auto-chat")
            .await?;
        return Ok(());
    }

    match action.as_deref() {
        Some("on") => {
            state.auto_chat_config.write().unwrap().enabled = true;
            msg.reply(
                &ctx.http,
                "✅ Auto-chat **diaktifkan**. Bot sekarang bisa nimbrung obrolan!",
            )
            .await?;
        }
        Some("off") => {
            state.auto_chat_config.write().unwrap().enabled = false;
            msg.reply(
                &ctx.http,
                "🔴 Auto-chat **dimatikan**. Bot bakal diem aja kecuali dipanggil.",
            )
            .await?;
        }
        Some("idle") => {
            let reply = {
                let mut cfg = state.auto_chat_config.write().unwrap();
                match sub.as_deref() {
                    Some("on") => {
                        cfg.idle_chat.enabled = true;
                        "✅ Idle-chat **diaktifkan**. Bot bakal nyentil kalau channel sepi!"
                    }
                    Some("off") => {
                        cfg.idle_chat.enabled = false;
                        "🔴 Idle-chat **dimatikan**."
                    }
                    _ => {
                        cfg.idle_chat.enabled = !cfg.idle_chat.enabled;
                        if cfg.idle_chat.enabled {
                            "ℹ️ Idle-chat sekarang **diaktifkan**."
                        } else {
                            "ℹ️ Idle-chat sekarang **dimatikan**."
                        }
                    }
                }
            };
            msg.reply(&ctx.http, reply).await?;
        }
        Some("config") => {
            let pretty = {
                let cfg = state.auto_chat_config.read().unwrap();
                serde_json::to_string_pretty(&*cfg).unwrap_or_default()
            };
            msg.reply(
                &ctx.http,
                format!("**⚙️ Auto-Chat Configuration**\n\n```json\n{pretty}\n```"),
            )
            .await?;
        }
        _ => {
            msg.reply(
                &ctx.http,
                "Usage: `d!autochat [on|off|idle [on|off]|status|config]`",
            )
            .await?;
        }
    }
    Ok(())
}
