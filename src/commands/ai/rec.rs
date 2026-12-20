use serenity::all::{Context, Message};

use crate::features::helpers::chunk_lines;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let scope = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    let is_global = scope == "global" || scope == "g";
    let user_id = if is_global {
        "global".to_string()
    } else {
        msg.author.id.get().to_string()
    };

    let Some(mem) = state.db.get_user_memory(&user_id) else {
        let reply = if is_global {
            "Belum ada global memory yang di save. Coba pake `d!rem global <teks>` dulu."
        } else {
            "Belum ada memory yang di save. Coba pake `d!remember/d!rem` dulu."
        };
        msg.reply(&ctx.http, reply).await?;
        return Ok(());
    };
    if mem.notes.is_empty() {
        msg.reply(&ctx.http, "Belum ada memory yang di save.").await?;
        return Ok(());
    }

    let header = if is_global {
        "Global memory yang gwe inget (berlaku buat semua user):\n".to_string()
    } else {
        format!("Yang gwe inget tentang lu ({}):\n", msg.author.tag())
    };
    let lines: Vec<String> = mem
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| format!("**{}.** {} (update: {})", i + 1, n.note, n.updated_at))
        .collect();
    let full = format!("{header}{}", lines.join("\n"));
    let chunks = chunk_lines(&full, 1900);
    if let Some((first, rest)) = chunks.split_first() {
        msg.reply(&ctx.http, first).await?;
        for c in rest {
            msg.channel_id.say(&ctx.http, c).await?;
        }
    }
    Ok(())
}
