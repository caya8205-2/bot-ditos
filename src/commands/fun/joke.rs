use serde_json::json;
use serenity::all::{Context, Message};

use crate::features::helpers::reply_and_save;
use crate::state::AppState;

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let res = state
        .llm
        .call_with_fallback(|_| {
            json!({
                "messages": [
                    {
                        "role": "system",
                        "content": "Kamu adalah comedian yang ahli bikin dad jokes Indonesia yang lucu dan konyol. Kasih 1 joke singkat aja, gak usah panjang-panjang. Jangan repetitif juga jokes nya."
                    },
                    {"role": "user", "content": "Kasih dad joke yang lucu dong"}
                ],
                "temperature": 1.0,
                "max_tokens": 350
            })
        })
        .await;

    match res {
        Ok(r) => {
            let text = r
                .content
                .map(|j| format!("{j} 😂"))
                .unwrap_or_else(|| "Eh joke nya ilang, coba lagi".into());
            reply_and_save(ctx, state, msg, text).await?;
        }
        Err(_) => {
            msg.reply(&ctx.http, "Error pas bikin joke nih").await?;
        }
    }
    Ok(())
}
