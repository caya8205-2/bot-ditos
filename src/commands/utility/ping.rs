use std::time::Instant;

use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, EditMessage, Message, Timestamp};

fn bar(ms: i64) -> String {
    let pct = (ms as f64 / 300.0).clamp(0.0, 1.0);
    let filled = (pct * 10.0).round() as usize;
    format!("{}{}", "▇".repeat(filled), "▁".repeat(10 - filled))
}

fn label(ms: i64) -> String {
    if ms <= 60 {
        format!("🟢 {ms}ms")
    } else if ms <= 120 {
        format!("🟡 {ms}ms")
    } else {
        format!("🔴 {ms}ms")
    }
}

pub async fn execute(ctx: &Context, msg: &Message) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut sent = msg.reply(&ctx.http, "🏓 Testing ping...").await?;
    let rtt_ms = start.elapsed().as_millis() as i64;
    let embed = CreateEmbed::new()
        .title(format!("🏓 Ping Test untuk {}", msg.author.name))
        .color(if rtt_ms <= 100 { 0x4CAF50 } else { 0xFF9800 })
        .field(
            "⏱️ Round-trip Latency",
            format!("{}\n`{}`\n*Latency command sampai bot reply*", label(rtt_ms), bar(rtt_ms)),
            false,
        )
        .footer(CreateEmbedFooter::new("Estimasi latency real-time"))
        .timestamp(Timestamp::now());
    let _ = sent
        .edit(&ctx.http, EditMessage::new().content("").embed(embed))
        .await;
    Ok(())
}
