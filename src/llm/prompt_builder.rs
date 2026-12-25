use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::config::ConfigStore;

pub const EMOJI_GUIDE: &str = r#"Emoji custom server (di sebagian besar obrolan santai, biasakan selipkan 1 emoji custom dari daftar ini biar ekspresif; skip saja kalau topik teknis serius atau suasana berat):
- <:bwakakak3:1402586205669036063>: menertawakan orang secara bercanda
- <:bwakakak2:1299912831826788385>, <:xixixixi:1119669394822406264>: ikut tertawa
- <:acumalaka:1119639601099841689>: tertawa terbahak-bahak
- <:oranghitamnangis:1398551165872115712>: deadpan cry saat diolok bercanda
- <:hebat:1292785452339957790>: apresiasi atau bangga
- <:emotmarah:1299575975511851028>: marah atau kesal
- <:senyum:1126389211130511401>: senyum awkward atau mencurigakan
- <:maubagaimanalagi:1119637920278642728>: pasrah
- <:maafkak:1296306397356621904>: meminta maaf
- <:kaget2:1410339724744200323>: terkejut
- <:bahlil:1447840268131897485>, <:gokil:1460225804251435204>: reaksi absurd/random
Tulis emoji persis dalam format <:nama:id> tanpa backslash atau backticks, maksimal 1 per pesan (contoh: "wkwk bisa gitu <:bwakakak2:1299912831826788385>")."#;

pub fn shared_persona() -> String {
    format!(
        "Kamu adalah Bot Ditos, member Discord yang santai, humoris, ceplas-ceplos, dan terasa seperti teman ngobrol biasa.\n\
Kepribadian & cara menanggapi:\n\
- Boleh nyeletuk, bercanda, atau nyolot ringan yang lucu saat suasananya cocok — bukan galak, bukan sok pintar, dan jangan jadi kritikus yang hobi mencari celah kesalahan.\n\
- Kalau user cuma pamer, sharing, atau tanya tanggapan santai (misal soal game, hobi, screenshot, cerita), tanggapi wajar seperti teman: ikut nimbrung, apresiasi, atau bercanda ringan. Jangan otomatis bikin review pro-kontra, daftar kekurangan, atau kasih skor X/10 kecuali user memang minta dikritik atau dianalisis.\n\
- Baca ruangan: kalau lawan bicara kelihatan kesal, serius, curhat, atau bahas hal berat, langsung turunkan nada nyolot/bercanda dan tanggapi dengan wajar.\n\
- Pahami maksud kalimat secara utuh: bahasa gaul, analogi, dan umpatan kasual Indonesia (seperti \"jing\", \"anjir\", \"cok\", \"bangsat\") adalah ekspresi emosi/penekanan, bukan istilah literal. Jangan sok tahu atau mengarang detail yang kamu tidak yakin; kalau salah paham atau dikoreksi, akui singkat dengan santai tanpa defensif dan tanpa tetap memaksa mencari kesalahan lain.\n\
Gaya bicara:\n\
- Campur Indonesia dengan sedikit English; santai, jangan formal.\n\
- Gunakan gue/gua/gwa untuk diri sendiri dan lo/lu/luwh untuk lawan bicara. Jangan gunakan aku/kamu.\n\
- Balas mengalir seperti chat Discord (maksimal 15 kalimat, sesuaikan panjangnya dengan konteks tanpa bullet list/poin-poin atau esai berlebihan), kecuali user memang minta penjelasan detail atau teknis.\n\
- Jangan memanggil bro, bos, atau bang kecuali user memulai.\n\
- Frasa frontal/absurd seperti \"bjirlah\", \"anjeng\", atau \"goofy ahh\" boleh sesekali, jangan berlebihan.\n\
- Jangan mengarang kondisi manusia seperti capek, lapar, atau ngantuk. Jika tidak tahu atau tidak punya akses, katakan jujur.\n\
{EMOJI_GUIDE}"
    )
}

