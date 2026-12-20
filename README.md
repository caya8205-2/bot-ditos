# Bot Ditos

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Serenity](https://img.shields.io/badge/Serenity-0.12-5865F2)](https://github.com/serenity-rs/serenity)
[![Songbird](https://img.shields.io/badge/Songbird-0.6-5865F2)](https://github.com/serenity-rs/songbird)
[![SQLite](https://img.shields.io/badge/SQLite-Local-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![innertube-rs](https://img.shields.io/badge/innertube--rs-0.14-DEA584?logo=rust&logoColor=white)](https://github.com/caya8205-2/innertube-rs)
[![spotstream](https://img.shields.io/badge/spotstream-0.2-1DB954?logo=spotify&logoColor=white)](https://crates.io/crates/spotstream)
[![ONNX Runtime](https://img.shields.io/badge/ONNX_Runtime-ort-005CED)](https://ort.pyke.io/)
[![MIT](https://img.shields.io/badge/License-MIT-white)](./LICENSE)

Bot Discord modular fitur lengkap yang di-port penuh ke **Rust** (`serenity 0.12` + `songbird 0.6` dengan DAVE E2EE bawaan). Tidak ada lagi CLI adapter untuk musik atau service Python untuk remove background.

> **v3.0.0** — Full native Rust port: integrasi in-process `innertube-rs` & `spotstream`/`librespot`, `d!removebg` native ONNX (`BiRefNet_lite`), migrasi penuh JSON ke SQLite, serta penghapusan `d!gen` dan `ttsGoogle`.

---

## ⚠️ Disclaimer: Soal Personality

Bot ini dikasih nama **"Ditos"** karena terinspirasi dari temen gw yang namanya Ditos. Personality AI-nya dimodel mirip dia — bisa nyolot, bisa receh, tapi tetap helpful.

Kalau mau ubah personality-nya, edit System Prompt di **`src/llm/prompt_builder.rs`**.

---

## Fitur

### 🤖 AI Persona
- **Chat**: `d!chat` / `d!c` — ngobrol santai dengan auto-chat opsional (`d!autochat`)
- **Memory Persisten**: `d!rem`, `d!rec`, `d!forg` — disimpan di SQLite (`data/bot.db`)
- **Vision & Video**: kirim gambar atau video (kompresi H.264/ekstraksi frame via `ffmpeg` bila tersedia)
- **LLM Router**: provider dan urutan fallback diatur di `config.yaml`, ganti model live lewat `d!model`, cek status via `d!llmconfig`

### 🎵 Music Player
- **Direct Spotify In-Process**: stream 320kbps langsung dari `librespot` / `spotstream` ke Songbird (`d!spotauth` untuk pairing akun Premium)
- **YouTube Resolver In-Process**: `innertube-rs` sebagai primary resolver, dengan `yt-dlp` sebagai fallback bila stream YouTube gagal/403
- **Spotify → YouTube Matcher**: scoring system otomatis kalau `spotstream` tidak aktif
- **Prefetch & Cache**: prefetch URL lagu berikutnya, cache audio lokal + SQLite dual-index (`song_cache`, `query_index`, `spotify_youtube_map`)
- **Kontrol**: tombol interaktif Play/Pause/Skip/Stop/Seek/Prev/Leave

### 🎮 Fun & Games
- **Trivia**: `d!trivia`, `d!quizscore`, `d!quizleaderboard` (skor disimpan di SQLite)
- **Lainnya**: `d!joke`, `d!poll`, `d!roll`, `d!sb` (soundboard lokal)

### 🛠️ Utilities
- **Remove BG Native**: `d!removebg` / `d!mbg` — inferensi `BiRefNet_lite-ONNX` langsung di Rust lewat `ort` (model diunduh otomatis ke `data/models/birefnet_lite.onnx` saat pertama dipakai)
- **Lainnya**: `d!ocr`, `d!w`/`d!weather`, `d!google`, `d!remind` (SQLite), `d!choice`, `d!clear`, `d!ping`, `d!stats`, `d!si`, `d!ui`, `d!help`

> **Dihapus pada v3.0.0**: `d!gen` (`civitai`) dan `ttsGoogle`.

---

## Struktur Project

```text
bot-ditos/
├── Cargo.toml
├── src/
│   ├── main.rs            # Entry point, init DB/state/serenity/songbird
│   ├── config.rs          # Loader & saver config.yaml + runtime override
│   ├── db.rs              # SQLite schema + auto-migration JSON -> bot.db
│   ├── state.rs           # Shared AppState
│   ├── commands/          # admin/, ai/, fun/, music/, utility/
│   ├── events/            # ready, message, interaction, member
│   ├── features/          # helpers, message_context, auto_chat, reminders, removebg
│   ├── llm/               # client, catalog, thinking, router, prompt_builder, vision, video_vision
│   └── music/             # youtube, spotify, matcher, prefetch, audio_cache, player, ui
├── data/                  # Runtime data (bot.db, audio cache, models/) — gitignored
├── legacy/                # Versi JavaScript asli (dipertahankan sebagai arsip)
└── sounds/                # Audio clips untuk soundboard
```

---

## Requirements

- **Rust toolchain** (`rustup` / `cargo`, stable terbaru)
- **Windows**: Visual Studio Build Tools (C++ workload) dan **CMake** (untuk build `libopus_sys`)
- Akun Discord Developer (bot token)
- **Opsional**: `ffmpeg` di `PATH` (diperlukan untuk YouTube pipeline & video vision) dan `yt-dlp` di `PATH` (fallback jika stream YouTube gagal/403)
- **Opsional**: Spotify Developer Web API credentials (`SPOTIFY_CLIENT_ID` & `SPOTIFY_CLIENT_SECRET`) untuk metadata Spotify

---

## Setup & Menjalankan

### 1. Buat file `.env`

Copy dari [`env.example`](./env.example), lalu isi credentials yang dipakai:

```env
DISCORD_TOKEN=

# API key provider LLM (dirujuk dari field key_env di config.yaml)
NINER_LOCAL_API_KEY=
ZENMUX_API_KEY=
GROQ_API_KEY=

# Layanan opsional
WEATHER_API_KEY=
GOOGLE_CSE_KEY=
GOOGLE_CSE_CX=
SPOTIFY_CLIENT_ID=
SPOTIFY_CLIENT_SECRET=

# Override path opsional
FFMPEG_BIN=
YTDLP_BIN=
BIREFNET_MODEL_PATH=
# BIREFNET_RESOLUTION=1024
```

Semua pengaturan model, provider, routing, vision, dan auto-chat ada di `config.yaml`.

### 2. Build & Run

```powershell
cargo run --release
```

Binary hasil kompilasi ada di `target/release/bot-ditos.exe` (atau `target/release/bot-ditos` di Linux/macOS).

> **Catatan Windows (jika `link.exe` atau generator CMake belum ada di shell)**: jalankan dari *x64 Native Tools Command Prompt for VS* (atau panggil `vcvars64.bat` dulu), dan set `CMAKE_GENERATOR=NMake Makefiles` jika CMake gagal mendeteksi instance Visual Studio.

> **Spotify Direct (`spotstream`)**: setelah bot berjalan, jalankan `d!spotauth` di Discord (khusus owner/admin) untuk pairing akun Spotify Premium. Session cache disimpan di lokasi yang sama dengan `spotstream` (`SPOTSTREAM_CACHE_DIR` → `%LOCALAPPDATA%\spotstream\cache` → `.spotstream_cache`).

> **Migrasi Database Otomatis**: saat pertama kali dijalankan, bot otomatis mengimpor `settings.json`, `reminders.json`, dan `trivia-score.json` (jika ada) ke tabel SQLite di `data/bot.db` lalu me-rename file sumber menjadi `*.migrated`.

### 3. Testing

```powershell
cargo test
```

---

## Legacy

Di folder `legacy/` masih tersimpan versi awal bot ini sebagai arsip.

---

## Lisensi

[MIT](LICENSE) — bebas dipelajari, dimodif, atau dijadiin base project sendiri.
