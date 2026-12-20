pub mod audio_cache;
pub mod matcher;
pub mod player;
pub mod prefetch;
pub mod spotify;
pub mod ui;
pub mod youtube;

use std::sync::Arc;

use dashmap::DashMap;
use serenity::all::GuildId;
use tokio::sync::Mutex;

use crate::db::Db;
use crate::music::player::GuildQueue;
use crate::music::prefetch::PrefetchManager;
use crate::music::spotify::{SpotifyService, SpotifyWebApi};
use crate::music::youtube::YoutubeService;

pub struct MusicService {
    pub youtube: Arc<YoutubeService>,
    pub spotify: Arc<SpotifyService>,
    pub spotify_api: Arc<SpotifyWebApi>,
    pub prefetch: Arc<PrefetchManager>,
    pub matcher_sem: Arc<tokio::sync::Semaphore>,
    pub queues: DashMap<GuildId, Arc<Mutex<GuildQueue>>>,
    pub db: Db,
    pub http: reqwest::Client,
}

impl MusicService {
    pub fn new(http: reqwest::Client, db: Db) -> Self {
        let youtube = Arc::new(YoutubeService::new());
        let prefetch = Arc::new(PrefetchManager::new(Arc::clone(&youtube), db.clone()));
        let spotify = Arc::new(SpotifyService::new());
        let spotify_api = Arc::new(SpotifyWebApi::new(http.clone()));
        Self {
            youtube,
            spotify,
            spotify_api,
            prefetch,
            matcher_sem: Arc::new(tokio::sync::Semaphore::new(2)),
            queues: DashMap::new(),
            db,
            http,
        }
    }
}
