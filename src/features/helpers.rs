use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;
use serenity::all::{
    ChannelId, Context, CreateEmbed, CreateMessage, GuildId, Member, Message, ReactionType,
    UserId,
};

use crate::config::{ERROR_CHANNEL_ID, MAX_CHANNEL_HISTORY, OWNER_ID};
use crate::state::{AppState, HistoryEntry};

pub fn normalize_trivia(text: &str) -> String {
    static SEP_RE: OnceLock<Regex> = OnceLock::new();
    static PUNCT_RE: OnceLock<Regex> = OnceLock::new();
    static SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let sep_re = SEP_RE.get_or_init(|| Regex::new(r"[_\-]+").unwrap());
    let punct_re = PUNCT_RE.get_or_init(|| Regex::new(r"[^\w\s]").unwrap());
    let space_re = SPACE_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let s = text.trim().to_lowercase();
    let s = sep_re.replace_all(&s, " ");
    let s = punct_re.replace_all(&s, "");
    let s = space_re.replace_all(&s, " ");
    s.trim().to_string()
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let al = a_chars.len();
    let bl = b_chars.len();
    let mut matrix = vec![vec![0usize; bl + 1]; al + 1];

    for (i, row) in matrix.iter_mut().enumerate().take(al + 1) {
        row[0] = i;
    }
    for (j, cell) in matrix[0].iter_mut().enumerate().take(bl + 1) {
        *cell = j;
    }

    for i in 1..=al {
        for j in 1..=bl {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            matrix[i][j] = (matrix[i - 1][j] + 1)
                .min(matrix[i][j - 1] + 1)
                .min(matrix[i - 1][j - 1] + cost);
        }
    }
    matrix[al][bl]
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let na = normalize_trivia(a);
    let nb = normalize_trivia(b);
    let max_len = na.chars().count().max(nb.chars().count());
    if max_len == 0 {
        return 0.0;
    }
    1.0 - (levenshtein(&na, &nb) as f64 / max_len as f64)
}

pub fn is_trivia_correct(user_answer: &str, correct_answer: &str) -> bool {
    let u = normalize_trivia(user_answer);
    let c = normalize_trivia(correct_answer);
    if u == c {
        return true;
    }
    similarity(&u, &c) >= 0.7
}

pub fn get_level_from_xp(xp: i64) -> i64 {
    if xp <= 0 {
        return 0;
    }
    ((xp as f64) / 10.0).sqrt().floor() as i64
}

pub fn save_to_channel_history(
    state: &AppState,
    channel_id: ChannelId,
    content: impl Into<String>,
    username: impl Into<String>,
    role: &'static str,
    meta: Option<(Vec<String>, Vec<String>, Option<crate::state::ReplyMeta>)>,
) {
    let (image_urls, video_urls, reply_to) = meta.unwrap_or_default();
    let entry = HistoryEntry {
        role,
        username: username.into(),
        content: content.into(),
        image_urls: image_urls.into_iter().take(3).collect(),
        video_urls,
        reply_to,
    };
    let mut history = state.channel_history.entry(channel_id).or_default();
    history.push(entry);
    if history.len() > MAX_CHANNEL_HISTORY {
        let drop_n = history.len() - MAX_CHANNEL_HISTORY;
        history.drain(0..drop_n);
    }
}

pub fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(max_chars)
        .map(|c| c.iter().collect())
        .collect()
}

