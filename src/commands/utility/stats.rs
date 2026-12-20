use serenity::all::{Context, CreateEmbed, Message, Timestamp};
use sysinfo::{
    CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System,
    MINIMUM_CPU_UPDATE_INTERVAL,
};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

fn fmt_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h}j {m}m {s}d")
}

fn fmt_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1024.0 / 1024.0;
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{mb:.1} MB")
    }
}

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let mut sys = System::new();
    sys.refresh_cpu_list(CpuRefreshKind::nothing());
    let pid = Pid::from_u32(std::process::id());
    let kind = ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage();

    // Sample twice so sysinfo computes a real CPU delta for this process.
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);
    tokio::time::sleep(MINIMUM_CPU_UPDATE_INTERVAL).await;
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);

    let cpu_count = sys.cpus().len().max(1);
    let (bot_cpu, bot_mem_bytes, disk_read, disk_write) = sys
        .process(pid)
        .map(|p| {
            let d = p.disk_usage();
            (
                p.cpu_usage() / cpu_count as f32,
                p.memory(),
                d.total_read_bytes,
                d.total_written_bytes,
            )
        })
        .unwrap_or((0.0, 0, 0, 0));
    let bot_uptime = state.started_at.elapsed().as_secs();
    let pc_uptime = System::uptime();

    let embed = CreateEmbed::new()
        .title("🤖 Bot Status & Resource Usage")
        .color(0x2196F3)
        .field(
            "⚡ Bot CPU",
            format!("`{bot_cpu:.1}%` ({cpu_count} Cores)"),
            true,
        )
        .field("📊 Bot RAM", format!("`{}`", fmt_bytes(bot_mem_bytes)), true)
        .field(
            "💾 Bot Disk I/O",
            format!("`R: {} / W: {}`", fmt_bytes(disk_read), fmt_bytes(disk_write)),
            true,
        )
        .field("🤖 Bot Uptime", format!("`{}`", fmt_hms(bot_uptime)), true)
        .field("💻 PC Uptime", format!("`{}`", fmt_hms(pc_uptime)), true)
        .timestamp(Timestamp::now());
    reply_embed_and_save(
        ctx,
        state,
        msg,
        embed,
        "# Bot Status & Resource Usage".into(),
        None,
    )
    .await?;
    Ok(())
}
