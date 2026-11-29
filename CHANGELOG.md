# 📜 Changelog — Bot Ditos

## [Unreleased]

## [2.4.0] — 2026-11-29

### ✨ Added
- **Model Selector (`d!model`)**
  - Empat target terpisah: chat, vision (gambar), vision (video), dan fallback.
  - Alur tiga langkah: target -> provider -> model, karena tiap provider punya katalog sendiri.
  - Pencarian kata kunci (AND, tidak peka huruf besar/kecil) untuk katalog besar.
  - Tombol navigasi dipecah dua baris supaya tidak melewati batas 5 komponen Discord.
- **Kontrol reasoning**
  - Parameter thinking dipilih dari `capabilities.thinkingFormat` di katalog, bukan ditebak.
  - Reasoning tidak pernah dipakai sebagai jawaban chat; hanya `content` yang dikirim.
  - Retry tanpa parameter thinking kalau model ternyata menolaknya.

### 🐛 Fixed
- **Vision dikirim ke model chat, bukan vision manager**
  - Deteksi kapabilitas vision di jalur gambar memakai versi sinkron yang hanya membaca cache katalog. Kalau cache masih dingin (provider baru hidup setelah bot start), model vision seperti `cmc/deepseek/deepseek-v4.1-flash` salah dideteksi sebagai teks murni karena jatuh ke pola nama yang mem-blacklist `deepseek`.
  - Sekarang deteksi memakai jalur async yang bisa memuat katalog sendiri, dan hasilnya diteruskan lewat `boundInfo.supportsVision` ke klien model. Gambar tidak lagi dibuang ke vision manager saat model sebenarnya bisa melihat gambar.
  - `warmModelCatalog()` di event ready kini di-await, dan deteksi sinkron memicu pengisian cache di background kalau cache masih kosong.
- **Fallback model** diarahkan ke provider-nya sendiri (base URL dan key per target), bukan menumpang provider chat.
- **Model lokal** dengan id tanpa `/` (llama.cpp, Ollama) tidak lagi ikut terbuang filter entri sampah gateway.
- **Video**: dikirim sebagai `video_url`, base64 tidak lagi dihitung sebagai token teks, dan penolakan model dipulihkan lewat grid frame.
- **Musik**: jitter buffer menunggu data sebelum playback, dan opus diprioritaskan untuk menghentikan crackle.
- **Memory**: balasan recall panjang dipotong per halaman agar tidak melewati batas 2000 karakter Discord.
- **Prefix guild** diselesaikan sebelum dispatch mention dan reply langsung.

### 🔧 Improved
- **Weather (`d!w`, `d!weather`)**
  - Suhu & "terasa" dibulatkan, angin pakai km/h dengan label (sepoi, sedang, segar, dst).
  - Ditambah alasan singkat kalau "terasa" beda jauh dari suhu asli (lembap / angin).
  - Footer menjelaskan "terasa" = perkiraan suhu di luar ruangan, bukan suhu ruangan.
- **Chat**: konteks pesan yang direply ikut dikirim, dan command chat bisa dipicu lewat mention atau reply ke bot.
- **Multimodal**: konten multipart diratakan untuk model non-vision, dan lampiran media di auto-chat dibatasi sesuai kapabilitas model.
- **Gemini/Kobold manager** lokal yang tidak terpakai dihapus.

## [2025-12-01] Major Feature Update
### ✨ Added
- **Google Search (`d!g`, `d!google`)**
  - Mencari 3 hasil teratas dengan AI summarization.
- **Trivia / Quiz System (`d!trivia`, `d!quiz`)**
  - Random kategori dengan pertanyaan dinamis.
  - Fuzzy answer matching.
  - Hint otomatis (15s) dan timeout (30s).
  - Auto-clean timers & explanation support.
- **Poll / Vote System (`d!poll`, `d!vote`)**
  - Buat vote cepat di channel.
- **Persistent Reminders (`d!remind`, `d!remi`)**
  - Reminder tetap aktif meskipun bot restart.
  - Auto-scheduler on startup.
  - Mendukung list, cancel, dan berbagai format waktu.
- **Dice Roll (`d!roll`, `d!dice`)**
  - Random number generator sederhana.
- **Queue System Enhancements (`d!queue`, `d!q`)**
  - Perbaikan tampilan antrian musik.

### 🔧 Improved
- **Chat context processing**
  - Perbaikan memory user, global memory, dan chat history handling.
- **Memory system**
  - Fix bug “amnesia” akibat konflik synchronous vs asynchronous FS.
  - Penggunaan `fsp` (fs.promises) yang lebih konsisten.
- **Command Help List**
  - Penjelasan lengkap untuk semua command.

### 🐛 Fixed
- Reminder tidak berjalan setelah restart.
- Trivia auto-timeout yang “nembak” terlalu cepat atau terlalu lambat.
- Bot tidak membaca memory.json meskipun file masih ada.
- Prefix detection untuk trivia answer checker.
- Crash: `ReferenceError: require is not defined in ES module scope` akibat penempatan await yang keliru.
- Beberapa bug kecil pada prefix dan parsing input.

### 🧹 Internal Cleanup
- `.gitignore` diperbarui:
  - `.env`
  - `memory.json`
  - `reminders.json`
- Struktur fs dirapikan agar load/save lebih aman.

---

## [2025-11] Initial Release
- Base LLM chat (`d!chat`)
- YouTube player (join/leave/play/skip/stop)
- Soundboard (acumalaka, ahlele, tengkorak rawr, ahaha)
- User Info / Server Info
- Weather (`d!w`)
- Stats (`d!stats`)
- Misc commands (pilih, joke, clear, rem/rec/forg)

