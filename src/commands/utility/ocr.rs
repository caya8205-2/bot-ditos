use serde_json::json;
use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, CreateMessage, Message};

use crate::config::OWNER_ID;
use crate::features::helpers::chunk_lines;
use crate::features::message_context::is_image_attachment;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let Some(att) = msg.attachments.first() else {
        let embed = CreateEmbed::new()
            .title("📸 OCR - Text Extraction")
            .color(0x00D9FF)
            .description("Extract text dari gambar pakai Model Vision / OCR!\n\n**Cara pakai:**\n1. Upload gambar\n2. Ketik `d!ocr`")
            .footer(CreateEmbedFooter::new("Powered by Vision API"));
        msg.channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new().reference_message(msg).embed(embed),
            )
            .await?;
        return Ok(());
    };
    if !is_image_attachment(att) {
        msg.reply(&ctx.http, "Harus gambar ya, bukan file lain. Upload gambar dulu!")
            .await?;
        return Ok(());
    }

    msg.channel_id.say(&ctx.http, "🔍 Bentar, lagi baca textnya...").await?;
    let ocr_instruction = "Extract ALL text from this image. Return ONLY the extracted text, preserve the original formatting and line breaks. If there is no text in the image, respond with \"[No text found]\". Do not add any commentary or explanation, just the text itself.";
    let active_model = state.llm.get_active_chat_model_info().model;
    let mut extracted: Option<String> = None;

    if state
        .llm
        .catalog
        .is_vision_supported_async(&state.http, &state.config, &active_model)
        .await
    {
        if let Ok(img) = state.vision.fetch_and_process_image(&att.url, None).await {
            if let Ok(res) = state
                .llm
                .call_with_fallback(|bound| {
                    if !bound.supports_vision {
                        return json!({"messages": [{"role": "user", "content": ocr_instruction}], "temperature": 0, "max_tokens": 10});
                    }
                    json!({
                        "messages": [{
                            "role": "user",
                            "content": [
                                {"type": "text", "text": ocr_instruction},
                                {"type": "image_url", "image_url": {"url": img.data_url}}
                            ]
                        }],
                        "temperature": 0,
                        "max_tokens": 1500
                    })
                })
                .await
            {
                extracted = res.content.filter(|s| !s.trim().is_empty());
            }
        }
    }

    if extracted.is_none() {
        extracted = state
            .vision
            .extract_text_from_image(&att.url, Some(ocr_instruction))
            .await;
    }

    let Some(text) = extracted.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        msg.reply(&ctx.http, "❌ Gak nemu text di gambar ini. Mungkin gambarnya blur atau emang gak ada text.")
            .await?;
        return Ok(());
    };
    if text.contains("[No text found]") {
        msg.reply(&ctx.http, "❌ Gak ada text yang bisa di-extract dari gambar ini.")
            .await?;
        return Ok(());
    }

    if text.chars().count() <= 1800 {
        msg.reply(
            &ctx.http,
            format!(
                "📝 **Text yang gue temukan:**\n```\n{text}\n```\n\n💡 *Total: {} karakter*",
                text.chars().count()
            ),
        )
        .await?;
    } else {
        let chunks = chunk_lines(&text, 1800);
        for (i, c) in chunks.iter().enumerate() {
            let content = if i == 0 {
                format!("📝 **Text yang gue temukan (Part 1/{}):**\n```\n{c}\n```", chunks.len())
            } else {
                format!("📝 **Part {}/{}:**\n```\n{c}\n```", i + 1, chunks.len())
            };
            if i == 0 {
                msg.reply(&ctx.http, content).await?;
            } else {
                msg.channel_id.say(&ctx.http, content).await?;
            }
        }
        msg.channel_id
            .say(&ctx.http, format!("✅ **Done!** Total: {} karakter", text.chars().count()))
            .await?;
    }
    let _ = OWNER_ID;
    Ok(())
}
