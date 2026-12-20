use serde_json::json;
use serenity::all::{Context, Message};

use crate::features::helpers::{reply_and_save, search_web};
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let query = args.join(" ").trim().to_string();
    if query.is_empty() {
        msg.reply(
            &ctx.http,
            "Mau nanya apa ke Google? Contoh:\n`d!g berita teknologi hari ini`",
        )
        .await?;
        return Ok(());
    }
    msg.channel_id
        .say(&ctx.http, "Bentar, gwe cek Google dulu...")
        .await?;
    let results = search_web(&state.http, &query).await;
    if results.is_empty() {
        msg.reply(
            &ctx.http,
            "Gak nemu apa-apa dari Google, coba kata kunci lain.",
        )
        .await?;
        return Ok(());
    }
    let web_ctx = results
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{}. {}\n{}\n{}", i + 1, r.title, r.snippet, r.link))
        .collect::<Vec<_>>()
        .join("\n\n");

    let res = state
        .llm
        .call_with_fallback(|_| {
            json!({
                "messages": [
                    {
                        "role": "system",
                        "content": "Kamu adalah bot Discord bernama Ditos. Santai, campur Indo + English, ringkas, pake gue/lo. Jawab pertanyaan user berdasarkan hasil pencarian web yang diberikan. Kalau infonya kurang, bilang jujur gak yakin."
                    },
                    {
                        "role": "user",
                        "content": format!("Pertanyaan user: {query}\n\nBerikut hasil pencarian web (Google):\n{web_ctx}")
                    }
                ],
                "temperature": 0.4,
                "max_tokens": 300
            })
        })
        .await;

    match res {
        Ok(r) => {
            let answer = r.content.unwrap_or_default();
            if answer.is_empty() {
                msg.reply(&ctx.http, "Ai-nya lagi bengong habis baca Google, coba tanya lagi bentar.")
                    .await?;
                return Ok(());
            }
            let sumber = results
                .iter()
                .enumerate()
                .map(|(i, r)| format!("{}. {}\n   Sumber: <{}>", i + 1, r.title, r.link))
                .collect::<Vec<_>>()
                .join("\n");
            reply_and_save(
                ctx,
                state,
                msg,
                format!("**🔍 Jawaban (pakai Google + ai):**\n{answer}\n\n**Sumber singkat:**\n{sumber}"),
            )
            .await?;
        }
        Err(_) => {
            msg.reply(&ctx.http, "Lagi gak bisa nyambung ke Google, coba lagi nanti.")
                .await?;
        }
    }
    Ok(())
}
