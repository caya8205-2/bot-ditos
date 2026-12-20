# Bot Ditos

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Serenity](https://img.shields.io/badge/Serenity-0.12-5865F2)](https://github.com/serenity-rs/serenity)
[![Songbird](https://img.shields.io/badge/Songbird-0.6-5865F2)](https://github.com/serenity-rs/songbird)
[![SQLite](https://img.shields.io/badge/SQLite-Local-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![innertube-rs](https://img.shields.io/badge/innertube--rs-0.14-DEA584?logo=rust&logoColor=white)](https://github.com/caya8205-2/innertube-rs)
[![spotstream](https://img.shields.io/badge/spotstream-0.2-1DB954?logo=spotify&logoColor=white)](https://crates.io/crates/spotstream)
[![MIT](https://img.shields.io/badge/License-MIT-white)](./LICENSE)

Bot Discord yang sekarang jalan di Rust (`v3.0.0`), dibangun pakai `serenity 0.12` dan `songbird 0.6` dengan DAVE E2EE bawaan. Awalnya proyek ini cuma satu file JavaScript sekitar 5.400 baris, sempat dipecah jadi modular JS, lalu di-port penuh ke Rust supaya musik (`innertube-rs`, `spotstream`) dan hapus background (`ort`) jalan langsung di dalam satu proses.

## Soal personality

Bot ini dikasih nama Ditos karena terinspirasi dari temen gw yang namanya Ditos. Gaya ngomong AI-nya sengaja dimodel mirip dia: bisa nyolot, receh, tapi tetap bantu jawab. Kalau mau ubah personality-nya, edit system prompt di `src/llm/prompt_builder.rs`.

## Fitur

Ada 39 command dengan prefix `d!`. Fitur `d!gen` (`civitai`) dan `ttsGoogle` sudah dihapus di `v3.0.0`.

### AI, chat, dan media

Command `d!chat` (`d!c`), tag `@Bot Ditos`, dan reply langsung ke pesan bot sama-sama masuk ke jalur chat. Memory pribadi maupun global disimpan di SQLite lewat `d!rem`, `d!rec`, dan `d!forg`, sedangkan auto-chat (beserta trigger keyword dan idle chat) diatur lewat `d!autochat`.

Untuk gambar dan video, bot membaca lampiran di pesan aktif atau pesan yang direply. Daftar provider, fallback, dan aturan routing disimpan di `config.yaml`. Model aktif bisa diganti langsung tanpa restart lewat `d!model`, dan status provider bisa dicek lewat `d!llmconfig`. Kalau model video menolak format video langsung atau sedang kena limit, bot memakai `ffmpeg` untuk mengambil grid frame sebagai fallback.

### Musik

Resolusi YouTube jalan langsung di dalam proses lewat `innertube-rs`, dengan fallback `yt-dlp` kalau stream gagal atau kena 403. Untuk Spotify Premium, `spotstream` dan `librespot` melakukan stream PCM 320kbps langsung ke Songbird setelah pairing via `d!spotauth`. Kalau `spotstream` belum di-pair, link Spotify otomatis dicocokkan ke YouTube.

Antrian sudah mendukung prefetch lagu berikutnya, cache audio lokal di disk dan SQLite, serta tombol kontrol play, pause, skip, prev, stop, dan leave (plus `d!play`, `d!seek`, `d!ff`, `d!rw`, `d!queue`, dan `d!join`).

### Fun dan utility

Command fun berisi `d!trivia` (dijawab langsung di channel, dengan `d!quizscore` dan `d!quizleaderboard`), `d!joke`, `d!poll`, `d!roll`, dan soundboard lokal `d!sb`.

Di utility, `d!removebg` (`d!mbg`) menghapus background gambar memakai `BiRefNet_lite-ONNX` lewat `ort` dan otomatis mengunduh modelnya ke `data/models/birefnet_lite.onnx` saat pertama kali dipakai. Command lainnya ada `d!ocr`, `d!w` (`weather`), `d!google` (`g`), `d!remind` (`remi`), `d!choice` (`pilih`), `d!clear` (`clr`), `d!ping`, `d!stats` (`status`), `d!si` (`serverinfo`), `d!ui` (`userinfo`), dan `d!help`.

## Struktur project

```text
bot-ditos/
├── Cargo.toml
├── start.ps1              # Launcher PowerShell (auto-build dan auto-restart)
├── start.bat              # Launcher CMD untuk Windows Startup
├── ecosystem.config.js    # Config PM2 opsional kalau mau jalan di background
├── src/
│   ├── main.rs            # Entry point, init DB, state, serenity, songbird
│   ├── config.rs          # Loader/saver config.yaml dan runtime override
│   ├── db.rs              # Schema SQLite dan migrasi otomatis dari JSON
│   ├── state.rs           # Shared AppState
│   ├── commands/          # admin/, ai/, fun/, music/, utility/
│   ├── events/            # ready, message, interaction, member
│   ├── features/          # helpers, message_context, auto_chat, reminders, removebg
│   ├── llm/               # client, catalog, thinking, router, prompt_builder, vision, video_vision
│   └── music/             # youtube, spotify, matcher, prefetch, audio_cache, player, ui
├── data/                  # bot.db, audio cache, model ONNX (diabaikan git)
├── sounds/                # Klip audio untuk d!sb
└── legacy/                # Arsip file JS tunggal 2024 (~5.400 baris)
```

## Prasyarat

- Rust toolchain (`rustup` dan `cargo`, stable).
- Di Windows, Visual Studio Build Tools (workload C++) dan CMake untuk build `libopus_sys`.
- Token bot Discord dari Discord Developer Portal.
- Opsional: `ffmpeg` di `PATH` (buat pipeline audio YouTube dan kompresi atau ekstraksi frame video), `yt-dlp` di `PATH` (fallback saat stream YouTube gagal atau 403), serta `SPOTIFY_CLIENT_ID` dan `SPOTIFY_CLIENT_SECRET` untuk metadata Spotify Web API.

## Setup dan menjalankan

Salin `env.example` menjadi `.env`, lalu isi credential yang dipakai:

```env
DISCORD_TOKEN=

# API key provider LLM (nama variabel dirujuk lewat field key_env di config.yaml)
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

Build dan jalankan langsung lewat Cargo:

```powershell
cargo run --release
```

Binary release ada di `target/release/bot-ditos.exe` (atau `target/release/bot-ditos` di Linux dan macOS). Kalau mau auto-restart 5 detik saat crash atau rebuild otomatis, pakai launcher di root repo:

```powershell
.\start.ps1             # Jalan di PowerShell, auto-restart 5 detik kalau crash
.\start.ps1 -Build      # Rebuild release dulu lalu jalan
.\start.ps1 -NoRestart  # Sekali jalan tanpa restart

start.bat               # Versi CMD (cocok buat Windows Startup)
start.bat --build       # Rebuild release dulu lalu jalan
```

Kalau build di PowerShell biasa gagal karena `link.exe` tidak ketemu atau CMake tidak mendeteksi instance Visual Studio, pakai `start.ps1 -Build` atau `start.bat --build`. Keduanya otomatis memanggil `vcvars64.bat` dan menyetel `CMAKE_GENERATOR=NMake Makefiles`.

Saat start pertama dari instalasi JS lama, bot mengimpor `settings.json`, `reminders.json`, dan `trivia-score.json` ke tabel SQLite di `data/bot.db`, lalu mengganti nama file sumbernya menjadi `*.migrated`. Untuk pairing akun Spotify Premium (`spotstream`), jalankan `d!spotauth` di Discord dari akun owner atau admin. Cache sesi disimpan di lokasi yang sama dengan `spotstream`: `SPOTSTREAM_CACHE_DIR`, lalu `%LOCALAPPDATA%\spotstream\cache`, atau `.spotstream_cache`.

Untuk menjalankan unit test:

```powershell
cargo test
```

## Versi lama

Folder `legacy/` menyimpan versi awal bot ini dari 2024 sebagai satu file JavaScript (~5.400 baris), dan dikecualikan dari statistik bahasa GitHub lewat `.gitattributes`. Kode JavaScript modular terakhir sebelum port Rust ada di branch `legacy`.

## Lisensi

[MIT](LICENSE). Bebas dipelajari, dimodif, atau dijadikan base project sendiri. Mau tulis credit boleh, tidak juga gapapa.