pub fn chunk_lines(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        let line_len = line.chars().count();
        if current.chars().count() + line_len + 1 > max_chars && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        if line_len > max_chars {
            for part in chunk_text(line, max_chars) {
                chunks.push(part);
            }
            continue;
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub async fn send_long_reply(ctx: &Context, msg: &Message, text: &str) -> serenity::Result<()> {
    let parts = chunk_text(text, 1900);
    if let Some((first, rest)) = parts.split_first() {
        msg.reply(&ctx.http, first).await?;
        for chunk in rest {
            msg.channel_id.say(&ctx.http, chunk).await?;
        }
    }
    Ok(())
}

pub async fn reply_and_save(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    text: impl Into<String>,
) -> serenity::Result<Message> {
    let content = text.into();
    let sent = msg.reply(&ctx.http, &content).await?;
    save_to_channel_history(state, msg.channel_id, content, "Bot Ditos", "assistant", None);
    Ok(sent)
}

pub async fn reply_embed_and_save(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    embed: CreateEmbed,
    summary_text: String,
    components: Option<Vec<serenity::all::CreateActionRow>>,
) -> serenity::Result<Message> {
    let mut builder = CreateMessage::new().embed(embed);
    if let Some(c) = components {
        builder = builder.components(c);
    }
    let sent = msg.channel_id.send_message(&ctx.http, builder).await?;
    if !summary_text.is_empty() {
        save_to_channel_history(
            state,
            msg.channel_id,
            summary_text,
            "Bot Ditos",
            "assistant",
            None,
        );
    }
    Ok(sent)
}

pub async fn report_error_to_discord(ctx: &Context, err: &str) {
    let snippet: String = if err.chars().count() > 1500 {
        let head: String = err.chars().take(1500).collect();
        format!("{head}\n...[dipotong]...")
    } else {
        err.to_string()
    };
    let content = format!("Seseorang bilangin <@{OWNER_ID}> kalo bot nya error.\n```\n{snippet}\n```");
    let _ = ChannelId::new(ERROR_CHANNEL_ID)
        .say(&ctx.http, content)
        .await;
}

/// Parse `[react: <emoji>]` / `[reaction: <emoji>]` tag out of model replies.
pub fn extract_reaction_and_clean_reply(
    reply_text: &str,
    guild_emojis: &[(String, u64)],
) -> (Option<ReactionType>, String) {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static CUSTOM_RE: OnceLock<Regex> = OnceLock::new();
    static ID_RE: OnceLock<Regex> = OnceLock::new();
    static NAME_RE: OnceLock<Regex> = OnceLock::new();

    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?i)\[react(?:ion)?:\s*([^\]]+)\]").unwrap());
    let custom_re = CUSTOM_RE.get_or_init(|| Regex::new(r"^(?:<(a)?:)?([a-zA-Z0-9_]+):(\d+)>?$").unwrap());
    let id_re = ID_RE.get_or_init(|| Regex::new(r"^\d{17,20}$").unwrap());
    let name_re = NAME_RE.get_or_init(|| Regex::new(r"^:?([a-zA-Z0-9_]+):?$").unwrap());

    let raw_match = tag_re
        .captures(reply_text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().replace(['`', '\'', '"'], "").trim().to_string());
    let clean = tag_re.replace_all(reply_text, "").trim().to_string();

    let Some(raw) = raw_match else {
        return (None, clean);
    };
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") || raw.eq_ignore_ascii_case("null") {
        return (None, clean);
    }

    if let Some(c) = custom_re.captures(&raw) {
        if let Ok(id) = c[3].parse::<u64>() {
            return (
                Some(ReactionType::Custom {
                    animated: c.get(1).is_some(),
                    id: id.into(),
                    name: Some(c[2].to_string()),
                }),
                clean,
            );
        }
    }

    if id_re.is_match(&raw) {
        if let Ok(id) = raw.parse::<u64>() {
            let name = guild_emojis
                .iter()
                .find(|(_, gid)| *gid == id)
                .map(|(n, _)| n.clone())
                .or_else(|| Some("_".into()));
            return (
                Some(ReactionType::Custom {
                    animated: false,
                    id: id.into(),
                    name,
                }),
                clean,
            );
        }
    }

    if let Some(c) = name_re.captures(&raw) {
        let target_name = c[1].to_lowercase();
        if let Some((name, id)) = guild_emojis.iter().find(|(n, _)| n.to_lowercase() == target_name) {
            return (
                Some(ReactionType::Custom {
                    animated: false,
                    id: (*id).into(),
                    name: Some(name.clone()),
                }),
                clean,
            );
        }
    }

    (Some(ReactionType::Unicode(raw)), clean)
}

pub fn guild_emojis_snapshot(ctx: &Context, guild_id: Option<GuildId>) -> Vec<(String, u64)> {
    let Some(gid) = guild_id else {
        return Vec::new();
    };
    ctx.cache
        .guild(gid)
        .map(|g| {
            g.emojis
                .values()
                .map(|e| (e.name.clone(), e.id.get()))
                .collect()
        })
        .unwrap_or_default()
}

