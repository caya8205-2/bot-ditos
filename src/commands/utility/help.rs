use serenity::all::{
    ButtonStyle, ComponentInteraction, Context, CreateActionRow, CreateButton, CreateEmbed,
    CreateEmbedFooter, CreateInteractionResponse, CreateInteractionResponseMessage, Message,
};

use crate::commands::COMMANDS;
use crate::features::helpers::reply_embed_and_save;
use crate::state::{AppState, HelpSession};

const PAGE_SIZE: usize = 16;

fn build_embed(pages: &[Vec<String>], i: usize) -> CreateEmbed {
    let header = "**Ditos Help Menu**\nVersion   : 3.0 (Rust)\nPrefix    : d!\nDeveloper : Caya8205 & AI\n\n";
    let footer = format!(
        "Halaman {} dari {} • Tip: semua command pakai prefix `d!` · untuk tag user pakai `tag: <nama>`",
        i + 1,
        pages.len()
    );
    CreateEmbed::new()
        .color(0x1DB954)
        .description(format!("{header}{}", pages[i].join("\n")))
        .footer(CreateEmbedFooter::new(footer))
}

fn build_row(i: usize, total: usize) -> CreateActionRow {
    CreateActionRow::Buttons(vec![
        CreateButton::new("help_prev")
            .style(ButtonStyle::Secondary)
            .label("⬅ Kembali")
            .disabled(i == 0),
        CreateButton::new("help_home")
            .style(ButtonStyle::Primary)
            .label("⬆ Balik"),
        CreateButton::new("help_next")
            .style(ButtonStyle::Secondary)
            .label("Lanjut ➡")
            .disabled(i + 1 >= total),
    ])
}

pub async fn execute(ctx: &Context, state: &AppState, msg: &Message) -> anyhow::Result<()> {
    let mut lines: Vec<(String, String)> = COMMANDS
        .iter()
        .filter(|c| c.name != "help")
        .map(|c| {
            let mut names = vec![format!("**d!{}**", c.name)];
            for a in c.aliases {
                names.push(format!("**d!{a}**"));
            }
            let desc = match c.help {
                Some(h) => format!("{}\n{h}", c.description),
                None => c.description.to_string(),
            };
            (c.name.to_string(), format!("{} — {desc}", names.join(", ")))
        })
        .collect();
    lines.sort_by(|a, b| a.0.cmp(&b.0));

    let pages: Vec<Vec<String>> = lines
        .chunks(PAGE_SIZE)
        .map(|ch| ch.iter().map(|(_, l)| l.clone()).collect())
        .collect();
    let total = pages.len();
    let sent = reply_embed_and_save(
        ctx,
        state,
        msg,
        build_embed(&pages, 0),
        "# Ditos Help Menu".into(),
        Some(vec![build_row(0, total)]),
    )
    .await?;
    state.help_sessions.insert(
        sent.id,
        HelpSession {
            pages,
            page_index: 0,
        },
    );
    Ok(())
}

pub async fn handle_component(ctx: &Context, state: &AppState, comp: &ComponentInteraction) {
    let Some(mut sess) = state.help_sessions.get_mut(&comp.message.id) else {
        let _ = comp
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content("Menu help ini sudah kedaluwarsa, jalankan `d!help` lagi.")
                        .ephemeral(true),
                ),
            )
            .await;
        return;
    };
    let total = sess.pages.len();
    match comp.data.custom_id.as_str() {
        "help_prev" => sess.page_index = sess.page_index.saturating_sub(1),
        "help_next" => {
            if sess.page_index + 1 < total {
                sess.page_index += 1;
            }
        }
        "help_home" => sess.page_index = 0,
        _ => return,
    }
    let embed = build_embed(&sess.pages, sess.page_index);
    let row = build_row(sess.page_index, total);
    drop(sess);
    let _ = comp
        .create_response(
            &ctx.http,
            CreateInteractionResponse::UpdateMessage(
                CreateInteractionResponseMessage::new()
                    .embed(embed)
                    .components(vec![row]),
            ),
        )
        .await;
}
