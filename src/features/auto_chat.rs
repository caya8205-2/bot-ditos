use std::sync::Arc;
use std::time::Duration;

use rand::Rng;
use serde_json::{json, Value};
use serenity::all::{ChannelId, Context, Message};

use crate::db::now_ms;
use crate::features::helpers::{
    extract_reaction_and_clean_reply, guild_emojis_snapshot, save_to_channel_history,
};
use crate::features::message_context::{
    build_emoji_context, build_image_context, build_video_context, collect_image_candidates,
    detect_conversation_tone, filter_channel_history, format_history_lines, get_message_image_urls,
    get_video_attachments, render_image_parts, render_video_parts, resolve_message_with_embeds,
    resolve_referenced_message, VideoCandidate,
};
use crate::llm::prompt_builder::prepare_prompt_messages;
use crate::llm::thinking::is_thinking_unavoidable;
use crate::logger::format_id_datetime_now;
use crate::state::{AppState, BotActivity, PendingBurst};

fn channel_label(
    ctx: &Context,
    guild_id: Option<serenity::all::GuildId>,
    channel_id: ChannelId,
) -> String {
    guild_id
        .and_then(|gid| {
            ctx.cache
                .guild(gid)
                .and_then(|g| g.channels.get(&channel_id).map(|c| c.name.clone()))
        })
        .unwrap_or_else(|| channel_id.get().to_string())
}

pub fn should_bot_reply(ctx: &Context, state: &AppState, msg: &Message, text_content: &str) -> bool {
    let cfg = state.auto_chat_config.read().unwrap().clone();
    if !cfg.enabled {
        return false;
    }
    let channel_id = msg.channel_id;
    let channel_id_str = channel_id.get().to_string();
    if cfg.blacklisted_channels.iter().any(|b| b == &channel_id_str) {
        return false;
    }
    if msg.author.bot {
        return false;
    }
    let ch_label = channel_label(ctx, msg.guild_id, channel_id);
    if state.auto_chat_in_flight.contains(&channel_id) {
        println!("[AutoChat] [{ch_label}] Skip: masih generate balasan sebelumnya");
        return false;
    }
    let now = now_ms();
    let activity = state
        .bot_activity
        .get(&channel_id)
        .map(|v| v.clone())
        .unwrap_or_default();
    if activity.last_message > 0 && (now - activity.last_message) < cfg.reply_cooldown_ms as i64 {
        let remaining = ((cfg.reply_cooldown_ms as i64 - (now - activity.last_message)) + 999) / 1000;
        println!("[AutoChat] [{ch_label}] Skip: cooldown aktif ({remaining}s tersisa)");
        return false;
    }

    let bot_id = *state.bot_user_id.read().unwrap();
    if bot_id.is_some_and(|id| msg.mentions.iter().any(|u| u.id == id)) {
        return false;
    }

    let content_lower = text_content.to_lowercase();
    let matched_triggers: Vec<&str> = cfg
        .trigger_keywords
        .iter()
        .filter(|kw| content_lower.contains(&kw.to_lowercase()))
        .map(String::as_str)
        .collect();
    let has_trigger = !matched_triggers.is_empty();

    if !has_trigger && activity.message_count < cfg.min_messages_between_replies {
        println!(
            "[AutoChat] [{ch_label}] Skip: pesan baru {}/{} (belum ada trigger/mention)",
            activity.message_count, cfg.min_messages_between_replies
        );
        return false;
    }

    let mut chance = cfg.reply_chance;
    if has_trigger {
        chance = (chance * 2.5).min(80.0);
    }
    if content_lower.contains('?') {
        chance = (chance * 1.3).min(70.0);
    }
    if msg.content.len() > 100 {
        chance = (chance * 1.2).min(65.0);
    }

    let raw_history = state
        .channel_history
        .get(&channel_id)
        .map(|h| h.clone())
        .unwrap_or_default();
    let filtered = filter_channel_history(&raw_history);
    let recent: Vec<_> = filtered.iter().rev().take(5).rev().collect();

    let mut consecutive = 0usize;
    for m in recent.iter().rev() {
        if m.username == msg.author.name {
            consecutive += 1;
        } else {
            break;
        }
    }
    if consecutive >= 5 {
        chance = (chance * 0.5).max(5.0);
    } else if consecutive >= 3 {
        chance = (chance * 0.8).max(8.0);
    }

    let mut tone_inputs: Vec<&str> = recent.iter().map(|m| m.content.as_str()).collect();
    tone_inputs.push(content_lower.as_str());
    let tone = detect_conversation_tone(&tone_inputs);
    if tone == "serious" {
        chance = (chance * 0.2).max(2.0);
    }

    let roll: f64 = rand::thread_rng().gen_range(0.0..100.0);
    let will_reply = roll < chance;
    let triggers_str = if has_trigger {
        matched_triggers.join(", ")
    } else {
        "none".to_string()
    };
    println!(
        "[AutoChat] [{ch_label}] MsgCount: {} | Triggers: {triggers_str} | Tone: {tone} | Chance: {chance:.1}% | Roll: {roll:.1}% | Reply: {}",
        activity.message_count,
        if will_reply { "YES" } else { "NO" }
    );
    will_reply
}

