use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rand::Rng;
use regex::Regex;
use serde_json::json;
use serenity::all::{Context, Message};

use crate::db::now_ms;
use crate::features::helpers::save_to_channel_history;
use crate::state::{ActiveTrivia, AppState};

const CATEGORIES: &[&str] = &[
    "anime/manga", "video games", "teknologi/programming", "sejarah dunia", "pop culture/music",
    "sains/fisika", "geografi", "film/series", "olahraga", "mitologi", "makanan/kuliner",
    "biologi/alam", "matematika",
];

fn subtopics_for(cat: &str) -> &'static [&'static str] {
    match cat {
        "anime/manga" => &["karakter side character yang underrated", "studio animasi atau mangaka terkenal", "judul anime/manga yang punya twist ending", "teknik atau power system unik"],
        "video games" => &["game developer atau publisher", "Easter egg atau secret terkenal", "game dengan mechanic unik", "soundtrack atau composer game"],
        "teknologi/programming" => &["programming language dan penciptanya", "algoritma atau data structure", "tech company dan founder", "konsep computer science fundamental"],
        "sejarah dunia" => &["penemuan atau inventor", "perang atau konflik besar", "peradaban kuno", "peristiwa bersejarah abad 20"],
        "pop culture/music" => &["band atau grup musik", "album ikonik", "music genre dan asal-usulnya", "penyanyi solo terkenal"],
        "sains/fisika" => &["hukum fisika atau rumus terkenal", "ilmuwan dan penemuannya", "fenomena alam", "partikel subatomik"],
        "geografi" => &["negara dan ibukotanya", "landmark terkenal", "gunung atau sungai terpanjang", "pulau atau kepulauan"],
        "film/series" => &["director terkenal", "aktor/aktris pemenang Oscar", "franchise film populer", "series TV ikonik"],
        "olahraga" => &["atlet legendaris", "rekor dunia", "turnamen terkenal", "aturan unik dalam olahraga"],
        "mitologi" => &["dewa/dewi mitologi", "makhluk mitologi", "legenda terkenal", "senjata mitologis"],
        "makanan/kuliner" => &["hidangan khas negara", "chef terkenal", "teknik memasak", "minuman khas"],
        "biologi/alam" => &["spesies hewan unik", "ekosistem", "proses biologis", "fakta evolusi"],
        "matematika" => &["matematikawan terkenal", "teorema matematika", "konstanta matematika", "teka-teki matematika"],
        _ => &["fakta unik", "pengetahuan umum"],
    }
}

