use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message, Timestamp};

use crate::features::helpers::{get_level_from_xp, reply_embed_and_save};
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let entries = state.db.trivia_leaderboard_top(10);
    if entries.is_empty() {
        let embed = CreateEmbed::new()
            .title("🏆 Trivia Leaderboard")
            .color(0xFFC107)
            .description("Belum ada yang main trivia. Jawab trivia pertama pakai `d!trivia`!")
            .timestamp(Timestamp::now());
        reply_embed_and_save(ctx, state, msg, embed, "# Trivia Leaderboard\nKosong".into(), None)
            .await?;
        return Ok(());
    }

    let medals = ["🥇", "🥈", "🥉"];
    let text = entries
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let lvl = get_level_from_xp(u.xp);
            let rank = if i < 3 {
                medals[i].to_string()
            } else {
                format!("**#{}**", i + 1)
            };
            format!(
                "{rank} **{}** — **{}** XP *(Lvl {lvl})* | **{}** Benar",
                u.username, u.xp, u.correct
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let embed = CreateEmbed::new()
        .title("🏆 Trivia Leaderboard (Top 10)")
        .color(0xFFD700)
        .description(&text)
        .footer(CreateEmbedFooter::new("Mainkan d!trivia untuk menaikkan skor!"))
        .timestamp(Timestamp::now());
    reply_embed_and_save(ctx, state, msg, embed, format!("# Trivia Leaderboard\n{text}"), None)
        .await?;
    Ok(())
}