pub fn schedule_auto_reply(
    ctx: Context,
    state: Arc<AppState>,
    msg: Message,
    text_content: String,
) {
    let channel_id = msg.channel_id;
    let burst_ms = state.auto_chat_config.read().unwrap().burst_window_ms;

    let mut texts = if let Some((_, existing)) = state.pending_burst.remove(&channel_id) {
        existing.abort_handle.abort();
        existing.texts
    } else {
        Vec::new()
    };
    let incoming = text_content.trim().to_string();
    if !incoming.is_empty() {
        texts.push(incoming);
    }

    let ctx_task = ctx.clone();
    let state_task = Arc::clone(&state);
    let latest_msg = msg.clone();
    let merged_texts = texts.clone();
    let handle = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(burst_ms)).await;
        state_task.pending_burst.remove(&channel_id);

        if !state_task.auto_chat_in_flight.insert(channel_id) {
            let ch_label = channel_label(&ctx_task, latest_msg.guild_id, channel_id);
            println!("[AutoChat] [{ch_label}] Skip burst: channel masih in-flight");
            return;
        }
        state_task.bot_activity.insert(
            channel_id,
            BotActivity {
                last_message: now_ms(),
                message_count: 0,
            },
        );

        let merged = merged_texts.join("\n").trim().to_string();
        match generate_auto_reply(&ctx_task, &state_task, &latest_msg, &merged).await {
            Some(reply) => {
                match latest_msg.channel_id.say(&ctx_task.http, &reply).await {
                    Ok(_) => {
                        let bot_name = state_task.bot_username.read().unwrap().clone();
                        save_to_channel_history(&state_task, channel_id, reply, bot_name, "assistant", None);
                    }
                    Err(e) => {
                        eprintln!("[AutoChat] Gagal kirim auto-reply: {e}");
                    }
                }
            }
            None => {
                state_task.bot_activity.insert(
                    channel_id,
                    BotActivity {
                        last_message: 0,
                        message_count: 0,
                    },
                );
            }
        }
        state_task.auto_chat_in_flight.remove(&channel_id);
    });

    state.pending_burst.insert(
        channel_id,
        PendingBurst {
            texts,
            abort_handle: handle.abort_handle(),
        },
    );
}

