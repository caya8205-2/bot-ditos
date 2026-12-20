use std::sync::{Arc, OnceLock};

use rand::Rng;
use regex::Regex;
use serenity::all::{Context, Message};

use crate::commands;
use crate::db::now_ms;
use crate::features::auto_chat::{schedule_auto_reply, should_bot_reply};
use crate::features::helpers::{
    get_level_from_xp, is_trivia_correct, reply_and_save, report_error_to_discord,
    save_to_channel_history,
};
use crate::features::message_context::{build_history_meta, resolve_referenced_message};
use crate::logger::{format_log_timestamp, log_info};
use crate::state::AppState;

const ALLOWED_BOT_ID: u64 = 1_446_128_162_764_230_777;

fn strip_discord_subtext(content: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:\s*-#[^\n]*[\r\n]*)+").unwrap())
        .replace(content, "")
        .trim()
        .to_string()
}

pub async fn handle(ctx: Context, state: Arc<AppState>, msg: Message) {
    let is_allowed_bot = matches!(msg.author.name.as_str(), "Bot Ditos" | "Kumarine")
        || msg.author.id.get() == ALLOWED_BOT_ID;
    if msg.author.bot && !is_allowed_bot {
        return;
    }

    if !msg.content.is_empty() {
        log_info(format!(
            "[{}] Message from {}: {}",
            format_log_timestamp(),
            msg.author.name,
            msg.content
        ));
    }

    let bot_id = *state.bot_user_id.read().unwrap();
    if bot_id == Some(msg.author.id) {
        return;
    }
    let Some(guild_id) = msg.guild_id else {
        return;
    };

    let channel_id = msg.channel_id;
    state.last_user_activity.insert(channel_id, now_ms());

    if !msg.author.bot {
        let mut entry = state.bot_activity.entry(channel_id).or_default();
        entry.message_count += 1;
    }

    let clean_content = strip_discord_subtext(&msg.content);

    // Active trivia listener
    if let Some(trivia_ref) = state.active_trivia.get(&channel_id) {
        let correct = is_trivia_correct(&clean_content.to_lowercase(), &trivia_ref.answer);
        drop(trivia_ref);
        if correct {
            if let Some((_, trivia)) = state.active_trivia.remove(&channel_id) {
                trivia.hint_handle.abort();
                trivia.timeout_handle.abort();
                let reward_xp: i64 = rand::thread_rng().gen_range(5..=12);
                let updated = state.db.award_trivia_xp(
                    &msg.author.id.get().to_string(),
                    &msg.author.name,
                    reward_xp,
                );
                let level = get_level_from_xp(updated.xp);
                let _ = channel_id
                    .say(
                        &ctx.http,
                        format!(
                            "🏆 **{} menjawab benar!**\n+{reward_xp} XP | Total XP: {} | Level: {level}",
                            msg.author.name, updated.xp
                        ),
                    )
                    .await;
                let elapsed = (now_ms() - trivia.start_time_ms) as f64 / 1000.0;
                let _ = reply_and_save(
                    &ctx,
                    &state,
                    &msg,
                    format!(
                        "🎉 **BENAR!**\nJawaban: **{}**\nWaktu: {elapsed:.1} detik\n\nGG {}! 🔥",
                        trivia.answer,
                        msg.author.tag()
                    ),
                )
                .await;
                return;
            }
        }
    }

    if !clean_content.to_lowercase().starts_with("d!") && (!msg.author.bot || is_allowed_bot) {
        let role = if msg.author.bot { "assistant" } else { "user" };
        let referenced = if msg.message_reference.is_some() {
            resolve_referenced_message(&ctx, &msg).await
        } else {
            None
        };
        let meta = build_history_meta(&msg, referenced.as_ref());
        save_to_channel_history(
            &state,
            channel_id,
            &clean_content,
            &msg.author.name,
            role,
            Some(meta),
        );
    }

    if msg.author.bot && !is_allowed_bot {
        return;
    }

    let prefix = state.db.get_prefix(Some(guild_id.get()));
    let lower_clean = clean_content.to_lowercase();
    let lower_prefix = prefix.to_lowercase();

    // Direct @mention or reply to bot invokes chat command without prefix.
    if !lower_clean.starts_with(&lower_prefix) {
        let is_direct_mention = bot_id.is_some_and(|id| msg.mentions.iter().any(|u| u.id == id));
        let mut is_direct_reply = false;
        if msg.message_reference.is_some() {
            if let Some(referenced) = resolve_referenced_message(&ctx, &msg).await {
                if bot_id == Some(referenced.author.id) {
                    is_direct_reply = true;
                }
            }
        }
        if is_direct_mention || is_direct_reply {
            let mut prompt_text = clean_content.clone();
            if let Some(id) = bot_id {
                prompt_text = prompt_text
                    .replace(&format!("<@{}>", id.get()), "")
                    .replace(&format!("<@!{}>", id.get()), "")
                    .trim()
                    .to_string();
            }
            let args: Vec<String> = prompt_text
                .split_whitespace()
                .map(String::from)
                .collect();
            if let Err(e) = commands::ai::chat::execute(&ctx, &state, &msg, &args).await {
                eprintln!("[Chat] mention/reply error: {e}");
                report_error_to_discord(&ctx, &e.to_string()).await;
            }
            return;
        }
    }

    if lower_clean.starts_with(&lower_prefix) {
        let after = clean_content[prefix.len()..].trim();
        let mut parts = after.split_whitespace();
        let Some(cmd_name) = parts.next().map(|s| s.to_lowercase()) else {
            return;
        };
        let args: Vec<String> = parts.map(String::from).collect();

        if !commands::dispatch(&ctx, &state, &msg, &cmd_name, &args, &prefix).await {
            let _ = msg
                .reply(
                    &ctx.http,
                    "Salah command luwh, coba `d!help` buat liat list command gwej",
                )
                .await;
        }
        return;
    }

    if should_bot_reply(&ctx, &state, &msg, &clean_content) {
        schedule_auto_reply(ctx, state, msg, clean_content);
    }
}
