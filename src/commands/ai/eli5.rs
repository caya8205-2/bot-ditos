use serde_json::{json, Value};
use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message};

use crate::config::OWNER_ID;
use crate::features::helpers::{chunk_lines, reply_embed_and_save, save_to_channel_history};
use crate::features::message_context::is_image_attachment;
use crate::llm::prompt_builder::EMOJI_GUIDE;
use crate::logger::format_id_datetime_now;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let topic = args.join(" ").trim().to_string();
    let attached_img = msg.attachments.iter().find(|a| is_image_attachment(a));

    if topic.is_empty() && attached_img.is_none() {
        let embed = CreateEmbed::new()
            .title("👶 ELI5 - Explain Like I'm 5")
            .color(0xFFA500)
            .description("Jelasin konsep kompleks dengan cara yang **super gampang dipahami**!")
            .field("📖 Cara Pakai", "```\nd!eli5 [topik/konsep]\n\nContoh:\nd!eli5 blockchain\nd!eli5 quantum computing\nd!eli5 recursion```", false)
            .field("💡 Tips", "• Semakin spesifik topiknya, semakin bagus penjelasannya\n• Bisa juga upload gambar buat dijelasin!", false)
            .footer(CreateEmbedFooter::new("Bot Ditos - Making complex things simple! ✨"));
        reply_embed_and_save(ctx, state, msg, embed, "# ELI5 Usage".into(), None).await?;
        return Ok(());
    }

    let local_time = format_id_datetime_now();
    let active_model = state.llm.get_active_chat_model_info().model;
    let mut processed_data_url: Option<String> = None;
    let mut image_desc: Option<String> = None;

    if let Some(img) = attached_img {
        if state
            .llm
            .catalog
            .is_vision_supported_async(&state.http, &state.config, &active_model)
            .await
        {
            match state.vision.fetch_and_process_image(&img.url, None).await {
                Ok(p) => processed_data_url = Some(p.data_url),
                Err(_) => image_desc = state.vision.describe_image(&img.url, None, 1500).await,
            }
        } else {
            msg.channel_id
                .say(&ctx.http, "🔍 Bentar, lagi analisa gambarnya lewat vision manager...")
                .await?;
            image_desc = state.vision.describe_image(&img.url, None, 1500).await;
        }
    }

    let mut base_prompt = if topic.is_empty() {
        "Jelasin hal ini dong".to_string()
    } else {
        topic.clone()
    };
    if let Some(desc) = image_desc {
        base_prompt = format!("{base_prompt}\n\n[Context dari gambar: {desc}]");
    }

    msg.channel_id.say(&ctx.http, "🤔 Hmm, let me think...").await?;

    let sys = format!(
        "Waktu sekarang: {local_time}\n{EMOJI_GUIDE}\n\
Kamu adalah Bot Ditos. Gaya santai, casual, campur Indonesia + English dikit, pake gue/lu, jangan aku/kamu.\n\
TUGAS KHUSUS: ELI5 (Explain Like I'm 5).\n\
Jelasin seolah ngomong ke anak 5 tahun/pemula pakai analogi sehari-hari, hindari jargon, contoh konkret, hook seru, dan summary singkat di akhir."
    );
    let text_prompt = format!("Jelasin ini dengan cara yang SUPER gampang dipahami: {base_prompt}");

    let completion = state
        .llm
        .call_with_fallback(|bound| {
            let user_content = if let (Some(ref url), true) = (&processed_data_url, bound.supports_vision) {
                json!([
                    {"type": "text", "text": text_prompt},
                    {"type": "image_url", "image_url": {"url": url}}
                ])
            } else {
                Value::String(text_prompt.clone())
            };
            json!({
                "messages": [
                    {"role": "system", "content": sys},
                    {"role": "user", "content": user_content}
                ],
                "temperature": 0.8,
                "max_tokens": 800
            })
        })
        .await;

    match completion {
        Ok(res) => {
            let explanation = res.content.unwrap_or_default();
            if explanation.is_empty() {
                msg.reply(&ctx.http, "Aduh, gue lagi bengong nih. Coba tanya lagi ya!").await?;
                return Ok(());
            }
            let head: String = explanation.chars().take(200).collect();
            save_to_channel_history(
                state,
                msg.channel_id,
                format!("[ELI5: {}] {head}...", if topic.is_empty() { "Image" } else { &topic }),
                "Bot Ditos",
                "assistant",
                None,
            );
            let header = if topic.is_empty() { "Gambar yang lu kirim" } else { &topic };
            let formatted = format!("👶 **ELI5: {header}**\n\n{explanation}\n\n💡 *Udah paham? Kalau masih bingung, tanya lagi aja!*");
            let chunks = chunk_lines(&formatted, 1900);
            if let Some((first, rest)) = chunks.split_first() {
                msg.reply(&ctx.http, first).await?;
                for c in rest {
                    msg.channel_id.say(&ctx.http, c).await?;
                }
            }
        }
        Err(e) => {
            msg.reply(
                &ctx.http,
                format!("Error pas jelasin: {e}\nCoba lagi atau lapor ke <@{OWNER_ID}> ya!"),
            )
            .await?;
        }
    }
    Ok(())
}