pub async fn generate_auto_reply(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    user_text: &str,
) -> Option<String> {
    let channel_id = msg.channel_id;
    let local_time = format_id_datetime_now();

    let raw_history = state
        .channel_history
        .get(&channel_id)
        .map(|h| h.clone())
        .unwrap_or_default();
    let filtered = filter_channel_history(&raw_history);
    let recent: Vec<_> = filtered
        .iter()
        .skip(filtered.len().saturating_sub(8))
        .cloned()
        .collect();

    let referenced = resolve_referenced_message(ctx, msg).await;
    let resolved_msg = resolve_message_with_embeds(ctx, msg).await;
    let reply_context = referenced.as_ref().map(|r| {
        let body = if !r.content.trim().is_empty() {
            r.content.trim().chars().take(400).collect::<String>()
        } else if !get_message_image_urls(r).is_empty() {
            "[mengirim gambar]".into()
        } else {
            "[pesan kosong]".into()
        };
        format!(
            "\nPesan yang sedang dibalas oleh {} (dari {}):\n\"{body}\"\n",
            msg.author.name, r.author.name
        )
    });

    let context_prompt = if recent.is_empty() {
        "Belum ada obrolan sebelumnya.".to_string()
    } else {
        format_history_lines(&recent).join("\n")
    };

    let mut memory_context = String::new();
    if let Some(um) = state.db.get_user_memory(&msg.author.id.get().to_string()) {
        if !um.notes.is_empty() {
            memory_context.push_str(&format!("\nInfo tentang {}:\n", msg.author.name));
            for n in um.notes {
                memory_context.push_str(&format!("- {}\n", n.note));
            }
        }
    }
    if let Some(gm) = state.db.get_user_memory("global") {
        if !gm.notes.is_empty() {
            memory_context.push_str("\nInfo global server:\n");
            for n in gm.notes {
                memory_context.push_str(&format!("- {}\n", n.note));
            }
        }
    }

    let current_img_urls = get_message_image_urls(&resolved_msg);
    let ref_img_urls = referenced
        .as_ref()
        .map(get_message_image_urls)
        .unwrap_or_default();
    let history_mode = state.config.read().unwrap().data.vision.history_images.clone();

    let seen_images = state.seen_images_snapshot(channel_id);
    let img_cands = collect_image_candidates(
        &msg.author.name,
        &current_img_urls,
        referenced.as_ref().map(|r| r.author.name.as_str()),
        referenced.as_ref().map(|r| r.content.as_str()),
        &ref_img_urls,
        &recent,
        user_text,
        &history_mode,
        3,
        Some(&seen_images),
    );
    let img_entries = build_image_context(state, &img_cands).await;
    let img_parts = render_image_parts(&img_entries);

    let mut vid_cands: Vec<VideoCandidate> = get_video_attachments(&resolved_msg)
        .into_iter()
        .map(|a| VideoCandidate {
            url: a.url.clone(),
            filename: a.filename.clone(),
            label: format!("Video yang dikirim {} sekarang", msg.author.name),
        })
        .collect();
    if let Some(ref r) = referenced {
        for a in get_video_attachments(r) {
            vid_cands.push(VideoCandidate {
                url: a.url.clone(),
                filename: a.filename.clone(),
                label: format!("Video dari {} pada pesan yang direply", r.author.name),
            });
        }
    }
    let active_model = state.llm.get_active_chat_model_info().model;
    if !img_entries.is_empty() {
        let direct_vision = img_entries.iter().any(|e| e.data_url.is_some());
        println!(
            "[AutoChat] Menyertakan {} gambar ke prompt (model: {active_model}, vision: {direct_vision})",
            img_entries.len()
        );
    }
    let vid_entries = build_video_context(state, &vid_cands, &active_model).await;
    if !vid_entries.is_empty() {
        let modes = vid_entries
            .iter()
            .map(|v| v.inner.mode)
            .collect::<Vec<_>>()
            .join(",");
        println!(
            "[AutoChat] Menyertakan {} video (mode: {modes})",
            vid_entries.len()
        );
    }
    let vid_parts = render_video_parts(&vid_entries);

    let bot_id = *state.bot_user_id.read().unwrap();
    let (emoji_lines, emoji_new, emoji_hits) = build_emoji_context(
        state,
        user_text,
        referenced
            .as_ref()
            .filter(|r| bot_id != Some(r.author.id))
            .map(|r| r.content.as_str()),
        &recent,
    )
    .await;
    if !emoji_lines.is_empty() {
        println!(
            "[AutoChat] Menyertakan {} keterangan custom emoji (baru: {emoji_new}, cache: {emoji_hits})",
            emoji_lines.len()
        );
    }

    let mut media_descs = Vec::new();
    for e in &img_entries {
        if let Some(ref d) = e.description {
            media_descs.push(format!("{}: {d}", e.label));
        }
    }
    for e in &vid_entries {
        if let Some(ref d) = e.inner.description {
            media_descs.push(format!("{}: {d}", e.label));
        }
    }
    let mut user_text_with_media = if media_descs.is_empty() {
        user_text.to_string()
    } else {
        format!("{user_text}\n\n[Media:\n{}]", media_descs.join("\n"))
    };
    if !emoji_lines.is_empty() {
        user_text_with_media = format!(
            "{user_text_with_media}\n\n[Keterangan custom emoji di obrolan:\n{}]",
            emoji_lines.join("\n")
        );
    }

    let mut tone_inputs: Vec<&str> = recent.iter().map(|m| m.content.as_str()).collect();
    tone_inputs.push(user_text);
    let tone_instruction = if detect_conversation_tone(&tone_inputs) == "serious" {
        "Suasana obrolan terakhir terasa SERIUS atau sensitif. Turunkan nada bercanda: jangan nge-roast, jangan nyeletuk absurd, jangan nyolot. Tanggapi dengan empatik dan wajar, atau kalau memang tidak ada yang perlu ditambahkan, diam saja."
    } else {
        "Suasana obrolan terakhir santai. Kamu boleh nimbrung dengan nada biasa, tetap baca situasi sebelum nyeletuk."
    };

    let system_text = format!(
        "Waktu sekarang (dari PC user): {local_time}\n\
Kamu adalah Bot Ditos.\
{memory_context}\n\
Obrolan terakhir di channel:\n{context_prompt}"
    );
    let tone_msg = json!({
        "role": "system",
        "content": format!("Suasana obrolan saat ini: {tone_instruction}")
    });
    let reply_msg = reply_context.map(|rc| {
        json!({
            "role": "system",
            "content": rc.trim().to_string()
        })
    });
    let user_prompt_text = format!(
        "Ini pesan terbaru dari {}:\n\"{user_text_with_media}\"\n\nReply secara natural dan singkat.",
        msg.author.name
    );

    let completion = match state
        .llm
        .call_with_fallback(|bound| {
            let mut media_parts = Vec::new();
            if bound.supports_vision {
                media_parts.extend(img_parts.clone());
                for p in &vid_parts {
                    let kind = p.get("type").and_then(Value::as_str).unwrap_or("");
                    if (kind == "file" || kind == "video_url") && !bound.supports_video {
                        continue;
                    }
                    media_parts.push(p.clone());
                }
            }
            let effective_user = if media_parts.is_empty() {
                json!(user_prompt_text)
            } else {
                let mut arr = vec![json!({"type": "text", "text": user_prompt_text})];
                arr.extend(media_parts.clone());
                Value::Array(arr)
            };
            let (prepared, max_tokens) = {
                let cfg = state.config.read().unwrap();
                let mut raw = vec![
                    json!({"role": "system", "content": system_text}),
                    tone_msg.clone(),
                ];
                if let Some(ref rm) = reply_msg {
                    raw.push(rm.clone());
                }
                raw.push(json!({"role": "user", "content": effective_user}));
                let prep = prepare_prompt_messages(&raw, "auto-chat", &cfg);
                let big = !media_parts.is_empty()
                    || is_thinking_unavoidable(&state.llm.catalog, &cfg, &bound.model);
                (prep, if big { 1800 } else { 600 })
            };
            json!({
                "messages": prepared,
                "temperature": 0.85,
                "max_tokens": max_tokens
            })
        })
        .await
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[AutoChat] Error: {e}");
            return None;
        }
    };

    let raw_reply = completion.content?;
    if !img_cands.is_empty() {
        state.mark_images_seen(channel_id, img_cands.iter().map(|c| c.url.as_str()));
    }
    let emojis = guild_emojis_snapshot(ctx, msg.guild_id);
    let (reaction, clean) = extract_reaction_and_clean_reply(&raw_reply, &emojis);
    if let Some(r) = reaction {
        match msg.react(&ctx.http, r.clone()).await {
            Ok(_) => println!("[AutoChat] Reacted ke pesan {}: {r}", msg.author.name),
            Err(e) => eprintln!("[AutoChat] Gagal react ({r}): {e}"),
        }
    }
    if clean.chars().count() >= 2 {
        Some(clean)
    } else {
        None
    }
}

