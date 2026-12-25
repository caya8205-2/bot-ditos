pub mod admin;
pub mod ai;
pub mod fun;
pub mod music;
pub mod utility;

use std::sync::Arc;

use serenity::all::{Context, Message};

use crate::features::helpers::report_error_to_discord;
use crate::state::AppState;

pub struct CommandMeta {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub help: Option<&'static str>,
}

pub const COMMANDS: &[CommandMeta] = &[
    // Admin
    CommandMeta { name: "autochat", aliases: &["ac"], description: "Konfigurasi Auto-Chat", help: Some("`on`/`off` · `idle on|off` · `status` · `config`") },
    CommandMeta { name: "emojicache", aliases: &["ec"], description: "Lihat, hapus, atau edit cache deskripsi custom emoji", help: Some("`list` · `clear [emoji|nama|id|all]` · `set <:nama:id> <deskripsi>`") },
    CommandMeta { name: "model", aliases: &["models", "llmmodel"], description: "Ganti model chat, vision, video, atau fallback tanpa restart", help: Some("`set <target> <model> [--save]` ubah model · `info`/`status` lihat model aktif · tanpa argumen buka selector") },
    CommandMeta { name: "spotauth", aliases: &["spotifyauth", "spotstat", "spotstatus"], description: "Cek status atau inisialisasi otorisasi Spotify Premium (spotstream)", help: None },
    CommandMeta { name: "llmconfig", aliases: &["testkeys", "keystat"], description: "Lihat konfigurasi provider LLM", help: None },
    // AI
    CommandMeta { name: "chat", aliases: &["c"], description: "Ngobrol sama Bot Ditos", help: None },
    CommandMeta { name: "code", aliases: &["dev"], description: "Bantu ngoding", help: Some("Subcommand: `ask`, `debug`, `explain`, `refactor`, `review`") },
    CommandMeta { name: "eli5", aliases: &[], description: "Explain Like I'm 5", help: None },
    CommandMeta { name: "rem", aliases: &["remember"], description: "Saved Memory kaya di ChatGPT", help: Some("`d!rem <teks>` simpan memory pribadi · `d!rem global <teks>` (atau `g`) simpan memory global") },
    CommandMeta { name: "rec", aliases: &["recall"], description: "Ngecek Saved Memory", help: Some("`d!rec` lihat memory pribadi · `d!rec global` (atau `g`) lihat memory global") },
    CommandMeta { name: "forg", aliases: &["forget"], description: "Menghapus Saved Memory, bisa hapus all atau berdasarkan nomor", help: Some("`d!forg <nomor|all>` hapus memory pribadi · `d!forg global <nomor|all>` (atau `g`) hapus memory global") },
    // Fun
    CommandMeta { name: "joke", aliases: &[], description: "Dapetin dad joke receh", help: None },
    CommandMeta { name: "poll", aliases: &["vote"], description: "Buat poll sederhana di channel", help: Some("Format: `d!poll <durasi>; <pertanyaan>; <opsi 1>; <opsi 2>...` · durasi s/m/h/d") },
    CommandMeta { name: "trivia", aliases: &["quiz"], description: "Random trivia question (jawab lewat reply)", help: None },
    CommandMeta { name: "quizscore", aliases: &["qscore"], description: "Cek skor trivia", help: None },
    CommandMeta { name: "quizleaderboard", aliases: &["qlb"], description: "Cek leaderboard trivia", help: None },
    CommandMeta { name: "roll", aliases: &["dice"], description: "Roll a Dice", help: None },
    CommandMeta { name: "sb", aliases: &[], description: "Putar soundboard (list: acumalaka, ahlele, tengkorak, ahaha)", help: Some("Pilihan: `acumalaka`, `ahlele`, `tengkorak`, `ahaha`") },
    // Music
    CommandMeta { name: "play", aliases: &["p"], description: "Setel lagu dari YouTube/Spotify", help: None },
    CommandMeta { name: "skip", aliases: &["s"], description: "Skip lagu yang lagi diputer", help: None },
    CommandMeta { name: "stop", aliases: &["dc", "disconnect"], description: "Stop musik & bersihkan antrian", help: None },
    CommandMeta { name: "leave", aliases: &[], description: "Leave vois", help: None },
    CommandMeta { name: "join", aliases: &[], description: "Suruh bot masuk voice channel", help: None },
    CommandMeta { name: "queue", aliases: &["q"], description: "Liat antrian lagu", help: None },
    CommandMeta { name: "previous", aliases: &["prev", "back"], description: "Putar lagu sebelumnya", help: None },
    CommandMeta { name: "seek", aliases: &[], description: "Lompat ke timestamp tertentu (contoh: d!seek 02:30 atau d!seek 150)", help: None },
    CommandMeta { name: "ff", aliases: &["forward"], description: "Fast-forward lagu beberapa detik ke depan (default 10s)", help: None },
    CommandMeta { name: "rw", aliases: &["rewind"], description: "Rewind lagu beberapa detik ke belakang (default 10s)", help: None },
    // Utility
    CommandMeta { name: "choice", aliases: &["pilih"], description: "Minta bot milihin sesuatu dari opsi yang dikasih", help: None },
    CommandMeta { name: "clear", aliases: &["clr"], description: "Hapus history chat (sama bot) di channel ini", help: None },
    CommandMeta { name: "google", aliases: &["g"], description: "Google search, nanti bot kasih 3 hasil teratas dengan bantuan AI", help: None },
    CommandMeta { name: "help", aliases: &[], description: "Menampilkan semua command", help: None },
    CommandMeta { name: "ocr", aliases: &[], description: "Extract text dari gambar", help: None },
    CommandMeta { name: "ping", aliases: &[], description: "Cek latency bot", help: None },
    CommandMeta { name: "remind", aliases: &["remi"], description: "Setel pengingat sederhana (contoh: d!remind 10m minum obat)", help: Some("`list`/`ls` lihat reminder · `cancel`/`del`/`rm <id>` batalkan reminder") },
    CommandMeta { name: "removebg", aliases: &["mbg"], description: "Hapus background gambar (native BiRefNet ONNX)", help: None },
    CommandMeta { name: "serverinfo", aliases: &["si"], description: "Info server", help: None },
    CommandMeta { name: "stats", aliases: &["status"], description: "Cek status bot dan resource usage", help: None },
    CommandMeta { name: "userinfo", aliases: &["ui"], description: "Info user", help: None },
    CommandMeta { name: "w", aliases: &["weather"], description: "Cek cuaca di lokasi tertentu", help: None },
];