pub async fn execute(ctx: &Context, state: &Arc<AppState>, msg: &Message) -> anyhow::Result<()> {
    let channel_id = msg.channel_id;
    if state.active_trivia.contains_key(&channel_id) {
        msg.reply(
            &ctx.http,
            "Masih ada trivia yang belum dijawab di channel ini! Jawab dulu atau tunggu timeout.",
        )
        .await?;
        return Ok(());
    }

    channel_id
        .say(&ctx.http, "⏳ Bentar, lagi bikin pertanyaan trivia...")
        .await?;

    let (category, subtopic, difficulty) = {
        let mut recent = state.recent_trivia_topics.lock().unwrap();
        let avail: Vec<&str> = CATEGORIES
            .iter()
            .copied()
            .filter(|c| !recent.iter().any(|r| r == *c))
            .collect();
        let pool = if avail.is_empty() { CATEGORIES } else { &avail };
        let mut rng = rand::thread_rng();
        let cat = pool[rng.gen_range(0..pool.len())];
        recent.push_back(cat.to_string());
        while recent.len() > 5 {
            recent.pop_front();
        }
        let subs = subtopics_for(cat);
        let sub = subs[rng.gen_range(0..subs.len())];
        let diffs = ["mudah tapi gak terlalu mainstream", "medium difficulty", "agak challenging"];
        let diff = diffs[rng.gen_range(0..diffs.len())];
        (cat, sub, diff)
    };

    let completion = state
        .llm
        .call_with_fallback(|_| {
            json!({
                "messages": [
                    {
                        "role": "system",
                        "content": "Kamu adalah quiz master yang membuat pertanyaan trivia yang akurat secara fakta.\nFormat harus:\nPERTANYAAN: [pertanyaan]\nJAWABAN: [jawaban sangat singkat, 1-2 kata]\nHINT: [hint jelas]\nEXPLANASI: [penjelasan singkat 1-2 kalimat]\nHindari pertanyaan terlalu mainstream. Jawaban harus akurat dan maksimal 1-2 kata."
                    },
                    {
                        "role": "user",
                        "content": format!("Bikin 1 pertanyaan trivia tentang: {category}\nFokus ke sub-topik: {subtopic}\nLevel kesulitan: {difficulty}\nCari fakta unik atau angle berbeda.")
                    }
                ],
                "temperature": 0.95,
                "max_tokens": 250
            })
        })
        .await;

    let response = match completion {
        Ok(r) => r.content.unwrap_or_default(),
        Err(_) => {
            msg.reply(&ctx.http, "Error pas bikin trivia, coba lagi").await?;
            return Ok(());
        }
    };

    static Q_RE: OnceLock<Regex> = OnceLock::new();
    static A_RE: OnceLock<Regex> = OnceLock::new();
    static H_RE: OnceLock<Regex> = OnceLock::new();
    static E_RE: OnceLock<Regex> = OnceLock::new();
    let q = Q_RE.get_or_init(|| Regex::new(r"(?i)PERTANYAAN:\s*(.+)").unwrap()).captures(&response).map(|c| c[1].trim().to_string());
    let a = A_RE.get_or_init(|| Regex::new(r"(?i)JAWABAN:\s*(.+)").unwrap()).captures(&response).map(|c| c[1].trim().to_lowercase());
    let hint = H_RE.get_or_init(|| Regex::new(r"(?i)HINT:\s*(.+)").unwrap()).captures(&response).map(|c| c[1].trim().to_string()).unwrap_or_else(|| "Gak ada hint :stuck_out_tongue_winking_eye:".into());
    let explanation = E_RE.get_or_init(|| Regex::new(r"(?i)EXPLANASI:\s*(.+)").unwrap()).captures(&response).map(|c| c[1].trim().to_string());

    let (Some(question), Some(answer)) = (q, a) else {
        msg.reply(&ctx.http, "Gagal parse pertanyaan, coba lagi").await?;
        return Ok(());
    };

    let content = format!(
        "**🎯 TRIVIA TIME!**\n\n**Pertanyaan:** {question}\n\n⏱️ Waktu: 30 detik\n💡 Ketik jawaban lu langsung di chat!"
    );
    channel_id.say(&ctx.http, &content).await?;
    save_to_channel_history(state, channel_id, content, "Bot Ditos", "assistant", None);

    let ctx_hint = ctx.clone();
    let state_hint = Arc::clone(state);
    let hint_clone = hint.clone();
    let hint_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        if state_hint.active_trivia.contains_key(&channel_id) {
            let _ = channel_id.say(&ctx_hint.http, format!("💡 **Hint:** {hint_clone}")).await;
        }
    });

    let ctx_to = ctx.clone();
    let state_to = Arc::clone(state);
    let to_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        if let Some((_, data)) = state_to.active_trivia.remove(&channel_id) {
            let extra = data
                .explanation
                .map(|e| format!("\n🧠 {e}"))
                .unwrap_or_default();
            let timeout_msg = format!(
                "⏰ **Waktu habis!**\nJawaban yang bener: **{}**\nGak ada yang bisa jawab, coba lagi ya!{extra}",
                data.answer
            );
            let _ = channel_id.say(&ctx_to.http, &timeout_msg).await;
            save_to_channel_history(&state_to, channel_id, timeout_msg, "Bot Ditos", "assistant", None);
        }
    });

    state.active_trivia.insert(
        channel_id,
        ActiveTrivia {
            answer,
            explanation,
            start_time_ms: now_ms(),
            hint_handle: hint_task.abort_handle(),
            timeout_handle: to_task.abort_handle(),
        },
    );
    Ok(())
}
