use serenity::all::{Context, Message};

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
    let arg = if is_global {
        args.get(1).map(|s| s.to_lowercase())
    } else {
        args.first().map(|s| s.to_lowercase())
    };

    let Some(mut mem) = state.db.get_user_memory(&user_id) else {
        let reply = if is_global {
            "Gwe gak punya global memory apa-apa, jadi gak ada yang bisa dihapus."
        } else {
            "Gwe gak inget apa-apa tentang lu, jadi gak ada yang bisa dihapus."
        };
        msg.reply(&ctx.http, reply).await?;
        return Ok(());
    };

    if arg.as_deref() == Some("all") {
        state.db.delete_user_memory(&user_id)?;
        let reply = if is_global {
            "Semua global memory udah gwe hapus. 🧹"
        } else {
            "Semua memory tentang lu udah gue hapus. 🧹"
        };
        msg.reply(&ctx.http, reply).await?;
        return Ok(());
    }

    let idx = arg
        .as_deref()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    if idx == 0 || idx > mem.notes.len() {
        let reply = if is_global {
            format!(
                "Pilih global memory nomor berapa yang mau dihapus (1-{}), atau pake:\n`d!forg global all` buat hapus semua global memory.",
                mem.notes.len()
            )
        } else {
            format!(
                "Pilih memory nomor berapa yang mau dihapus (1-{}), atau pake:\n`d!forget all` buat hapus semuanya.",
                mem.notes.len()
            )
        };
        msg.reply(&ctx.http, reply).await?;
        return Ok(());
    }

    let removed = mem.notes.remove(idx - 1);
    if mem.notes.is_empty() {
        state.db.delete_user_memory(&user_id)?;
    } else {
        let username = if is_global { "GLOBAL" } else { &mem.username };
        state.db.save_user_memory(&user_id, username, &mem.notes)?;
    }

    msg.reply(
        &ctx.http,
        format!(
            "Oke, {}memory nomor {idx} udah gwe hapus:\n> {}",
            if is_global { "global " } else { "" },
            removed.note
        ),
    )
    .await?;
    Ok(())
}