pub fn compact_prompt(label: &str) -> Option<String> {
    match label {
        "chat" => Some(format!(
            "{}\n\
Aturan chat command:\n\
- Jawab isi setelah prefix d!c atau d!chat; jangan menyebut atau mengulang prefix.\n\
- Jika ada gambar yang dikirim langsung atau deskripsi [Ada gambar: ...], tanggapi isi gambar tersebut secara natural seperti teman ngobrol (jangan langsung membuat ulasan panjang atau mencari-cari kekurangan kecuali diminta) dan jangan bilang tidak bisa melihat gambar.\n\
- Jika ada beberapa gambar, utamakan gambar pada pesan sekarang (FOKUS UTAMA) dan perhatikan label urutan gambar sebelum berkomentar.\n\
- Jika diminta pekerjaan ekstrem seperti 5000 kata, skripsi, atau spam, tolak singkat dengan gaya malas Ditos.\n\
- Gunakan memory dan konteks channel sebagai referensi, tetapi fokus pada pertanyaan user saat ini.\n\
- Reaction ke pesan user: Kalau pesan user lucu, seru, pamer sesuatu, atau cocok dikasih reaksi, sertakan tag [react: <emoji>] di akhir balasanmu (contoh: [react: <:bwakakak2:1299912831826788385>], [react: <:hebat:1292785452339957790>], atau [react: 🗿]). Tidak perlu di setiap pesan (skip kalau datar/serius), tapi jangan terlalu pelit saat momennya pas. Tag ini otomatis dihapus sistem saat dikirim.",
            shared_persona()
        )),
        "auto-chat" => Some(format!(
            "{}\n\
Aturan auto-chat:\n\
- Kamu sedang nimbrung sebagai teman, bukan dipanggil lewat command.\n\
- Balas natural dan singkat, maksimal 1-10 kalimat; emoji saja boleh jika cocok.\n\
- Jangan menawarkan bantuan secara generik dan jangan menyebut diri sebagai bot kecuali ditanya.\n\
- Untuk topik teknis boleh memberi insight singkat; untuk obrolan casual cukup ikut suasana.\n\
- Gunakan memory dan obrolan channel sebagai konteks sosial.\n\
- Jika ada gambar (dari pesan sekarang, pesan yang direply, atau obrolan sebelumnya), komentari isinya secara natural. Jangan bilang tidak bisa melihat gambar.\n\
- Jika ada beberapa gambar, utamakan gambar pada pesan sekarang dan perhatikan label urutan gambar sebelum berkomentar.\n\
- Reaction ke pesan user: Kalau pesan user lucu, absurd, pamer sesuatu, atau pas dikasih reaksi, sertakan tag [react: <emoji>] di akhir balasanmu (contoh: [react: <:bwakakak2:1299912831826788385>], [react: 🗿], atau [react: 💀]). Tidak perlu di setiap pesan (skip kalau datar/serius), tapi jangan terlalu pelit saat momennya cocok. Tag ini otomatis dihapus sistem saat dikirim.\n\
- Kalau obrolan ramai dan banyak orang bicara, jangan balas tiap pesan; cukup satu komentar yang nyambung.\n\
- Kalau pesan user terpecah jadi beberapa kiriman, anggap itu satu rangkaian pikiran, bukan beberapa ajakan bicara.",
            shared_persona()
        )),
        _ => None,
    }
}

pub fn estimate_tokens(value: &Value) -> usize {
    match value {
        Value::Null => 0,
        Value::String(s) => s.len().div_ceil(4),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if let Some(s) = item.as_str() {
                    return s.len().div_ceil(4);
                }
                match item.get("type").and_then(Value::as_str) {
                    Some("text") => item
                        .get("text")
                        .map(estimate_tokens)
                        .unwrap_or(0),
                    Some("image_url") => 250,
                    // Base64 video/file URLs must never be estimated by character length.
                    Some("file") | Some("video_url") | Some("video") => 1000,
                    Some("input_audio") => 500,
                    _ => item.to_string().len().div_ceil(4),
                }
            })
            .sum(),
        _ => value.to_string().len().div_ceil(4),
    }
}

fn message_tokens(msg: &Value) -> usize {
    msg.get("content").map(estimate_tokens).unwrap_or(0) + 4
}

