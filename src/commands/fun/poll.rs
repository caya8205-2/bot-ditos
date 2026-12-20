use std::sync::Arc;
use std::time::Duration;

use serenity::all::{Context, Message, ReactionType};

use crate::features::helpers::save_to_channel_history;
use crate::features::reminders::parse_duration_ms;
use crate::state::AppState;

const NUMBER_EMOJIS: &[&str] = &["1️⃣", "2️⃣", "3️⃣", "4️⃣", "5️⃣", "6️⃣", "7️⃣", "8️⃣", "9️⃣", "🔟"];

pub async fn execute(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    prefix: &str,
) -> anyhow::Result<()> {
    let without_prefix = msg.content.get(prefix.len()..).unwrap_or("").trim();
    let after_cmd = without_prefix
        .split_once(char::is_whitespace)
        .map(|(_, rest)| rest.trim())
        .unwrap_or("");
    if after_cmd.is_empty() {
        msg.reply(
            &ctx.http,
            "Contoh pakai: d!poll 1m; Enaknya ngapain?; Tidur; Ngoding; Main game",
        )
        .await?;
        return Ok(());
    }

    let parts: Vec<String> = after_cmd
        .split(';')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        msg.reply(&ctx.http, "Kasih pertanyaan dong.").await?;
        return Ok(());
    }

    let (duration_ms, q_idx) = if parts.len() > 1 {
        if let Some(ms) = parse_duration_ms(&parts[0]) {
            (ms, 1)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    let question = parts[q_idx].clone();
    let options: Vec<String> = parts[q_idx + 1..].to_vec();

    if options.is_empty() {
        let body = format!("📊 **Poll:** {question}\nReact to vote: 👍 / 👎");
        let sent = msg.channel_id.say(&ctx.http, &body).await?;
        let _ = sent.react(&ctx.http, ReactionType::Unicode("👍".into())).await;
        let _ = sent.react(&ctx.http, ReactionType::Unicode("👎".into())).await;
        save_to_channel_history(state, msg.channel_id, body, "Bot Ditos", "assistant", None);

        if duration_ms > 0 {
            let ctx = ctx.clone();
            let state = Arc::clone(state);
            let ch = msg.channel_id;
            let mid = sent.id;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(duration_ms as u64)).await;
                if let Ok(fresh) = ch.message(&ctx.http, mid).await {
                    let count_for = |emoji: &str| -> u64 {
                        fresh
                            .reactions
                            .iter()
                            .find(|r| matches!(&r.reaction_type, ReactionType::Unicode(u) if u == emoji))
                            .map(|r| r.count.saturating_sub(1))
                            .unwrap_or(0)
                    };
                    let result = format!(
                        "📣 Poll ended: **{question}**\n👍: {}  👎: {}",
                        count_for("👍"),
                        count_for("👎")
                    );
                    let _ = ch.say(&ctx.http, &result).await;
                    save_to_channel_history(&state, ch, result, "Bot Ditos", "assistant", None);
                }
            });
        }
        return Ok(());
    }

    if options.len() > 10 {
        msg.reply(&ctx.http, "Maks 10 opsi aja ya.").await?;
        return Ok(());
    }

    let mut body = format!("📊 **Poll:** {question}\n\n");
    for (i, o) in options.iter().enumerate() {
        body.push_str(&format!("{} {o}\n", NUMBER_EMOJIS[i]));
    }
    if duration_ms > 0 {
        body.push_str(&format!("\n⏱ Poll akan berakhir dalam {}s", duration_ms / 1000));
    }
    let sent = msg.channel_id.say(&ctx.http, &body).await?;
    save_to_channel_history(state, msg.channel_id, body, "Bot Ditos", "assistant", None);
    for emoji in NUMBER_EMOJIS.iter().take(options.len()) {
        let _ = sent
            .react(&ctx.http, ReactionType::Unicode((*emoji).into()))
            .await;
    }

    if duration_ms > 0 {
        let ctx = ctx.clone();
        let state = Arc::clone(state);
        let ch = msg.channel_id;
        let mid = sent.id;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(duration_ms as u64)).await;
            if let Ok(fresh) = ch.message(&ctx.http, mid).await {
                let counts: Vec<u64> = (0..options.len())
                    .map(|i| {
                        let em = NUMBER_EMOJIS[i];
                        fresh
                            .reactions
                            .iter()
                            .find(|r| matches!(&r.reaction_type, ReactionType::Unicode(u) if u == em))
                            .map(|r| r.count.saturating_sub(1))
                            .unwrap_or(0)
                    })
                    .collect();
                let max = counts.iter().copied().max().unwrap_or(0);
                let winners: Vec<String> = counts
                    .iter()
                    .enumerate()
                    .filter(|(_, &c)| c == max)
                    .map(|(i, c)| format!("{}. {} ({c})", i + 1, options[i]))
                    .collect();
                let winner_txt = if winners.is_empty() {
                    "No votes cast.".into()
                } else {
                    winners.join("\n")
                };
                let result = format!("📣 Poll ended: **{question}**\n\nWinner(s):\n{winner_txt}");
                let _ = ch.say(&ctx.http, &result).await;
                save_to_channel_history(&state, ch, result, "Bot Ditos", "assistant", None);
            }
        });
    }
    Ok(())
}
