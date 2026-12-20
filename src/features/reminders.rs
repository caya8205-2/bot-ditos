use std::sync::{Arc, OnceLock};
use std::time::Duration;

use regex::Regex;
use serenity::all::{ChannelId, Context, UserId};

use crate::db::{now_ms, ReminderEntry};
use crate::state::AppState;

pub const MAX_DELAY_MS: i64 = 2_147_483_647;

pub fn parse_duration_ms(input: &str) -> Option<i64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let caps = RE
        .get_or_init(|| Regex::new(r"(?i)^(\d+)\s*(s|m|h|d)$").unwrap())
        .captures(input.trim())?;
    let n: i64 = caps[1].parse().ok()?;
    let mult = match caps[2].to_lowercase().as_str() {
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    n.checked_mul(mult)
}

pub fn schedule_reminder(ctx: Context, state: Arc<AppState>, entry: ReminderEntry) {
    let id = entry.id.clone();
    let delay_ms = (entry.remind_at - now_ms()).max(1_000) as u64;
    let state_task = Arc::clone(&state);

    let handle = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        let out = format!("<@{}> Reminder: {}", entry.user_id, entry.text);

        let sent = if let Ok(ch_id) = entry.channel_id.parse::<u64>() {
            ChannelId::new(ch_id).say(&ctx.http, &out).await.is_ok()
        } else {
            false
        };
        if !sent {
            if let Ok(uid) = entry.user_id.parse::<u64>() {
                if let Ok(dm) = UserId::new(uid).create_dm_channel(&ctx.http).await {
                    let _ = dm.say(&ctx.http, &out).await;
                }
            }
        }
        let _ = state_task.db.delete_reminder(&entry.id, &entry.user_id);
        state_task.reminder_handles.remove(&entry.id);
    });

    state.reminder_handles.insert(id, handle.abort_handle());
}

pub fn cancel_reminder(state: &AppState, id: &str, user_id: &str) -> Option<ReminderEntry> {
    let removed = state.db.delete_reminder(id, user_id)?;
    if let Some((_, handle)) = state.reminder_handles.remove(id) {
        handle.abort();
    }
    Some(removed)
}

pub fn restart_all_reminders(ctx: Context, state: Arc<AppState>) {
    let all = state.db.list_all_reminders();
    println!("[Reminders] Scheduling {} saved reminder(s).", all.len());
    for entry in all {
        schedule_reminder(ctx.clone(), Arc::clone(&state), entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_invalid_durations() {
        assert_eq!(parse_duration_ms("10s"), Some(10_000));
        assert_eq!(parse_duration_ms("5m"), Some(300_000));
        assert_eq!(parse_duration_ms("2h"), Some(7_200_000));
        assert_eq!(parse_duration_ms("1d"), Some(86_400_000));
        assert_eq!(parse_duration_ms("10x"), None);
        assert_eq!(parse_duration_ms("abc"), None);
    }
}
