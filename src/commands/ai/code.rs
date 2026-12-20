use std::sync::OnceLock;

use regex::Regex;
use serde_json::json;
use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message};

use crate::features::helpers::{chunk_text, reply_and_save, reply_embed_and_save};
use crate::logger::format_id_datetime_now;
use crate::state::AppState;

fn extract_code(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)```[^\n]*\n(.*?)```").unwrap())
        .captures(text)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_else(|| text.trim().to_string())
}

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let action = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    let valid = ["ask", "debug", "explain", "refactor", "review"];
    if !valid.contains(&action.as_str()) {
        let embed = CreateEmbed::new()
            .title("💻 Code Assistant - Usage")
            .color(0x5865F2)
            .description("Bot Ditos bisa bantu lu coding! Pakai sub-command berikut:\n\n**Available Commands:**")
            .field("🔍 d!code ask", "Tanya soal coding, konsep, atau best practice\nContoh: `d!code ask cara bikin async function di JS`", false)
            .field("🐛 d!code debug", "Debug code yang error\nContoh: `d!code debug` lalu paste code kamu", false)
            .field("📖 d!code explain", "Jelasin cara kerja code\nContoh: `d!code explain` lalu paste code", false)
            .field("✨ d!code refactor", "Improve code quality & performance\nContoh: `d!code refactor` lalu paste code", false)
            .field("👀 d!code review", "Review code + kasih saran improvement\nContoh: `d!code review` lalu paste code", false)
            .footer(CreateEmbedFooter::new("Tip: Support markdown code blocks (```code```)"));
        reply_embed_and_save(ctx, state, msg, embed, "# Code Assistant - Usage".into(), None).await?;
        return Ok(());
    }

    let mut input_text = args.iter().skip(1).cloned().collect::<Vec<_>>().join(" ").trim().to_string();
    if let Some(att) = msg.attachments.first() {
        if att.content_type.as_deref().is_some_and(|ct| ct.starts_with("text/")) {
            if let Ok(res) = state.http.get(&att.url).send().await {
                if let Ok(body) = res.text().await {
                    input_text = body;
                }
            }
        }
    }

    if input_text.is_empty() {
        msg.reply(
            &ctx.http,
            format!("Kasih input dong! Contoh:\n`d!code {action} cara pakai async/await`\natau paste code kamu langsung (support markdown ```code```)"),
        )
        .await?;
        return Ok(());
    }

    let code_content = extract_code(&input_text);
    let local_time = format_id_datetime_now();
    let (sys, user_prompt) = match action.as_str() {
        "ask" => (
            format!("Waktu sekarang: {local_time}\nKamu adalah senior software engineer dan Bot Ditos mode 'Code Ask'. Santai, campur Indo + English, pake gue/lu, jangan aku/kamu. Fokus ke solusi praktis, jangan masukkan emoji ke dalam code block."),
            input_text,
        ),
        "debug" => (
            format!("Waktu sekarang: {local_time}\nKamu adalah debugging expert dan Bot Ditos mode 'Code Debug'. Santai, semi-nyolot tapi solutif, pake gue/lu.\nFormat:\n❌ PROBLEM: ...\n💡 ROOT CAUSE: ...\n✅ SOLUTION: ...\n📌 TIPS: ..."),
            format!("Debug code ini:\n```\n{code_content}\n```"),
        ),
        "explain" => (
            format!("Waktu sekarang: {local_time}\nKamu adalah code explainer dan Bot Ditos mode 'Code Explain'. Casual, pake gue/lu. Jelasin step-by-step tanpa copas ulang seluruh code."),
            format!("Jelasin cara kerja code ini:\n```\n{code_content}\n```"),
        ),
        "refactor" => (
            format!("Waktu sekarang: {local_time}\nKamu adalah refactoring specialist dan Bot Ditos mode 'Code Refactor'. Santai, pake gue/lu. Improve readability/performance, tanpa emoji di dalam code block."),
            format!("Refactor code ini:\n```\n{code_content}\n```"),
        ),
        _ => (
            format!("Waktu sekarang: {local_time}\nKamu adalah code reviewer dan Bot Ditos mode 'Code Review'. Constructive, direct, pake gue/lu.\nFormat:\n📊 SCORE: [1-10]/10\n🔍 ANALYSIS: ...\n⚠️ ISSUES: ...\n✨ SUGGESTIONS: ..."),
            format!("Review code ini:\n```\n{code_content}\n```"),
        ),
    };

    let cap: String = action.chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }).collect();
    msg.reply(&ctx.http, format!("👨‍💻 **Code {cap}** sedang diproses...")).await?;

    let completion = state
        .llm
        .call_with_fallback(|_| {
            json!({
                "messages": [
                    {"role": "system", "content": sys},
                    {"role": "user", "content": user_prompt}
                ],
                "temperature": 0.3,
                "max_tokens": 1000
            })
        })
        .await;

    match completion {
        Ok(res) => {
            let reply = res.content.unwrap_or_default();
            if reply.is_empty() {
                msg.reply(&ctx.http, "Gagal dapet respon dari AI, coba lagi nanti.").await?;
            } else if reply.chars().count() > 2000 {
                for chunk in chunk_text(&reply, 1900) {
                    msg.channel_id.say(&ctx.http, chunk).await?;
                }
            } else {
                reply_and_save(ctx, state, msg, reply).await?;
            }
        }
        Err(e) => {
            eprintln!("Code command error: {e}");
            msg.reply(&ctx.http, "Ada error pas proses code command.").await?;
        }
    }
    Ok(())
}
