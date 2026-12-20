use serenity::all::{Context, CreateEmbed, Message, Timestamp};

use crate::features::helpers::reply_embed_and_save;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let status = state.llm.get_provider_status();
    let chain = if status.chain.is_empty() {
        "`-`".to_string()
    } else {
        status
            .chain
            .iter()
            .map(|m| format!("`{m}`"))
            .collect::<Vec<_>>()
            .join(" → ")
    };
    let secondary_val = if status.secondary_configured {
        format!(
            "`{}`\n`{}`",
            status.secondary_model.as_deref().unwrap_or("-"),
            status.secondary_base_url
        )
    } else {
        "Tidak diset".into()
    };

    let embed = CreateEmbed::new()
        .title("Konfigurasi LLM")
        .color(0x4CAF50)
        .description("Urutan eksekusi: model utama router → model fallback router → Groq.")
        .field("Chain router", chain, false)
        .field(
            "Model utama",
            format!("`{}`\n`{}`", status.primary_model, status.primary_base_url),
            true,
        )
        .field(
            "Utama cooldown",
            if status.primary_on_cooldown { "Ya" } else { "Tidak" },
            true,
        )
        .field("Model fallback", secondary_val, true)
        .field(
            "Provider terpisah",
            if status.secondary_dedicated {
                "Ya"
            } else {
                "Tidak (pakai base URL utama)"
            },
            true,
        )
        .field(
            "Fallback cooldown",
            if status.secondary_on_cooldown { "Ya" } else { "Tidak" },
            true,
        )
        .field(
            "Model aktif",
            format!("`{}`\nvia `{}`", status.active_model, status.active_provider),
            true,
        )
        .field("Model Groq", format!("`{}`", status.groq_model), true)
        .field(
            "Groq tersedia",
            if status.groq_available { "Ya" } else { "Tidak" },
            true,
        )
        .field(
            "Cooldown router",
            format!("{} ms", status.router_cooldown_ms),
            true,
        )
        .timestamp(Timestamp::now());

    reply_embed_and_save(
        ctx,
        state,
        msg,
        embed,
        format!("# Konfigurasi LLM\nActive: {} via {}", status.active_model, status.active_provider),
        None,
    )
    .await?;
    Ok(())
}