pub async fn resolve_member_fuzzy(
    ctx: &Context,
    guild_id: GuildId,
    input_name: &str,
    threshold: f64,
) -> Option<(UserId, String, String)> {
    let members: Vec<Member> = {
        let cached: Vec<Member> = ctx
            .cache
            .guild(guild_id)
            .map(|g| g.members.values().cloned().collect())
            .unwrap_or_default();
        if cached.len() > 1 {
            cached
        } else {
            guild_id
                .members(&ctx.http, Some(1000), None)
                .await
                .unwrap_or(cached)
        }
    };

    let lower = input_name.to_lowercase();
    let norm_input = normalize_trivia(input_name);
    let mut best: Option<(f64, (UserId, String, String))> = None;

    for m in members {
        let display = m.display_name().to_string();
        let username = m.user.name.clone();
        let mut best_for_member = 0.0f64;

        let mut matched = false;
        for c in [&username, &display] {
            let norm_c = normalize_trivia(c);
            if !norm_input.is_empty() && (norm_c.starts_with(&norm_input) || norm_c.contains(&norm_input)) {
                matched = true;
                break;
            }
            let sc = similarity(&lower, c);
            if sc > best_for_member {
                best_for_member = sc;
            }
        }
        if matched {
            return Some((m.user.id, username, display));
        }
        if best_for_member >= threshold
            && best.as_ref().is_none_or(|(s, _)| best_for_member > *s)
        {
            best = Some((best_for_member, (m.user.id, username, display)));
        }
    }
    best.map(|(_, info)| info)
}

#[derive(Debug, Clone)]
pub struct WebSearchResult {
    pub title: String,
    pub snippet: String,
    pub link: String,
}

pub async fn search_web(http: &reqwest::Client, query: &str) -> Vec<WebSearchResult> {
    let api_key = std::env::var("GOOGLE_CSE_KEY").unwrap_or_default();
    let cx = std::env::var("GOOGLE_CSE_CX").unwrap_or_default();
    if api_key.is_empty() || cx.is_empty() {
        eprintln!("Google CSE key/cx belum diset di .env");
        return Vec::new();
    }
    let Ok(res) = http
        .get("https://www.googleapis.com/customsearch/v1")
        .query(&[("key", api_key.as_str()), ("cx", cx.as_str()), ("q", query)])
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(json) = res.json::<Value>().await else {
        return Vec::new();
    };
    let Some(items) = json.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .take(3)
        .map(|item| WebSearchResult {
            title: item.get("title").and_then(Value::as_str).unwrap_or("").into(),
            snippet: item.get("snippet").and_then(Value::as_str).unwrap_or("").into(),
            link: item.get("link").and_then(Value::as_str).unwrap_or("").into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_reaction_tags_and_strips_from_reply() {
        let (r, text) = extract_reaction_and_clean_reply(
            "[react: <:bwakakak2:1299912831826788385>] wkwk kocak",
            &[],
        );
        match r {
            Some(ReactionType::Custom { id, .. }) => assert_eq!(id.get(), 1_299_912_831_826_788_385),
            _ => panic!("expected custom emoji"),
        }
        assert_eq!(text, "wkwk kocak");

        let (r2, text2) = extract_reaction_and_clean_reply("mantap [reaction: 🗿]", &[]);
        assert_eq!(r2, Some(ReactionType::Unicode("🗿".into())));
        assert_eq!(text2, "mantap");

        let (r3, text3) = extract_reaction_and_clean_reply("[react: none] ok", &[]);
        assert!(r3.is_none());
        assert_eq!(text3, "ok");

        let guild = vec![("bwakakak2".to_string(), 1_299_912_831_826_788_385)];
        let (r4, text4) = extract_reaction_and_clean_reply("[react: 1299912831826788385] sip", &guild);
        assert_eq!(
            r4,
            Some(ReactionType::Custom {
                animated: false,
                id: 1_299_912_831_826_788_385.into(),
                name: Some("bwakakak2".into()),
            })
        );
        assert_eq!(text4, "sip");

        let (r5, text5) = extract_reaction_and_clean_reply("[react: 1299912831826788385]", &[]);
        assert_eq!(
            r5,
            Some(ReactionType::Custom {
                animated: false,
                id: 1_299_912_831_826_788_385.into(),
                name: Some("_".into()),
            })
        );
        assert_eq!(text5, "");
    }

    #[test]
    fn trivia_fuzzy_and_level_calculation() {
        assert!(is_trivia_correct("Naruto Uzumaki", "naruto uzumaki"));
        assert!(is_trivia_correct("naruto uzumak", "naruto uzumaki"));
        assert!(!is_trivia_correct("sasuke", "naruto"));
        assert_eq!(get_level_from_xp(0), 0);
        assert_eq!(get_level_from_xp(26), 1);
        assert_eq!(get_level_from_xp(90), 3);
    }
}
