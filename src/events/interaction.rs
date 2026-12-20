use std::sync::Arc;

use serenity::all::{
    ComponentInteraction, Context, CreateInteractionResponse, CreateInteractionResponseMessage,
    Interaction,
};

use crate::commands;
use crate::music::player::{play_previous, seek_audio};
use crate::music::ui::{generate_music_embed, get_music_buttons};
use crate::state::AppState;

pub async fn handle(ctx: Context, state: Arc<AppState>, interaction: Interaction) {
    match interaction {
        Interaction::Component(comp) => {
            let id = comp.data.custom_id.as_str();
            if id.starts_with("model_") {
                if let Err(e) = commands::admin::model::handle_component(&ctx, &state, &comp).await {
                    eprintln!("[Model] Component error: {e}");
                }
                return;
            }
            if id.starts_with("help_") {
                commands::utility::help::handle_component(&ctx, &state, &comp).await;
                return;
            }
            if id.starts_with("music_") {
                handle_music_button(&ctx, &state, &comp).await;
            }
        }
        Interaction::Modal(modal) => {
            if modal.data.custom_id.starts_with("model_") {
                if let Err(e) = commands::admin::model::handle_modal(&ctx, &state, &modal).await {
                    eprintln!("[Model] Modal error: {e}");
                }
            }
        }
        _ => {}
    }
}

async fn handle_music_button(ctx: &Context, state: &Arc<AppState>, comp: &ComponentInteraction) {
    let Some(guild_id) = comp.guild_id else {
        return;
    };
    let Some(q_arc) = state.music.queues.get(&guild_id).map(|q| Arc::clone(&*q)) else {
        return;
    };
    let id = comp.data.custom_id.as_str();

    match id {
        "music_prev" => {
            if !play_previous(ctx, state, guild_id).await {
                let _ = comp
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::Message(
                            CreateInteractionResponseMessage::new()
                                .content("Belum ada riwayat lagu sebelumnya.")
                                .ephemeral(true),
                        ),
                    )
                    .await;
                return;
            }
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content("⏮ Kembali ke lagu sebelumnya..."),
                    ),
                )
                .await;
        }
        id if id.starts_with("music_seek_") => {
            let _ = comp
                .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await;
            let offset = match id {
                "music_seek_minus_10" => -10.0,
                "music_seek_minus_5" => -5.0,
                "music_seek_plus_5" => 5.0,
                "music_seek_plus_10" => 10.0,
                _ => 0.0,
            };
            let elapsed = q_arc.lock().await.elapsed_seconds();
            let target = (elapsed + offset).max(0.0);
            seek_audio(ctx, state, guild_id, target).await;
            let (embed, buttons) = {
                let q = q_arc.lock().await;
                (generate_music_embed(&q), get_music_buttons(q.paused))
            };
            let _ = comp
                .edit_response(
                    &ctx.http,
                    serenity::all::EditInteractionResponse::new()
                        .embed(embed)
                        .components(buttons),
                )
                .await;
        }
        "music_pause" => {
            let (embed, buttons) = {
                let mut q = q_arc.lock().await;
                if let Some(ref handle) = q.current_track {
                    let _ = handle.pause();
                }
                q.paused = true;
                (generate_music_embed(&q), get_music_buttons(true))
            };
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::UpdateMessage(
                        CreateInteractionResponseMessage::new()
                            .embed(embed)
                            .components(buttons),
                    ),
                )
                .await;
        }
        "music_resume" => {
            let (embed, buttons) = {
                let mut q = q_arc.lock().await;
                if let Some(ref handle) = q.current_track {
                    let _ = handle.play();
                }
                q.paused = false;
                (generate_music_embed(&q), get_music_buttons(false))
            };
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::UpdateMessage(
                        CreateInteractionResponseMessage::new()
                            .embed(embed)
                            .components(buttons),
                    ),
                )
                .await;
        }
        "music_skip" => {
            let (cur_title, next_title) = {
                let mut q = q_arc.lock().await;
                let cur = q
                    .songs
                    .front()
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| "Unknown".into());
                let next = q.songs.get(1).map(|s| s.title.clone());
                q.abort_producer();
                if let Some(ref handle) = q.current_track {
                    let _ = handle.stop();
                }
                (cur, next)
            };
            let next_txt = next_title
                .map(|t| format!(" Now playing: **{t}**"))
                .unwrap_or_default();
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content(format!("⏩ Skipping **{cur_title}**...{next_txt}")),
                    ),
                )
                .await;
        }
        "music_stop" => {
            let (embed, buttons) = {
                let mut q = q_arc.lock().await;
                q.songs.clear();
                q.now_playing = None;
                q.stop_on_idle = true;
                q.abort_producer();
                if let Some(ref handle) = q.current_track {
                    let _ = handle.stop();
                }
                (generate_music_embed(&q), get_music_buttons(q.paused))
            };
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new().content(format!(
                            "⏹ Musik distop dan antrian dihapus oleh {}.",
                            comp.user.name
                        )),
                    ),
                )
                .await;
            let _ = comp
                .message
                .clone()
                .edit(
                    &ctx.http,
                    serenity::all::EditMessage::new()
                        .embed(embed)
                        .components(buttons),
                )
                .await;
        }
        "music_leave" => {
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new().content("Nooo aku di kik :sob:"),
                    ),
                )
                .await;
            q_arc.lock().await.abort_producer();
            if let Some(manager) = songbird::get(ctx).await {
                let _ = manager.remove(guild_id).await;
            }
            state.music.queues.remove(&guild_id);
            let _ = comp.message.delete(&ctx.http).await;
        }
        "music_vol_up" | "music_vol_down" => {
            let delta = if id == "music_vol_up" { 0.1 } else { -0.1 };
            let (embed, buttons) = {
                let mut q = q_arc.lock().await;
                q.volume = (q.volume + delta).clamp(0.0, 2.0);
                if let Some(ref handle) = q.current_track {
                    let _ = handle.set_volume(q.volume);
                }
                (generate_music_embed(&q), get_music_buttons(q.paused))
            };
            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::UpdateMessage(
                        CreateInteractionResponseMessage::new()
                            .embed(embed)
                            .components(buttons),
                    ),
                )
                .await;
        }
        _ => {}
    }
}
