use std::sync::Arc;

use dashmap::{DashMap, DashSet};
use tokio::sync::Semaphore;

use crate::db::Db;
use crate::music::youtube::YoutubeService;

#[derive(Debug, Clone)]
pub struct PrefetchedAudio {
    pub audio_url: String,
    pub expiry: i64,
}

pub struct PrefetchManager {
    youtube: Arc<YoutubeService>,
    db: Db,
    sem: Arc<Semaphore>,
    in_flight: Arc<DashSet<String>>,
    prefetched: Arc<DashMap<String, PrefetchedAudio>>,
}

impl PrefetchManager {
    pub fn new(youtube: Arc<YoutubeService>, db: Db) -> Self {
        Self {
            youtube,
            db,
            sem: Arc::new(Semaphore::new(2)),
            in_flight: Arc::new(DashSet::new()),
            prefetched: Arc::new(DashMap::new()),
        }
    }

    pub fn get_prefetched(&self, video_id: &str) -> Option<PrefetchedAudio> {
        self.prefetched.get(video_id).map(|v| v.clone())
    }

    pub fn consume(&self, video_id: &str) {
        self.prefetched.remove(video_id);
    }

    pub fn schedule(&self, video_ids: Vec<String>) {
        for vid in video_ids.into_iter().take(5) {
            if self.in_flight.contains(&vid) || self.prefetched.contains_key(&vid) {
                continue;
            }
            if let Some(cached) = self.db.get_song_by_id(&vid) {
                if cached.is_url_fresh() {
                    if let Some(url) = cached.audio_url {
                        self.prefetched.insert(
                            vid,
                            PrefetchedAudio {
                                audio_url: url,
                                expiry: cached.audio_url_expiry,
                            },
                        );
                        continue;
                    }
                }
            }
            self.in_flight.insert(vid.clone());
            let yt = Arc::clone(&self.youtube);
            let db = self.db.clone();
            let sem = Arc::clone(&self.sem);
            let in_flight = Arc::clone(&self.in_flight);
            let prefetched = Arc::clone(&self.prefetched);
            tokio::spawn(async move {
                let _permit = sem.acquire().await;
                if let Ok(audio) = yt.resolve_audio_url(&vid).await {
                    prefetched.insert(
                        vid.clone(),
                        PrefetchedAudio {
                            audio_url: audio.url.clone(),
                            expiry: audio.expiry,
                        },
                    );
                    if db.get_song_by_id(&vid).is_some() {
                        db.refresh_song_url(&vid, &audio.url);
                    }
                }
                in_flight.remove(&vid);
            });
        }
    }
}
