use std::fs;
use std::path::{Path, PathBuf};

use crate::config::AUDIO_CACHE_DIR;

pub const MAX_CACHE_SIZE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MIN_VALID_AUDIO_BYTES: u64 = 50_000;

pub fn audio_file_path_in(dir: &Path, video_id: &str) -> PathBuf {
    let _ = fs::create_dir_all(dir);
    dir.join(format!("{video_id}.opus"))
}

pub fn temp_audio_file_path_in(dir: &Path, video_id: &str) -> PathBuf {
    let _ = fs::create_dir_all(dir);
    dir.join(format!("{video_id}.tmp.opus"))
}

pub fn get_audio_file_path(video_id: &str) -> PathBuf {
    audio_file_path_in(Path::new(AUDIO_CACHE_DIR), video_id)
}

pub fn get_temp_audio_file_path(video_id: &str) -> PathBuf {
    temp_audio_file_path_in(Path::new(AUDIO_CACHE_DIR), video_id)
}

pub fn has_audio_cache(video_id: &str) -> bool {
    let path = get_audio_file_path(video_id);
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > MIN_VALID_AUDIO_BYTES)
        .unwrap_or(false)
}

pub fn commit_audio_cache_in(dir: &Path, video_id: &str) -> bool {
    let tmp = temp_audio_file_path_in(dir, video_id);
    let final_path = audio_file_path_in(dir, video_id);
    let Ok(meta) = fs::metadata(&tmp) else {
        return false;
    };
    if meta.len() > MIN_VALID_AUDIO_BYTES && fs::rename(&tmp, &final_path).is_ok() {
        println!(
            "[AudioCache] Cache committed: {video_id}.opus ({} KB)",
            meta.len() / 1024
        );
        prune_cache_if_needed_in(dir, MAX_CACHE_SIZE_BYTES);
        return true;
    }
    let _ = fs::remove_file(&tmp);
    false
}

pub fn commit_audio_cache(video_id: &str) -> bool {
    commit_audio_cache_in(Path::new(AUDIO_CACHE_DIR), video_id)
}

pub fn discard_temp_audio_cache(video_id: &str) {
    let tmp = get_temp_audio_file_path(video_id);
    let _ = fs::remove_file(tmp);
}

pub fn prune_cache_if_needed_in(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut total = 0u64;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".opus") || name.ends_with(".tmp.opus") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            total += meta.len();
            let mtime = meta.modified().ok();
            files.push((entry.path(), meta.len(), mtime));
        }
    }
    if total <= max_bytes {
        return;
    }
    let target = (max_bytes as f64 * 0.8) as u64;
    files.sort_by_key(|(_, _, t)| *t);
    for (path, size, _) in files {
        if total <= target {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            println!("[AudioCache] Menghapus cache lama: {}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_commit_and_prune_work() {
        let dir = std::env::temp_dir().join(format!("ditos-acache-{}", rand::random::<u32>()));
        fs::create_dir_all(&dir).unwrap();

        // Too small -> discarded
        fs::write(temp_audio_file_path_in(&dir, "small"), vec![1u8; 1024]).unwrap();
        assert!(!commit_audio_cache_in(&dir, "small"));
        assert!(!audio_file_path_in(&dir, "small").exists());

        // Valid -> committed
        fs::write(temp_audio_file_path_in(&dir, "good1"), vec![1u8; 60_000]).unwrap();
        assert!(commit_audio_cache_in(&dir, "good1"));
        assert!(audio_file_path_in(&dir, "good1").exists());

        // Prune when over limit
        fs::write(audio_file_path_in(&dir, "good2"), vec![1u8; 60_000]).unwrap();
        prune_cache_if_needed_in(&dir, 80_000);
        let remaining = fs::read_dir(&dir).unwrap().count();
        assert_eq!(remaining, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