pub fn start_idle_checker(ctx: Context, state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(300));
        loop {
            interval.tick().await;
            let cfg = state.auto_chat_config.read().unwrap().clone();
            if !cfg.enabled || !cfg.idle_chat.enabled {
                continue;
            }
            let now = now_ms();
            let snapshot: Vec<(ChannelId, i64)> = state
                .last_user_activity
                .iter()
                .map(|kv| (*kv.key(), *kv.value()))
                .collect();

            for (ch_id, last_ts) in snapshot {
                let idle_ms = now - last_ts;
                if idle_ms < cfg.idle_chat.min_idle_ms as i64 {
                    continue;
                }
                if cfg.blacklisted_channels.iter().any(|b| b == &ch_id.get().to_string()) {
                    continue;
                }
                let last_bot = state.bot_activity.get(&ch_id).map(|b| b.last_message).unwrap_or(0);
                if last_bot > 0 && now - last_bot < 30 * 60 * 1000 {
                    continue;
                }
                let idle_pct = (idle_ms as f64 / cfg.idle_chat.max_idle_ms.max(1) as f64).min(1.0);
                let chance = idle_pct * 30.0;
                if rand::thread_rng().gen_range(0.0..100.0) > chance {
                    continue;
                }
                send_idle_message(&ctx, &state, ch_id).await;
                state.last_user_activity.insert(ch_id, now_ms());
            }
        }
    });
}

