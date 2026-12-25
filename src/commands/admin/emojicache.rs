use serenity::all::{Context, Message};

use crate::config::OWNER_ID;
use crate::features::helpers::send_long_reply;
use crate::features::message_context::extract_custom_emojis;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let action = args.first().map(|s| s.to_lowercase());

    if action.is_none() || matches!(action.as_deref(), Some("list" | "ls")) {
        let rows = state.db.list_emoji_cache();
        if rows.is_empty() {
            msg.reply(&ctx.http, "Cache emoji masih kosong.").await?;
            return Ok(());
        }
        let mut lines = vec![format!("**Cache Custom Emoji ({})**", rows.len())];
        for row in rows {
            let tag = if row.animated {
                format!("<a:{}:{}>", row.name, row.emoji_id)
            } else {
                format!("<:{}:{}>", row.name, row.emoji_id)
            };
            lines.push(format!("- {tag} (`{}`) — {}", row.name, row.description));
        }
        send_long_reply(ctx, msg, &lines.join("\n")).await?;
        return Ok(());
    }

    if msg.author.id.get() != OWNER_ID {
        msg.reply(&ctx.http, "Cuma owner yang bisa ubah cache emoji.")
            .await?;
        return Ok(());
    }

    match action.as_deref() {
        Some("clear" | "reset" | "del" | "rm") => match args.get(1) {
            None => {
                let n = state.db.clear_emoji_cache();
                msg.reply(&ctx.http, format!("✅ Cache emoji dikosongkan ({n} dihapus)."))
                    .await?;
            }
            Some(s) if s.eq_ignore_ascii_case("all") => {
                let n = state.db.clear_emoji_cache();
                msg.reply(&ctx.http, format!("✅ Cache emoji dikosongkan ({n} dihapus)."))
                    .await?;
            }
            Some(raw) => {
                let key = extract_custom_emojis(raw)
                    .into_iter()
                    .next()
                    .map(|e| e.id)
                    .unwrap_or_else(|| raw.trim_matches(':').to_string());
                let n = state.db.delete_emoji_cache(&key);
                if n > 0 {
                    msg.reply(
                        &ctx.http,
                        format!("✅ Dihapus dari cache emoji: `{key}` ({n} entri)."),
                    )
                    .await?;
                } else {
                    msg.reply(&ctx.http, format!("Emoji `{key}` tidak ketemu di cache."))
                        .await?;
                }
            }
        },
        Some("set") => {
            let emoji = args
                .get(1)
                .and_then(|s| extract_custom_emojis(s).into_iter().next());
            let desc = if args.len() >= 3 {
                args[2..].join(" ").trim().to_string()
            } else {
                String::new()
            };
            let Some(e) = emoji.filter(|_| !desc.is_empty()) else {
                msg.reply(
                    &ctx.http,
                    "Format: `d!emojicache set <:nama:id> <deskripsi>`",
                )
                .await?;
                return Ok(());
            };
            state
                .db
                .upsert_emoji_description(&e.id, &e.name, e.animated, &desc);
            msg.reply(
                &ctx.http,
                format!("✅ Cache emoji diperbarui: {} — {desc}", e.raw_tag()),
            )
            .await?;
        }
        _ => {
            msg.reply(
                &ctx.http,
                "Subcommand: `list`, `clear [emoji|nama|id|all]`, `set <:nama:id> <deskripsi>`",
            )
            .await?;
        }
    }

    Ok(())
}