pub async fn dispatch(
    ctx: &Context,
    state: &Arc<AppState>,
    msg: &Message,
    cmd_name: &str,
    args: &[String],
    prefix: &str,
) -> bool {
    let res = match cmd_name {
        // Admin
        "autochat" | "ac" => admin::autochat::execute(ctx, state, msg, args).await,
        "emojicache" | "ec" => admin::emojicache::execute(ctx, state, msg, args).await,
        "model" | "models" | "llmmodel" => admin::model::execute(ctx, state, msg, args).await,
        "spotauth" | "spotifyauth" | "spotstat" | "spotstatus" => {
            admin::spotauth::execute(ctx, state, msg, args).await
        }
        "llmconfig" | "testkeys" | "keystat" => admin::llmconfig::execute(ctx, state, msg).await,
        // AI
        "chat" | "c" => ai::chat::execute(ctx, state, msg, args).await,
        "code" | "dev" => ai::code::execute(ctx, state, msg, args).await,
        "eli5" => ai::eli5::execute(ctx, state, msg, args).await,
        "rem" | "remember" => ai::rem::execute(ctx, state, msg, args).await,
        "rec" | "recall" => ai::rec::execute(ctx, state, msg, args).await,
        "forg" | "forget" => ai::forg::execute(ctx, state, msg, args).await,
        // Fun
        "joke" => fun::joke::execute(ctx, state, msg).await,
        "poll" | "vote" => fun::poll::execute(ctx, state, msg, prefix).await,
        "trivia" | "quiz" => fun::trivia::execute(ctx, state, msg).await,
        "quizscore" | "qscore" => fun::quizscore::execute(ctx, state, msg).await,
        "quizleaderboard" | "qlb" => fun::quizleaderboard::execute(ctx, state, msg).await,
        "roll" | "dice" => fun::roll::execute(ctx, state, msg, args).await,
        "sb" => fun::soundboard::execute(ctx, msg, args).await,
        // Music
        "play" | "p" => music::play::execute(ctx, state, msg, args).await,
        "skip" | "s" => music::skip::execute(ctx, state, msg).await,
        "stop" | "dc" | "disconnect" => music::stop::execute(ctx, state, msg).await,
        "leave" => music::leave::execute(ctx, state, msg).await,
        "join" => music::join::execute(ctx, state, msg).await,
        "queue" | "q" => music::queue::execute(ctx, state, msg).await,
        "previous" | "prev" | "back" => music::prev::execute(ctx, state, msg).await,
        "seek" => music::seek::execute(ctx, state, msg, args).await,
        "ff" | "forward" => music::ff::execute(ctx, state, msg, args).await,
        "rw" | "rewind" => music::rw::execute(ctx, state, msg, args).await,
        // Utility
        "choice" | "pilih" => utility::choice::execute(ctx, state, msg, prefix).await,
        "clear" | "clr" => utility::clear::execute(ctx, state, msg).await,
        "google" | "g" => utility::google::execute(ctx, state, msg, args).await,
        "help" => utility::help::execute(ctx, state, msg).await,
        "ocr" => utility::ocr::execute(ctx, state, msg).await,
        "ping" => utility::ping::execute(ctx, msg).await,
        "remind" | "remi" => utility::remind::execute(ctx, state, msg, args, prefix).await,
        "removebg" | "mbg" => utility::removebg::execute(ctx, state, msg).await,
        "serverinfo" | "si" => utility::serverinfo::execute(ctx, state, msg).await,
        "stats" | "status" => utility::stats::execute(ctx, state, msg).await,
        "userinfo" | "ui" => utility::userinfo::execute(ctx, state, msg).await,
        "w" | "weather" => utility::weather::execute(ctx, state, msg, args).await,
        _ => return false,
    };

    if let Err(e) = res {
        eprintln!("[Command:{cmd_name}] Error: {e}");
        report_error_to_discord(ctx, &format!("Command `{cmd_name}` error: {e}")).await;
    }
    true
}