async fn send_idle_message(ctx: &Context, state: &AppState, ch_id: ChannelId) {
    let raw_history = state
        .channel_history
        .get(&ch_id)
        .map(|h| h.clone())
        .unwrap_or_default();
    let filtered = filter_channel_history(&raw_history);
    let recent: Vec<_> = filtered
        .iter()
        .skip(filtered.len().saturating_sub(8))
        .map(|m| format!("{}: {}", m.username, m.content))
        .collect();
    let context_prompt = if recent.is_empty() {
        "Belum ada obrolan sebelumnya.".into()
    } else {
        recent.join("\n")
    };
    let local_time = format_id_datetime_now();
    let sys = format!(
        "Waktu sekarang: {local_time}\n\
Kamu adalah Bot Ditos. Gaya santai, casual, campur Indonesia + English, pake gue/lu.\n\
Channel ini lagi sepi (20+ menit gak ada yang chat). Bikin 1 pesan singkat (1-2 kalimat) buat nyentil user ngobrol lagi.\n\
Context obrolan terakhir:\n{context_prompt}"
    );
    let text = state
        .llm
        .call_with_fallback(|_| {
            let prepared = {
                let cfg = state.config.read().unwrap();
                prepare_prompt_messages(
                    &[
                        json!({"role": "system", "content": sys}),
                        json!({"role": "user", "content": "Bikin pesan idle chat yang natural dan engaging!"}),
                    ],
                    "idle-chat",
                    &cfg,
                )
            };
            json!({"messages": prepared, "temperature": 0.9, "max_tokens": 400})
        })
        .await
        .ok()
        .and_then(|r| r.content)
        .filter(|s| s.chars().count() >= 3)
        .unwrap_or_else(|| {
            let fallbacks = [
                "Sepi amat nih...",
                "Halo? Ada orang? 🦗",
                "Lagi pada ngapain sih?",
                "Kuburan mode on <:senyum:1126389211130511401>",
            ];
            fallbacks[rand::thread_rng().gen_range(0..fallbacks.len())].to_string()
        });

    let ch_label = channel_label(ctx, None, ch_id);
    match ch_id.say(&ctx.http, &text).await {
        Ok(_) => println!("[IdleChat] Sent message to {ch_label}"),
        Err(e) => eprintln!("[IdleChat] Error: {e}"),
    }
    state.bot_activity.insert(
        ch_id,
        BotActivity {
            last_message: now_ms(),
            message_count: 0,
        },
    );
}
