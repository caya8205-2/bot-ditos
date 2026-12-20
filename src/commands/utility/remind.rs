use std::sync::Arc;

use rand::Rng;
use serenity::all::{Context, Message};

use crate::db::{now_ms, ReminderEntry};
use crate::features::helpers::reply_and_save;
use crate::features::reminders::{cancel_reminder, parse_duration_ms, schedule_reminder, MAX_DELAY_MS};
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    args: &[String],
    prefix: &str,
) -> anyhow::Result<()> {
    let user_id = msg.author.id.get().to_string();
    let action = args.first().map(|s| s.to_lowercase()).unwrap_or_default();

    if action == "list" || action == "ls" {
        let list = state.db.list_user_reminders(&user_id);
        if list.is_empty() {
            msg.reply(&ctx.http, "Lu ga punya reminder aktif.").await?;
            return Ok(());
        }
        let now = now_ms();
        let lines = list
            .iter()
            .map(|r| {
                let rem_s = ((r.remind_at - now) as f64 / 1000.0).ceil().max(0.0) as i64;
                format!("• [{}] in {rem_s}s", r.text)
            })
            .collect::<Vec<_>>()
            .join("\n");
        let ids = list
            .iter()
            .map(|r| format!("• {} → {}", r.id, r.text))
            .collect::<Vec<_>>()
            .join("\n");
        msg.reply(&ctx.http, format!("Reminders List:\n{lines}\n\nId:\n{ids}"))
            .await?;
        return Ok(());
    }

    if matches!(action.as_str(), "cancel" | "del" | "rm") {
        let Some(id) = args.get(1) else {
            msg.reply(&ctx.http, "Cara pakai: d!remind cancel <id>")
                .await?;
            return Ok(());
        };
        match cancel_reminder(state, id, &user_id) {
            Some(removed) => {
                msg.reply(&ctx.http, format!("Reminder dibatalkan: {}", removed.text))
                    .await?;
            }
            None => {
                msg.reply(&ctx.http, "Gak nemu reminder dengan id itu.")
                    .await?;
            }
        }
        return Ok(());
    }

    let mut time_token = args.first().cloned().unwrap_or_default();
    let mut text_parts: Vec<String> = args.iter().skip(1).cloned().collect();
    if time_token.eq_ignore_ascii_case("in") {
        time_token = args.get(1).cloned().unwrap_or_default();
        text_parts = args.iter().skip(2).cloned().collect();
    }

    let without_prefix = msg.content.get(prefix.len()..).unwrap_or("").trim();
    let joined = without_prefix
        .split_once(char::is_whitespace)
        .map(|(_, rest)| rest.trim())
        .unwrap_or("");
    if joined.contains(';') {
        let parts: Vec<&str> = joined.split(';').map(str::trim).collect();
        if parts.len() >= 2 {
            time_token = parts[0].split_whitespace().next().unwrap_or("").to_string();
            text_parts = vec![parts[1..].join("; ")];
        }
    }

    if time_token.is_empty() || text_parts.is_empty() {
        msg.reply(
            &ctx.http,
            "Cara pakai: `d!remind 10m Hentikan kerja` atau `d!remind in 2h ; meeting` atau `d!remind list` `d!remind cancel <id>`",
        )
        .await?;
        return Ok(());
    }

    let Some(ms) = parse_duration_ms(&time_token) else {
        msg.reply(&ctx.http, "Format waktu gak valid. Contoh: 10s 5m 2h 1d")
            .await?;
        return Ok(());
    };
    if ms <= 0 {
        msg.reply(&ctx.http, "Waktu harus lebih besar dari 0.").await?;
        return Ok(());
    }
    if ms > MAX_DELAY_MS {
        msg.reply(&ctx.http, "Durasi terlalu panjang (max ~24 hari).")
            .await?;
        return Ok(());
    }
    let text = text_parts.join(" ").trim().to_string();
    if text.is_empty() {
        msg.reply(&ctx.http, "Kasih pesan yang mau diingat juga.").await?;
        return Ok(());
    }

    let now = now_ms();
    let rand_suffix: u16 = rand::thread_rng().gen();
    let entry = ReminderEntry {
        id: format!("{now:x}{rand_suffix:04x}"),
        user_id,
        channel_id: msg.channel_id.get().to_string(),
        text: text.clone(),
        remind_at: now + ms,
        created_at: now,
    };
    state.db.insert_reminder(&entry)?;
    schedule_reminder(ctx.clone(), Arc::clone(state), entry);

    reply_and_save(
        ctx,
        state,
        msg,
        format!("Oke, gue bakal ingetin luwh dalam {time_token} tentang: **{text}**"),
    )
    .await?;
    Ok(())
}
