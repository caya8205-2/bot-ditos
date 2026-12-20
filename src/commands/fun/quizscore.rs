use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message, Timestamp};

use crate::features::helpers::{get_level_from_xp, reply_embed_and_save};
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let target = msg.mentions.first().unwrap_or(&msg.author);
    let Some(data) = state.db.get_trivia_score(&target.id.get().to_string()) else {
        msg.reply(&ctx.http, format!("{} belum punya score trivia.", target.name))
            .await?;
        return Ok(());
    };
    let level = get_level_from_xp(data.xp);
    let embed = CreateEmbed::new()
        .title(format!("📊 Trivia Score: {}", target.name))
        .color(0x4CAF50)
        .thumbnail(target.face())
        .field("✨ Total XP", format!("`{}` XP", data.xp), true)
        .field("⭐ Level", format!("Level `{level}`"), true)
        .field("✅ Jawaban Benar", format!("`{}` Soal", data.correct), true)
        .footer(CreateEmbedFooter::new("Jawab trivia untuk menambah XP & Level!"))
        .timestamp(Timestamp::now());
    reply_embed_and_save(
        ctx,
        state,
        msg,
        embed,
        format!("# Trivia Score: {}\nXP: {}, Level: {level}", target.name, data.xp),
        None,
    )
    .await?;
    Ok(())
}
