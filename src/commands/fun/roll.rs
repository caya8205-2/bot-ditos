use std::sync::OnceLock;

use rand::Rng;
use regex::Regex;
use serenity::all::{Context, Message};

use crate::features::helpers::reply_and_save;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let token = args.join("").trim().to_string();
    if token.is_empty() {
        msg.reply(
            &ctx.http,
            "Cara pakai: d!roll NdM+K (contoh 2d6+3) atau d!roll d20 atau d!roll 6",
        )
        .await?;
        return Ok(());
    }

    static DICE_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    if let Some(caps) = DICE_RE
        .get_or_init(|| Regex::new(r"(?i)^(\d*)d(\d+)([+-]\d+)?$").unwrap())
        .captures(&token)
    {
        let count: usize = if caps[1].is_empty() {
            1
        } else {
            caps[1].parse().unwrap_or(0)
        };
        let sides: i64 = caps[2].parse().unwrap_or(0);
        let modifier: i64 = caps
            .get(3)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        if count == 0 || count > 50 {
            msg.reply(&ctx.http, "Jumlah dice harus antara 1-50.").await?;
            return Ok(());
        }
        if !(2..=1000).contains(&sides) {
            msg.reply(&ctx.http, "Jumlah sisi dice valid antara 2-1000.").await?;
            return Ok(());
        }
        let rolls: Vec<i64> = {
            let mut rng = rand::thread_rng();
            (0..count).map(|_| rng.gen_range(1..=sides)).collect()
        };
        let total: i64 = rolls.iter().sum::<i64>() + modifier;
        let mod_txt = if modifier != 0 {
            format!("modifier {modifier}")
        } else {
            String::new()
        };
        let joined = rolls
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        msg.reply(
            &ctx.http,
            format!("{token} → rolls: [{joined}] {mod_txt}\nTotal: **{total}**"),
        )
        .await?;
        return Ok(());
    }

    if NUM_RE.get_or_init(|| Regex::new(r"^\d+$").unwrap()).is_match(&token) {
        let sides: i64 = token.parse().unwrap_or(0);
        if !(2..=1000).contains(&sides) {
            msg.reply(&ctx.http, "Sisi dice valid antara 2-1000.").await?;
            return Ok(());
        }
        let r = rand::thread_rng().gen_range(1..=sides);
        reply_and_save(ctx, state, msg, format!("🎲 1d{sides} → **{r}**")).await?;
        return Ok(());
    }

    reply_and_save(
        ctx,
        state,
        msg,
        "Format gak valid. Contoh: d!roll 2d6+3 atau d!roll d20 atau d!roll 6",
    )
    .await?;
    Ok(())
}
