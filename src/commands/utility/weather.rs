use serde_json::Value;
use serenity::all::{Context, CreateEmbed, CreateEmbedFooter, Message, Timestamp};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

fn hum_label(h: f64) -> &'static str {
    if h < 40.0 {
        "kering"
    } else if h < 60.0 {
        "nyaman"
    } else if h < 75.0 {
        "agak lembap"
    } else if h < 85.0 {
        "lembap"
    } else {
        "sangat lembap"
    }
}

fn wind_label(kmh: i64) -> &'static str {
    match kmh {
        ..=0 => "tenang",
        1..=5 => "sepoi ringan",
        6..=11 => "sepoi",
        12..=19 => "sepoi sedang",
        20..=28 => "sedang",
        29..=38 => "segar",
        39..=49 => "kuat",
        _ => "kencang",
    }
}

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let location = args.join(" ").trim().to_string();
    if location.is_empty() {
        msg.reply(&ctx.http, "Mau cek cuaca mana? Contoh: `d!weather jakarta`")
            .await?;
        return Ok(());
    }
    let api_key = std::env::var("WEATHER_API_KEY").unwrap_or_default();
    let res = state
        .http
        .get("https://api.openweathermap.org/data/2.5/weather")
        .query(&[
            ("q", location.as_str()),
            ("appid", api_key.as_str()),
            ("units", "metric"),
            ("lang", "id"),
        ])
        .send()
        .await;

    let Ok(resp) = res else {
        let embed = CreateEmbed::new()
            .title("⛔ Weather Error")
            .color(0xE53935)
            .description("Server cuaca nya lagi error, coba sebentar lagi.");
        reply_embed_and_save(ctx, state, msg, embed, "Weather Error".into(), None).await?;
        return Ok(());
    };
    let Ok(data) = resp.json::<Value>().await else {
        msg.reply(&ctx.http, "Gak bisa baca data cuacanya.")
            .await?;
        return Ok(());
    };
    if data.get("cod").and_then(Value::as_i64) != Some(200) {
        msg.reply(
            &ctx.http,
            "Gak bisa ambil data cuacanya, kotanya mungkin salah atau API key bermasalah.",
        )
        .await?;
        return Ok(());
    }

    let name = data.get("name").and_then(Value::as_str).unwrap_or(&location);
    let temp = data.pointer("/main/temp").and_then(Value::as_f64).unwrap_or(0.0);
    let feels = data.pointer("/main/feels_like").and_then(Value::as_f64).unwrap_or(temp);
    let hum = data.pointer("/main/humidity").and_then(Value::as_f64).unwrap_or(0.0);
    let wind = data.pointer("/wind/speed").and_then(Value::as_f64).unwrap_or(0.0);
    let desc = data
        .pointer("/weather/0/description")
        .and_then(Value::as_str)
        .unwrap_or("-");
    let wind_kmh = (wind * 3.6).round() as i64;
    let diff = feels - temp;
    let kenapa = if diff >= 2.0 {
        format!("\nGerah — udara lembap ({hum}%) bikin keringat nggak cepat kering.")
    } else if diff <= -2.0 {
        format!("\nKerasa lebih dingin karena angin {wind_kmh} km/h.")
    } else {
        String::new()
    };

    let embed = CreateEmbed::new()
        .title(format!("🌤 Cuaca: {name}"))
        .color(0x4FC3F7)
        .description(format!("**{desc}**{kenapa}"))
        .field(
            "🌡 Suhu",
            format!("{}°C\n*terasa {}°C*", temp.round() as i64, feels.round() as i64),
            true,
        )
        .field("💧 Kelembaban", format!("{hum}%\n*{}*", hum_label(hum)), true)
        .field("💨 Angin", format!("{wind_kmh} km/h\n*{}*", wind_label(wind_kmh)), true)
        .footer(CreateEmbedFooter::new(
            "\"Terasa\" = perkiraan suhu di luar ruangan (teduh, tanpa kipas/AC)",
        ))
        .timestamp(Timestamp::now());
    reply_embed_and_save(
        ctx,
        state,
        msg,
        embed,
        format!("# Cuaca: {name}\n{desc}, {}°C", temp.round() as i64),
        None,
    )
    .await?;
    Ok(())
}
