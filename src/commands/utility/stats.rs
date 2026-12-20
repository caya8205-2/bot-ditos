use serenity::all::{Context, CreateEmbed, Message, Timestamp};
use sysinfo::System;

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

fn fmt_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h}j {m}m {s}d")
}

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let mut sys = System::new_all();
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let cpu_count = sys.cpus().len().max(1);
    let cpu_avg = sys.global_cpu_usage();
    let total_gb = sys.total_memory() as f64 / 1024.0 / 1024.0 / 1024.0;
    let used_gb = sys.used_memory() as f64 / 1024.0 / 1024.0 / 1024.0;
    let bot_uptime = state.started_at.elapsed().as_secs();
    let pc_uptime = System::uptime();

    let embed = CreateEmbed::new()
        .title("🖥️ System & Bot Status")
        .color(0x2196F3)
        .field(
            "⚡ CPU Load",
            format!("`{cpu_avg:.1}%` ({cpu_count} Cores)"),
            true,
        )
        .field(
            "📊 RAM Usage",
            format!("`{used_gb:.2} GB / {total_gb:.2} GB`"),
            true,
        )
        .field("🤖 Bot Uptime", format!("`{}`", fmt_hms(bot_uptime)), true)
        .field("💻 PC Uptime", format!("`{}`", fmt_hms(pc_uptime)), true)
        .timestamp(Timestamp::now());
    reply_embed_and_save(ctx, state, msg, embed, "# System & Bot Status".into(), None).await?;
    Ok(())
}
