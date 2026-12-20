mod commands;
mod config;
mod db;
mod events;
mod features;
mod llm;
mod logger;
mod music;
mod state;

use std::path::Path;

use serenity::all::{Client, GatewayIntents};
use songbird::SerenityInit;

use crate::config::{ConfigStore, DB_FILE};
use crate::db::Db;
use crate::events::Handler;
use crate::state::{AppState, AppStateKey};

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,bot_ditos=info")),
        )
        .init();

    let token = match std::env::var("DISCORD_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t,
        _ => {
            eprintln!("❌ Token Discord gak ada di .env! (DISCORD_TOKEN)");
            std::process::exit(1);
        }
    };

    let db = match Db::open(Path::new(DB_FILE)) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("❌ Gagal buka SQLite {DB_FILE}: {e}");
            std::process::exit(1);
        }
    };
    let config_store = ConfigStore::load_default();
    let app_state = AppState::new(db, config_store);

    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGE_REACTIONS
        | GatewayIntents::GUILD_PRESENCES;

    let mut client = match Client::builder(&token, intents)
        .event_handler(Handler)
        .register_songbird()
        .await
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("❌ Gagal inisialisasi Serenity client: {e}");
            std::process::exit(1);
        }
    };

    client.data.write().await.insert::<AppStateKey>(app_state);
    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        println!("Shutting down Bot Ditos...");
        shard_manager.shutdown_all().await;
    });

    if let Err(e) = client.start().await {
        eprintln!("❌ Client error: {e}");
        std::process::exit(1);
    }
}