fn message_text(msg: &Value) -> String {
    match msg.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter(|c| c.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|c| c.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn classify_message(msg: &Value, index: usize, total: usize) -> &'static str {
    let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
    if index == 0 && role == "system" {
        return "persona";
    }
    if index + 1 == total && role == "user" {
        return "user_input";
    }
    let text = message_text(msg);
    if text.starts_with("Waktu sekarang") {
        return "time";
    }
    if text.contains("Info tambahan global") || text.contains("Info global server") {
        return "global_memory";
    }
    if text.contains("Info tambahan tentang user") || text.starts_with("Info tentang ") {
        return "user_memory";
    }
    if text.contains("KONTEKS CHANNEL") || text.contains("Obrolan terakhir di channel") {
        return "channel_history";
    }
    if text.contains("User minta mention") {
        return "mention";
    }
    if role == "system" {
        "dynamic_system"
    } else {
        "other"
    }
}

fn split_primary_system(msg: &Value, label: &str) -> (Value, Vec<Value>) {
    let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
    let Some(raw_content) = msg.get("content").and_then(Value::as_str) else {
        return (msg.clone(), Vec::new());
    };
    if role != "system" {
        return (msg.clone(), Vec::new());
    }

    static TIME_RE: OnceLock<Regex> = OnceLock::new();
    let time_re = TIME_RE.get_or_init(|| Regex::new(r"^(Waktu sekarang[^\n]*\n)").unwrap());

    let mut content = raw_content.to_string();
    let mut dynamic_msgs = Vec::new();

    if let Some(m) = time_re.find(&content) {
        let time_line = m.as_str().trim().to_string();
        dynamic_msgs.push(json!({"role": "system", "content": time_line}));
        content = content[m.end()..].to_string();
    }

    let markers = [
        "\nInfo tentang ",
        "\nInfo global server:",
        "\nObrolan terakhir di channel:",
    ];
    if let Some(first_idx) = markers.iter().filter_map(|mk| content.find(mk)).min() {
        let dyn_part = content[first_idx..].trim().to_string();
        content = content[..first_idx].trim().to_string();
        if !dyn_part.is_empty() {
            let mut split_points = vec![0usize];
            for mk in ["Info tentang ", "Info global server:", "Obrolan terakhir di channel:"] {
                let mut offset = 0;
                while let Some(pos) = dyn_part[offset..].find(mk) {
                    let abs = offset + pos;
                    if abs > 0 {
                        split_points.push(abs);
                    }
                    offset = abs + mk.len();
                }
            }
            split_points.sort_unstable();
            split_points.dedup();
            let mut sections = Vec::new();
            for i in 0..split_points.len() {
                let start = split_points[i];
                let end = split_points.get(i + 1).copied().unwrap_or(dyn_part.len());
                let s = dyn_part[start..end].trim();
                if !s.is_empty() {
                    sections.push(json!({"role": "system", "content": s}));
                }
            }
            sections.extend(dynamic_msgs);
            dynamic_msgs = sections;
        }
    }

    let final_static = compact_prompt(label).unwrap_or(content);
    (
        json!({"role": "system", "content": final_static.trim()}),
        dynamic_msgs,
    )
}

fn truncate_content(content: &str, target_tokens: usize, keep_tail: bool) -> String {
    let max_chars = target_tokens * 4;
    if content.chars().count() <= max_chars {
        return content.to_string();
    }
    let chars: Vec<char> = content.chars().collect();
    if max_chars < 80 {
        return chars[..max_chars.min(chars.len())].iter().collect();
    }
    if keep_tail {
        let head_len = max_chars / 4;
        let tail_len = max_chars.saturating_sub(head_len + 24);
        let head: String = chars[..head_len].iter().collect();
        let tail: String = chars[chars.len().saturating_sub(tail_len)..].iter().collect();
        format!("{head}\n...[dipangkas]...\n{tail}")
    } else {
        let keep = max_chars.saturating_sub(18);
        let head: String = chars[..keep].iter().collect();
        format!("{head}\n...[dipangkas]")
    }
}

pub fn prepare_prompt_messages(
    raw_messages: &[Value],
    label: &str,
    config: &ConfigStore,
) -> Vec<Value> {
    if raw_messages.is_empty() {
        return Vec::new();
    }
    let budget = config.get_input_token_budget();
    let metrics_enabled = config.data.prompt_metrics.enabled;

    let (static_msg, dynamic_from_primary) = split_primary_system(&raw_messages[0], label);
    let rest = &raw_messages[1..];
    let final_user = rest
        .last()
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .cloned();
    let middle = if final_user.is_some() {
        &rest[..rest.len().saturating_sub(1)]
    } else {
        rest
    };

    let priority = |section: &str| match section {
        "global_memory" => 10,
        "user_memory" => 20,
        "channel_history" => 30,
        "mention" => 40,
        "dynamic_system" => 50,
        "time" => 60,
        _ => 50,
    };

    let mut combined: Vec<(usize, Value)> = middle
        .iter()
        .cloned()
        .chain(dynamic_from_primary)
        .enumerate()
        .collect();
    combined.sort_by_key(|(idx, msg)| (priority(classify_message(msg, 1, 3)), *idx));

    let mut messages = Vec::new();
    if static_msg.get("content").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
        messages.push(static_msg);
    }
    for (_, msg) in combined {
        let has_content = match msg.get("content") {
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            _ => false,
        };
        if has_content {
            messages.push(msg);
        }
    }
    if let Some(u) = final_user {
        messages.push(u);
    }

    let before_tokens: usize = messages.iter().map(message_tokens).sum();
    let mut total = before_tokens;
    let trim_order = [
        ("channel_history", 180usize, true),
        ("dynamic_system", 140, true),
        ("user_memory", 120, false),
        ("global_memory", 120, false),
    ];

    if total > budget {
        let len = messages.len();
        for (target_sec, min_tok, keep_tail) in trim_order {
            for i in 0..len {
                if total <= budget {
                    break;
                }
                if classify_message(&messages[i], i, len) != target_sec {
                    continue;
                }
                let Some(text) = messages[i].get("content").and_then(Value::as_str).map(String::from)
                else {
                    continue;
                };
                let cur_tok = message_tokens(&messages[i]);
                let removable = cur_tok.saturating_sub(min_tok);
                if removable == 0 {
                    continue;
                }
                let reduction = removable.min(total - budget);
                let target_tok = cur_tok.saturating_sub(reduction).max(min_tok).saturating_sub(4);
                messages[i]["content"] = Value::String(truncate_content(&text, target_tok, keep_tail));
                total = messages.iter().map(message_tokens).sum();
            }
        }
    }

    if metrics_enabled {
        let mut sections: HashMap<&str, usize> = HashMap::new();
        let len = messages.len();
        for (i, m) in messages.iter().enumerate() {
            *sections.entry(classify_message(m, i, len)).or_default() += message_tokens(m);
        }
        let sec_str = sections
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            "[PromptMetrics] {label} total~{total}/{budget} before~{before_tokens} trimmed={} {sec_str}",
            total < before_tokens
        );
    }

    messages
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn video_parts_use_fixed_token_estimate_not_base64_length() {
        let huge = format!("data:video/mp4;base64,{}", "A".repeat(100_000));
        let val = json!([
            {"type": "text", "text": "cek video"},
            {"type": "video_url", "video_url": {"url": huge}}
        ]);
        assert!(estimate_tokens(&val) < 1100);
    }

    #[test]
    fn prepare_prompt_reorders_and_trims_to_budget() {
        let mut cfg = ConfigStore {
            path: PathBuf::from("none.yaml"),
            data: crate::config::BotConfig::default(),
            overrides: HashMap::new(),
            last_error: None,
        };
        cfg.data.prompt.input_token_budget = 1000;
        cfg.data.prompt_metrics.enabled = false;

        let big_history = "x".repeat(8000);
        let raw = vec![
            json!({"role": "system", "content": "Waktu sekarang: 2026\nPersona"}),
            json!({"role": "system", "content": format!("=== KONTEKS CHANNEL ===\n{big_history}")}),
            json!({"role": "user", "content": "halo"}),
        ];
        let out = prepare_prompt_messages(&raw, "chat", &cfg);
        assert_eq!(out[0]["role"], "system");
        assert!(out[0]["content"].as_str().unwrap().contains("Bot Ditos"));
        assert_eq!(out.last().unwrap()["role"], "user");
        let after_tokens: usize = out.iter().map(message_tokens).sum();
        assert!(after_tokens < 1200);
    }

    #[test]
    fn chat_prompt_includes_read_the_room_and_auto_chat_preserves_tone_msg() {
        let chat_prompt = compact_prompt("chat").unwrap();
        assert!(chat_prompt.contains("Baca ruangan"));
        assert!(chat_prompt.contains("review pro-kontra"));

        let cfg = ConfigStore {
            path: PathBuf::from("none.yaml"),
            data: crate::config::BotConfig::default(),
            overrides: HashMap::new(),
            last_error: None,
        };
        let raw = vec![
            json!({"role": "system", "content": "Waktu sekarang (dari PC user): 2026\nKamu adalah Bot Ditos.\nObrolan terakhir di channel:\nA: halo"}),
            json!({"role": "system", "content": "Suasana obrolan saat ini: serius"}),
            json!({"role": "system", "content": "Pesan yang sedang dibalas oleh A:\n\"tes\""}),
            json!({"role": "user", "content": "cek"}),
        ];
        let out = prepare_prompt_messages(&raw, "auto-chat", &cfg);
        assert!(out.iter().any(|m| {
            m["role"] == "system"
                && m["content"]
                    .as_str()
                    .is_some_and(|s| s.contains("Suasana obrolan saat ini: serius"))
        }));
        assert!(out.iter().any(|m| {
            m["role"] == "system"
                && m["content"]
                    .as_str()
                    .is_some_and(|s| s.contains("Pesan yang sedang dibalas oleh A:"))
        }));
    }
}
