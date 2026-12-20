use serde_json::json;
use serenity::all::{Context, Message};

use crate::features::helpers::reply_and_save;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    prefix: &str,
) -> anyhow::Result<()> {
    let full = msg.content.get(prefix.len()..).unwrap_or("").trim();
    let lower = full.to_lowercase();
    let cmd_len = if lower.starts_with("pilih") {
        "pilih".len()
    } else {
        "choice".len()
    };
    let after = full.get(cmd_len..).unwrap_or("").trim();
    if after.is_empty() {
        msg.reply(
            &ctx.http,
            "Kasih pilihan dong.\nContoh:\n```d!choice\ntidur\nngoding 8 jam\nscroll tiktok```",
        )
        .await?;
        return Ok(());
    }
    let options: Vec<&str> = after
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if options.len() < 2 {
        msg.reply(
            &ctx.http,
            "Minimal kasih 2 pilihan lah, gimana gwe mau milih kalo cuma 1",
        )
        .await?;
        return Ok(());
    }
    let list_text = options
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{}. {o}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");

    let res = state
        .llm
        .call_with_fallback(|_| {
            json!({
                "messages": [
                    {
                        "role": "system",
                        "content": "Kamu adalah bot Discord bernama Ditos. Gaya bicara santai, campur Indonesia dan sedikit English, ringkas, tidak memakai emoji. Pake gue/lo, jangan campur aku/kamu."
                    },
                    {
                        "role": "user",
                        "content": format!("Gue lagi bingung milih salah satu dari pilihan ini:\n{list_text}\n\nPilih satu yang paling cocok buat gue sekarang, terus jelasin singkat kenapa.")
                    }
                ],
                "temperature": 0.8,
                "max_tokens": 450
            })
        })
        .await;

    match res {
        Ok(r) => {
            let reply = r.content.unwrap_or_default();
            if reply.is_empty() {
                msg.reply(&ctx.http, "Ai-nya lagi bengong, coba ulangi lagi pilihan lu barusan.")
                    .await?;
            } else {
                reply_and_save(
                    ctx,
                    state,
                    msg,
                    format!("**🎲 Pilihan gwej:**\n{reply}\n\n```{list_text}```"),
                )
                .await?;
            }
        }
        Err(_) => {
            msg.reply(&ctx.http, "Ai-nya lagi error pas milih pilihan, coba lagi bentar lagi ya.")
                .await?;
        }
    }
    Ok(())
}
