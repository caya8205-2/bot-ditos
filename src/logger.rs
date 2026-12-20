use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};

use chrono::Utc;
use chrono_tz::Asia::Jakarta;

static BOT_NAME: OnceLock<RwLock<Option<String>>> = OnceLock::new();
static PENDING_LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn bot_name_lock() -> &'static RwLock<Option<String>> {
    BOT_NAME.get_or_init(|| RwLock::new(None))
}

fn pending_lock() -> &'static Mutex<Vec<String>> {
    PENDING_LOGS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn set_bot_name(name: impl Into<String>) {
    let name = name.into();
    if let Ok(mut guard) = bot_name_lock().write() {
        *guard = Some(name);
    }
    let pending: Vec<String> = pending_lock()
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    for msg in pending {
        write_log_line(&msg);
    }
}

pub fn format_log_timestamp() -> String {
    Utc::now()
        .with_timezone(&Jakarta)
        .format("%d/%m/%Y %H:%M:%S WIB")
        .to_string()
}

pub fn format_log_date() -> String {
    Utc::now()
        .with_timezone(&Jakarta)
        .format("%Y-%m-%d")
        .to_string()
}

pub fn format_id_datetime_now() -> String {
    let now = Utc::now().with_timezone(&Jakarta);
    let month = match now.format("%m").to_string().as_str() {
        "01" => "Januari",
        "02" => "Februari",
        "03" => "Maret",
        "04" => "April",
        "05" => "Mei",
        "06" => "Juni",
        "07" => "Juli",
        "08" => "Agustus",
        "09" => "September",
        "10" => "Oktober",
        "11" => "November",
        _ => "Desember",
    };
    format!(
        "{} {} {} {}",
        now.format("%e").to_string().trim(),
        month,
        now.format("%Y"),
        now.format("%H.%M.%S")
    )
}

pub fn log_info(msg: impl AsRef<str>) {
    let line = msg.as_ref();
    let bot_name = bot_name_lock().read().ok().and_then(|g| g.clone());
    let color = match bot_name.as_deref() {
        Some("Bot Tia") => "\x1b[35m",
        Some("Bot Ditos") => "\x1b[32m",
        _ => "\x1b[36m",
    };
    println!("{color}{line}\x1b[0m");
    if bot_name.is_some() {
        write_log_line(line);
    } else if let Ok(mut pending) = pending_lock().lock() {
        pending.push(line.to_string());
    }
}

pub fn write_log_line(text: &str) {
    let folder = bot_name_lock()
        .read()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| "_TEMP".into());
    let log_dir = PathBuf::from("Log").join(folder);
    if fs::create_dir_all(&log_dir).is_err() {
        return;
    }
    let path = log_dir.join(format!("{}.log", format_log_date()));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {text}", format_log_timestamp());
    }
}
