use std::path::Path;

use serenity::all::{Context, CreateAttachment, EditMessage, Message};

use crate::features::message_context::is_image_attachment;
use crate::state::AppState;

const MAX_IMAGE_BYTES: usize = 15 * 1024 * 1024;
const SUPPORTED_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let Some(att) = msg.attachments.iter().find(|a| {
        let ext = Path::new(&a.filename)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        is_image_attachment(a) || SUPPORTED_EXTS.contains(&ext.as_str())
    }) else {
        msg.reply(
            &ctx.http,
            "Lampirkan gambar PNG, JPG, atau WEBP dengan command `d!removebg`.",
        )
        .await?;
        return Ok(());
    };

    let ext = Path::new(&att.filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if !SUPPORTED_EXTS.contains(&ext.as_str()) {
        msg.reply(&ctx.http, "Format yang didukung: PNG, JPG, dan WEBP.")
            .await?;
        return Ok(());
    }
    if att.size as usize > MAX_IMAGE_BYTES {
        msg.reply(&ctx.http, "Ukuran gambar maksimal 15 MB.")
            .await?;
        return Ok(());
    }

    let mut status = msg.reply(&ctx.http, "Sedang menghapus background…").await?;
    let bytes = match state.http.get(&att.url).send().await {
        Ok(r) if r.status().is_success() => match r.bytes().await {
            Ok(b) if b.len() <= MAX_IMAGE_BYTES => b.to_vec(),
            _ => {
                let _ = status
                    .edit(&ctx.http, EditMessage::new().content("Gambar terlalu besar untuk diproses."))
                    .await;
                return Ok(());
            }
        },
        _ => {
            let _ = status
                .edit(&ctx.http, EditMessage::new().content("Gagal mengunduh gambar dari Discord."))
                .await;
            return Ok(());
        }
    };

    match state.removebg.remove_background(bytes).await {
        Ok(png) => {
            let stem = Path::new(&att.filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("ditos-cutout");
            let file = CreateAttachment::bytes(png, format!("{stem}.png"));
            let _ = status
                .edit(
                    &ctx.http,
                    EditMessage::new()
                        .content("Selesai—background sudah dihapus.")
                        .new_attachment(file),
                )
                .await;
        }
        Err(e) => {
            eprintln!("[removebg] Gagal memproses gambar: {e}");
            let _ = status
                .edit(
                    &ctx.http,
                    EditMessage::new().content(format!("Gagal menghapus background: {e}")),
                )
                .await;
        }
    }
    Ok(())
}
