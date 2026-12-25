use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use dashmap::{DashMap, DashSet};
use serenity::all::{ChannelId, MessageId, UserId};
use serenity::prelude::TypeMapKey;
use tokio::task::AbortHandle;

use crate::config::{AutoChatConfig, ConfigStore};
use crate::db::Db;
use crate::features::message_context::MediaContextCache;
use crate::features::removebg::RemoveBgService;
use crate::llm::video_vision::VideoVisionManager;
use crate::llm::vision::VisionManager;
use crate::llm::LlmService;
use crate::music::MusicService;

#[derive(Debug, Clone)]
pub struct ReplyMeta {
    pub message_id: String,
    pub username: Option<String>,
    pub content: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub role: &'static str,
    pub username: String,
    pub content: String,
    pub image_urls: Vec<String>,
    pub video_urls: Vec<String>,
    pub reply_to: Option<ReplyMeta>,
}

#[derive(Debug)]
pub struct ActiveTrivia {
    pub answer: String,
    pub explanation: Option<String>,
    pub start_time_ms: i64,
    pub hint_handle: AbortHandle,
    pub timeout_handle: AbortHandle,
}

#[derive(Debug, Clone, Default)]
pub struct BotActivity {
    pub message_count: u32,
    pub last_message: i64,
}

#[derive(Debug)]
pub struct PendingBurst {
    pub texts: Vec<String>,
    pub abort_handle: AbortHandle,
}

#[derive(Debug, Clone)]
pub struct ModelCatalogItem {
    pub id: String,
    pub vision: bool,
    pub video: bool,
}

#[derive(Debug, Clone)]
pub struct ModelSelectorSession {
    pub target_key: Option<String>,
    pub provider_name: Option<String>,
    pub models: Vec<ModelCatalogItem>,
    pub page: usize,
    pub active_model: Option<String>,
    pub query: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct HelpSession {
    pub pages: Vec<Vec<String>>,
    pub page_index: usize,
}

pub struct AppState {
    pub http: reqwest::Client,
    pub config: Arc<RwLock<ConfigStore>>,
    pub db: Db,
    pub started_at: Instant,
    pub bot_user_id: RwLock<Option<UserId>>,
    pub bot_username: RwLock<String>,
    pub channel_history: DashMap<ChannelId, Vec<HistoryEntry>>,
    pub seen_channel_images: DashMap<ChannelId, VecDeque<String>>,
    pub active_trivia: DashMap<ChannelId, ActiveTrivia>,
    pub recent_trivia_topics: Mutex<VecDeque<String>>,
    pub bot_activity: DashMap<ChannelId, BotActivity>,
    pub last_user_activity: DashMap<ChannelId, i64>,
    pub pending_burst: DashMap<ChannelId, PendingBurst>,
    pub auto_chat_in_flight: DashSet<ChannelId>,
    pub auto_chat_config: RwLock<AutoChatConfig>,
    pub model_sessions: DashMap<String, ModelSelectorSession>,
    pub help_sessions: DashMap<MessageId, HelpSession>,
    pub reminder_handles: DashMap<String, AbortHandle>,
    pub llm: Arc<LlmService>,
    pub vision: Arc<VisionManager>,
    pub video_vision: Arc<VideoVisionManager>,
    pub music: Arc<MusicService>,
    pub message_ctx_cache: Arc<MediaContextCache>,
    pub removebg: Arc<RemoveBgService>,
}

impl AppState {
    pub fn new(db: Db, config_store: ConfigStore) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .user_agent("BotDitos/3.0 (+discord)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let auto_chat_cfg = config_store.data.auto_chat.clone();
        let config = Arc::new(RwLock::new(config_store));
        let llm = Arc::new(LlmService::new(http.clone(), Arc::clone(&config)));
        let vision = Arc::new(VisionManager::new(
            http.clone(),
            Arc::clone(&config),
            Arc::clone(&llm.catalog),
        ));
        let video_vision = Arc::new(VideoVisionManager::new(
            http.clone(),
            Arc::clone(&config),
            Arc::clone(&llm.catalog),
        ));
        let music = Arc::new(MusicService::new(http.clone(), db.clone()));
        let removebg = Arc::new(RemoveBgService::new(http.clone()));

        Arc::new(Self {
            http,
            config,
            db,
            started_at: Instant::now(),
            bot_user_id: RwLock::new(None),
            bot_username: RwLock::new("Bot Ditos".into()),
            channel_history: DashMap::new(),
            seen_channel_images: DashMap::new(),
            active_trivia: DashMap::new(),
            recent_trivia_topics: Mutex::new(VecDeque::new()),
            bot_activity: DashMap::new(),
            last_user_activity: DashMap::new(),
            pending_burst: DashMap::new(),
            auto_chat_in_flight: DashSet::new(),
            auto_chat_config: RwLock::new(auto_chat_cfg),
            model_sessions: DashMap::new(),
            help_sessions: DashMap::new(),
            reminder_handles: DashMap::new(),
            llm,
            vision,
            video_vision,
            music,
            message_ctx_cache: Arc::new(MediaContextCache::new()),
            removebg,
        })
    }

    pub fn seen_images_snapshot(&self, channel_id: ChannelId) -> HashSet<String> {
        self.seen_channel_images
            .get(&channel_id)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn mark_images_seen<'a>(
        &self,
        channel_id: ChannelId,
        urls: impl IntoIterator<Item = &'a str>,
    ) {
        const MAX_SEEN_PER_CHANNEL: usize = 64;
        let mut entry = self.seen_channel_images.entry(channel_id).or_default();
        for url in urls {
            if url.is_empty() || entry.iter().any(|u| u == url) {
                continue;
            }
            entry.push_back(url.to_string());
            while entry.len() > MAX_SEEN_PER_CHANNEL {
                entry.pop_front();
            }
        }
    }
}

pub struct AppStateKey;
impl TypeMapKey for AppStateKey {
    type Value = Arc<AppState>;
}
