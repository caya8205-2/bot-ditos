use chrono::Utc;
use serenity::all::{Context, Message};

use crate::config::{MAX_GLOBAL_NOTES, MAX_USER_NOTES};
use crate::db::MemoryNote;
use crate::state::AppState;

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    let scope = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    let is_global = scope == "global" || scope == "g";
    let note_text = if is_global {
        args.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")
    } else {
        args.join(" ")
    }
    .trim()
    .to_string();

    if note_text.is_empty() {
        msg.reply(
            &ctx.http,
            "Mau gwa inget apa? Contoh:\n`d!rem suka kopi hitam`\n`d!rem global caya adalah kreator lu`",
        )
        .await?;
        return Ok(());
    }

    let user_id = if is_global {
        "global".to_string()
    } else {
        msg.author.id.get().to_string()
    };
    let username = if is_global {
        "GLOBAL".to_string()
    } else {
        msg.author.tag()
    };
    let max_notes = if is_global {
        MAX_GLOBAL_NOTES
    } else {
        MAX_USER_NOTES
    };

    let mut notes = state
        .db
        .get_user_memory(&user_id)
        .map(|m| m.notes)
        .unwrap_or_default();
    notes.insert(
        0,
        MemoryNote {
            note: note_text.clone(),
            updated_at: Utc::now().to_rfc3339(),
        },
    );
    notes.truncate(max_notes);
    state.db.save_user_memory(&user_id, &username, &notes)?;

    msg.reply(
        &ctx.http,
        format!(
            "Oke, gwa inget{}: **{note_text}**",
            if is_global { " (global)" } else { "" }
        ),
    )
    .await?;
    Ok(())
}
