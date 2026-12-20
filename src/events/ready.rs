use std::sync::Arc;
use std::time::Duration;

use rand::Rng;
use serenity::all::{ActivityData, Context, Ready};

use crate::config::TEMP_DIR;
use crate::features::auto_chat::start_idle_checker;
use crate::features::reminders::restart_all_reminders;
use crate::logger::{log_info, set_bot_name};
use crate::state::AppState;

pub async fn handle(ctx: Context, state: Arc<AppState>, ready: Ready) {
    *state.bot_user_id.write().unwrap() = Some(ready.user.id);
    *state.bot_username.write().unwrap() = ready.user.name.clone();
    set_bot_name(&ready.user.name);

    if let Ok(entries) = std::fs::read_dir(TEMP_DIR) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        log_info("[LOGGER] Folder _TEMP dibersihkan.");
    }

    log_info(format!("Logged in as {}", ready.user.tag()));
    let mem_count = state.db.load_all_memory().len();
    log_info(format!("[Bot Ditos] Memory loaded: {mem_count} items"));
    let score_count = state.db.trivia_leaderboard_top(1000).len();
    log_info(format!("[Bot Ditos] Trivia score loaded: {score_count} users"));

    restart_all_reminders(ctx.clone(), Arc::clone(&state));
    start_idle_checker(ctx.clone(), Arc::clone(&state));

    state
        .llm
        .catalog
        .warm_catalog(state.http.clone(), Arc::clone(&state.config))
        .await;

    let guild_count = ready.guilds.len();
    let ctx_status = ctx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            interval.tick().await;
            let member_count = ctx_status.cache.user_count();
            let choices = [
                "d!help".to_string(),
                "akulah mister D".to_string(),
                format!("with {member_count} members in {guild_count} servers!"),
            ];
            let pick = &choices[rand::thread_rng().gen_range(0..choices.len())];
            ctx_status.set_activity(Some(ActivityData::listening(pick)));
        }
    });

    if state.music.spotify_api.is_configured() {
        let sp_api = Arc::clone(&state.music.spotify_api);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(50 * 60));
            loop {
                if let Err(e) = sp_api.refresh_token().await {
                    eprintln!("[Spotify] Token refresh error: {e}");
                }
                interval.tick().await;
            }
        });
    }

    log_info(format!("{} is online!", ready.user.name));
}
