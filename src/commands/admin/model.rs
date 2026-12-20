use serenity::all::{
    ButtonStyle, ComponentInteraction, ComponentInteractionDataKind, Context, CreateActionRow,
    CreateButton, CreateEmbed, CreateEmbedFooter, CreateInputText, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateMessage, CreateModal, CreateSelectMenu,
    CreateSelectMenuKind, CreateSelectMenuOption, EditInteractionResponse, InputTextStyle,
    Message, ModalInteraction, Permissions,
};

use crate::config::{get_model_target, MODEL_TARGETS};
use crate::db::now_ms;
use crate::llm::catalog::CatalogProvider;
use crate::state::{AppState, ModelCatalogItem, ModelSelectorSession};

const MODELS_PER_PAGE: usize = 25;
const SESSION_TTL_MS: i64 = 5 * 60 * 1000;

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    } else {
        s.to_string()
    }
}

fn has_manage_guild_msg(ctx: &Context, msg: &Message) -> bool {
    let Some(gid) = msg.guild_id else {
        return false;
    };
    ctx.cache
        .guild(gid)
        .and_then(|g| {
            let member = g.members.get(&msg.author.id)?;
            Some(
                g.member_permissions(member)
                    .contains(Permissions::MANAGE_GUILD),
            )
        })
        .unwrap_or(false)
}

fn has_manage_guild_comp(perms: Option<Permissions>) -> bool {
    perms.is_some_and(|p| p.contains(Permissions::MANAGE_GUILD))
}

pub fn filter_models(models: &[ModelCatalogItem], query: &str) -> Vec<ModelCatalogItem> {
    let terms: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    if terms.is_empty() {
        return models.to_vec();
    }
    models
        .iter()
        .filter(|m| {
            let hay = m.id.to_lowercase();
            terms.iter().all(|t| hay.contains(t))
        })
        .cloned()
        .collect()
}

pub fn filter_junk_models(base_url: &str, entries: Vec<ModelCatalogItem>) -> Vec<ModelCatalogItem> {
    let lower = base_url.to_lowercase();
    let is_local = lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
        || lower.starts_with("https://127.0.0.1")
        || lower.starts_with("https://localhost")
        || lower.starts_with("https://[::1]");
    let applies_filter = !is_local && entries.len() > 10;
    if !applies_filter {
        return entries;
    }
    let kept: Vec<_> = entries.iter().filter(|m| m.id.contains('/')).cloned().collect();
    if kept.is_empty() {
        entries
    } else {
        kept
    }
}

fn build_target_summary(state: &AppState) -> Vec<(String, String, String, String, Option<String>)> {
    let cfg = state.config.read().unwrap();
    MODEL_TARGETS
        .iter()
        .map(|t| {
            let (model, prov) = cfg.get_target_value(t.key);
            let m = model.unwrap_or_else(|| "belum diset".into());
            let prov_txt = prov.as_deref().map(|p| format!(" · {p}")).unwrap_or_default();
            let line = format!("**{}** — `{m}`{prov_txt}", t.label);
            (t.key.into(), t.label.into(), m, line, prov)
        })
        .collect()
}

fn build_target_view(state: &AppState, session_id: &str, notice: Option<&str>) -> (CreateEmbed, Vec<CreateActionRow>) {
    let summary = build_target_summary(state);
    let mut desc = "Pilih model apa yang mau diubah.\n\n".to_string();
    desc.push_str(
        &summary
            .iter()
            .map(|(_, _, _, line, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if let Some(n) = notice {
        desc = format!("{n}\n\n{desc}");
    }
    let embed = CreateEmbed::new()
        .title("⚙ Model Configuration")
        .description(desc)
        .footer(CreateEmbedFooter::new("Berlaku langsung · tombol Simpan untuk permanen"))
        .color(0x5865f2);

    let options: Vec<CreateSelectMenuOption> = summary
        .iter()
        .map(|(key, label, model, _, prov)| {
            let prov_txt = prov.as_deref().map(|p| format!(" · {p}")).unwrap_or_default();
            CreateSelectMenuOption::new(truncate(label, 100), key.clone())
                .description(truncate(&format!("{model}{prov_txt}"), 100))
        })
        .collect();

    let row = CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            format!("model_target:{session_id}"),
            CreateSelectMenuKind::String { options },
        )
        .placeholder("Pilih yang mau diubah..."),
    );
    (embed, vec![row])
}

pub fn build_provider_select(
    session_id: &str,
    providers: &[(String, String)],
    current_provider: Option<&str>,
) -> CreateActionRow {
    // Deliberately omit default_selection(true) so selecting the active provider still fires.
    let options: Vec<CreateSelectMenuOption> = providers
        .iter()
        .map(|(name, base_url)| {
            let prefix = if current_provider == Some(name.as_str()) {
                "sedang dipakai · "
            } else {
                ""
            };
            CreateSelectMenuOption::new(truncate(name, 100), name.clone())
                .description(truncate(&format!("{prefix}{base_url}"), 100))
        })
        .collect();
    CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            format!("model_provider:{session_id}"),
            CreateSelectMenuKind::String { options },
        )
        .placeholder("Pilih provider..."),
    )
}

fn build_provider_view(state: &AppState, session_id: &str, target_key: &str) -> (CreateEmbed, Vec<CreateActionRow>) {
    let target = get_model_target(target_key).unwrap();
    let (providers, current_prov) = {
        let cfg = state.config.read().unwrap();
        let list: Vec<(String, String)> = cfg
            .data
            .providers
            .iter()
            .map(|p| (p.name.clone(), p.base_url.clone()))
            .collect();
        let cur = cfg
            .get_target_value(target_key)
            .1
            .or_else(|| cfg.get_target_value("chat").1);
        (list, cur)
    };
    let lines: Vec<String> = providers
        .iter()
        .map(|(name, url)| {
            let mark = if current_prov.as_deref() == Some(name.as_str()) {
                " ← sekarang"
            } else {
                ""
            };
            format!("• **{name}**{mark}\n  `{url}`")
        })
        .collect();
    let embed = CreateEmbed::new()
        .title(format!("⚙ {} → Pilih provider", target.label))
        .description(format!(
            "Model diambil dari katalog provider, jadi provider dipilih dulu.\n\n{}",
            lines.join("\n")
        ))
        .footer(CreateEmbedFooter::new("Setelah provider dipilih, daftar modelnya muncul"))
        .color(0x5865f2);
    let rows = vec![
        build_provider_select(session_id, &providers, current_prov.as_deref()),
        CreateActionRow::Buttons(vec![
            CreateButton::new(format!("model_back:{session_id}"))
                .label("↩ Ganti target")
                .style(ButtonStyle::Secondary),
            CreateButton::new(format!("model_cancel:{session_id}"))
                .label("Batal")
                .style(ButtonStyle::Danger),
        ]),
    ];
    (embed, rows)
}

pub fn build_nav_rows(
    session_id: &str,
    page: usize,
    total_pages: usize,
    has_query: bool,
) -> Vec<CreateActionRow> {
    let mut pagination_btns = vec![
        CreateButton::new(format!("model_page:{session_id}:{}", page.saturating_sub(1)))
            .label("◀")
            .style(ButtonStyle::Secondary)
            .disabled(page == 0),
        CreateButton::new(format!("model_page:{session_id}:{}", page + 1))
            .label("▶")
            .style(ButtonStyle::Secondary)
            .disabled(page + 1 >= total_pages),
        CreateButton::new(format!("model_search:{session_id}"))
            .label(if has_query { "🔍 Cari lagi" } else { "🔍 Cari model" })
            .style(ButtonStyle::Primary),
    ];
    if has_query {
        pagination_btns.push(
            CreateButton::new(format!("model_searchclear:{session_id}"))
                .label("✖ Hapus filter")
                .style(ButtonStyle::Secondary),
        );
    }

    let actions = vec![
        CreateButton::new(format!("model_providerback:{session_id}"))
            .label("↩ Ganti provider")
            .style(ButtonStyle::Secondary),
        CreateButton::new(format!("model_back:{session_id}"))
            .label("↩ Ganti target")
            .style(ButtonStyle::Secondary),
        CreateButton::new(format!("model_save:{session_id}"))
            .label("💾 Simpan")
            .style(ButtonStyle::Success),
        CreateButton::new(format!("model_cancel:{session_id}"))
            .label("Batal")
            .style(ButtonStyle::Danger),
    ];
    vec![
        CreateActionRow::Buttons(pagination_btns),
        CreateActionRow::Buttons(actions),
    ]
}

fn build_model_view(
    session_id: &str,
    session: &ModelSelectorSession,
    notice: Option<&str>,
) -> (CreateEmbed, Vec<CreateActionRow>) {
    let target = get_model_target(session.target_key.as_deref().unwrap_or("chat")).unwrap();
    let provider_name = session.provider_name.as_deref().unwrap_or("-");
    let visible = filter_models(&session.models, &session.query);

    if visible.is_empty() {
        let embed = CreateEmbed::new()
            .title(format!("⚙ {}", target.label))
            .description(format!(
                "**Provider:** `{provider_name}`\n**Filter:** `{}`\n\n❌ Tidak ada model yang cocok.",
                session.query
            ))
            .color(0xed4245);
        let row = CreateActionRow::Buttons(vec![
            CreateButton::new(format!("model_search:{session_id}"))
                .label("🔍 Cari lagi")
                .style(ButtonStyle::Primary),
            CreateButton::new(format!("model_searchclear:{session_id}"))
                .label("✖ Hapus filter")
                .style(ButtonStyle::Secondary),
            CreateButton::new(format!("model_providerback:{session_id}"))
                .label("↩ Ganti provider")
                .style(ButtonStyle::Secondary),
            CreateButton::new(format!("model_back:{session_id}"))
                .label("↩ Ganti target")
                .style(ButtonStyle::Secondary),
        ]);
        return (embed, vec![row]);
    }

    let total_pages = visible.len().div_ceil(MODELS_PER_PAGE).max(1);
    let page = session.page.min(total_pages - 1);
    let start = page * MODELS_PER_PAGE;
    let slice = &visible[start..(start + MODELS_PER_PAGE).min(visible.len())];

    let filter_line = if session.query.is_empty() {
        String::new()
    } else {
        format!(
            "**Filter:** `{}` · {} dari {} model\n",
            session.query,
            visible.len(),
            session.models.len()
        )
    };
    let mut desc = format!(
        "**Provider:** `{provider_name}`\n**Sekarang:** `{}`\n{filter_line}\nPilih model dari daftar di bawah. ({} model, halaman {}/{total_pages})",
        session.active_model.as_deref().unwrap_or("belum diset"),
        visible.len(),
        page + 1
    );
    if let Some(n) = notice {
        desc = format!("{n}\n\n{desc}");
    }
    let embed = CreateEmbed::new()
        .title(format!("⚙ {}", target.label))
        .description(desc)
        .footer(CreateEmbedFooter::new(format!("{} model tersedia", visible.len())))
        .color(0x5865f2);

    let options: Vec<CreateSelectMenuOption> = slice
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut badges = String::new();
            if m.vision {
                badges.push('👁');
            }
            if m.video {
                badges.push('🎬');
            }
            let badge_txt = if badges.is_empty() { "teks" } else { &badges };
            let is_cur = session.active_model.as_deref() == Some(m.id.as_str());
            let cur_txt = if is_cur { "sedang dipakai · " } else { "" };
            CreateSelectMenuOption::new(truncate(&m.id, 100), m.id.clone())
                .description(truncate(&format!("{cur_txt}{badge_txt} · #{}", start + i + 1), 100))
                .default_selection(is_cur)
        })
        .collect();

    let mut rows = vec![CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            format!("model_pick:{session_id}"),
            CreateSelectMenuKind::String { options },
        )
        .placeholder("Pilih model..."),
    )];
    rows.extend(build_nav_rows(
        session_id,
        page,
        total_pages,
        !session.query.is_empty(),
    ));
    (embed, rows)
}

async fn fetch_provider_models(state: &AppState, provider_name: &str) -> Vec<ModelCatalogItem> {
    let (provider_opt, ttl_ms) = {
        let cfg = state.config.read().unwrap();
        (cfg.get_provider_by_name(provider_name), cfg.data.model_catalog.ttl_ms)
    };
    let Some(p) = provider_opt else {
        return Vec::new();
    };
    let cat_prov = CatalogProvider {
        base_url: p.base_url.clone(),
        api_key: p.api_key,
        label: p.name,
    };
    let Some(by_id) = state
        .llm
        .catalog
        .load_catalog(&state.http, &cat_prov, ttl_ms)
        .await
    else {
        return Vec::new();
    };
    let entries: Vec<ModelCatalogItem> = by_id
        .into_iter()
        .map(|(id, info)| ModelCatalogItem {
            id,
            vision: info.vision,
            video: info.video,
        })
        .collect();
    let mut usable = filter_junk_models(&p.base_url, entries);
    usable.sort_by(|a, b| b.vision.cmp(&a.vision).then_with(|| a.id.cmp(&b.id)));
    usable
}

fn cleanup_expired(state: &AppState) {
    let now = now_ms();
    state
        .model_sessions
        .retain(|_, s| now - s.created_at_ms < SESSION_TTL_MS);
}

pub async fn execute(
    ctx: &Context,
    state: &AppState,
    msg: &Message,
    args: &[String],
) -> anyhow::Result<()> {
    if !has_manage_guild_msg(ctx, msg) {
        msg.reply(
            &ctx.http,
            "❌ Kamu butuh izin **Manage Server** untuk memakai command ini.",
        )
        .await?;
        return Ok(());
    }
    cleanup_expired(state);

    let sub = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
    if sub == "set" {
        let target_key = args.get(1).map(|s| s.to_lowercase()).unwrap_or_default();
        let persist = args.iter().any(|a| a == "--save");
        let model = args
            .iter()
            .skip(2)
            .filter(|a| a.as_str() != "--save")
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        if target_key.is_empty() || model.is_empty() {
            let targets = MODEL_TARGETS
                .iter()
                .map(|t| t.key)
                .collect::<Vec<_>>()
                .join(" | ");
            msg.reply(
                &ctx.http,
                format!("Format: `d!model set <target> <nama-model> [--save]`\nTarget: `{targets}`"),
            )
            .await?;
            return Ok(());
        }
        let res = state
            .config
            .write()
            .unwrap()
            .set_target_model(&target_key, &model, None, persist);
        match res {
            Ok(_) => {
                let suffix = if persist { " dan disimpan" } else { " (runtime saja)" };
                msg.reply(&ctx.http, format!("✅ {target_key} diganti ke `{model}`{suffix}."))
                    .await?;
            }
            Err(e) => {
                msg.reply(&ctx.http, format!("❌ {e}")).await?;
            }
        }
        return Ok(());
    }

    if sub == "info" || sub == "status" {
        let summary = build_target_summary(state);
        let cfg_path = state.config.read().unwrap().path.display().to_string();
        let mut embed = CreateEmbed::new()
            .title("⚙ Model Configuration")
            .color(0x5865f2)
            .footer(CreateEmbedFooter::new(cfg_path));
        for (_, label, model, _, prov) in summary {
            let prov_line = prov.map(|p| format!("\n{p}")).unwrap_or_default();
            embed = embed.field(label, format!("`{model}`{prov_line}"), true);
        }
        msg.channel_id
            .send_message(&ctx.http, CreateMessage::new().embed(embed))
            .await?;
        return Ok(());
    }

    if state.config.read().unwrap().data.providers.is_empty() {
        msg.reply(
            &ctx.http,
            "❌ Belum ada provider di `config.yaml`. Tambahkan dulu daftar provider.",
        )
        .await?;
        return Ok(());
    }

    let session_id = msg.id.get().to_string();
    state.model_sessions.insert(
        session_id.clone(),
        ModelSelectorSession {
            target_key: None,
            provider_name: None,
            models: Vec::new(),
            page: 0,
            active_model: None,
            query: String::new(),
            created_at_ms: now_ms(),
        },
    );
    let (embed, rows) = build_target_view(state, &session_id, None);
    msg.channel_id
        .send_message(&ctx.http, CreateMessage::new().embed(embed).components(rows))
        .await?;
    Ok(())
}

pub async fn handle_component(
    ctx: &Context,
    state: &AppState,
    comp: &ComponentInteraction,
) -> anyhow::Result<()> {
    cleanup_expired(state);
    let parts: Vec<&str> = comp.data.custom_id.split(':').collect();
    let kind = parts.first().copied().unwrap_or("");
    let session_id = parts.get(1).copied().unwrap_or("");
    let extra = parts.get(2).copied().unwrap_or("");

    if !state.model_sessions.contains_key(session_id) {
        comp.create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content("⌛ Selector ini sudah kedaluwarsa. Jalankan `d!model` lagi.")
                    .ephemeral(true),
            ),
        )
        .await?;
        return Ok(());
    }

    if !has_manage_guild_comp(comp.member.as_ref().and_then(|m| m.permissions)) {
        comp.create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content("❌ Kamu butuh izin **Manage Server** untuk mengganti model.")
                    .ephemeral(true),
            ),
        )
        .await?;
        return Ok(());
    }

    match kind {
        "model_search" => {
            // Modal must be the first response (never defer before modal).
            let current_q = state
                .model_sessions
                .get(session_id)
                .map(|s| s.query.clone())
                .unwrap_or_default();
            let modal = CreateModal::new(
                format!("model_search_modal:{session_id}"),
                "Cari model",
            )
            .components(vec![CreateActionRow::InputText(
                CreateInputText::new(
                    InputTextStyle::Short,
                    "Kata kunci (kosongkan untuk hapus filter)",
                    "query",
                )
                .placeholder("contoh: gemini, glm, deepseek, claude")
                .required(false)
                .max_length(80)
                .value(current_q),
            )]);
            comp.create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                .await?;
        }
        "model_target" => {
            let ComponentInteractionDataKind::StringSelect { ref values } = comp.data.kind else {
                return Ok(());
            };
            let Some(target_key) = values.first().cloned() else {
                return Ok(());
            };
            if let Some(mut s) = state.model_sessions.get_mut(session_id) {
                s.target_key = Some(target_key.clone());
                s.provider_name = None;
                s.query.clear();
                s.page = 0;
            }
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let (embed, rows) = build_provider_view(state, session_id, &target_key);
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
        }
        "model_provider" => {
            let ComponentInteractionDataKind::StringSelect { ref values } = comp.data.kind else {
                return Ok(());
            };
            let Some(provider_name) = values.first().cloned() else {
                return Ok(());
            };
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let models = fetch_provider_models(state, &provider_name).await;
            let session_snap = {
                let Some(mut s) = state.model_sessions.get_mut(session_id) else {
                    return Ok(());
                };
                let target_key = s.target_key.clone().unwrap_or_else(|| "chat".into());
                let cur_model = state.config.read().unwrap().get_target_value(&target_key).0;
                s.provider_name = Some(provider_name);
                s.models = models;
                s.active_model = cur_model;
                s.query.clear();
                s.page = 0;
                s.clone()
            };
            let (embed, rows) = build_model_view(session_id, &session_snap, None);
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
        }
        "model_providerback" => {
            let target_key = state
                .model_sessions
                .get_mut(session_id)
                .map(|mut s| {
                    s.page = 0;
                    s.query.clear();
                    s.target_key.clone().unwrap_or_else(|| "chat".into())
                })
                .unwrap_or_else(|| "chat".into());
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let (embed, rows) = build_provider_view(state, session_id, &target_key);
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
        }
        "model_searchclear" => {
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let snap = state.model_sessions.get_mut(session_id).map(|mut s| {
                s.query.clear();
                s.page = 0;
                s.clone()
            });
            if let Some(s) = snap {
                let (embed, rows) = build_model_view(session_id, &s, None);
                comp.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().embed(embed).components(rows),
                )
                .await?;
            }
        }
        "model_page" => {
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let new_page = extra.parse::<usize>().unwrap_or(0);
            let snap = state.model_sessions.get_mut(session_id).map(|mut s| {
                s.page = new_page;
                s.clone()
            });
            if let Some(s) = snap {
                let (embed, rows) = build_model_view(session_id, &s, None);
                comp.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().embed(embed).components(rows),
                )
                .await?;
            }
        }
        "model_back" => {
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            if let Some(mut s) = state.model_sessions.get_mut(session_id) {
                s.page = 0;
                s.query.clear();
            }
            let (embed, rows) = build_target_view(state, session_id, None);
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
        }
        "model_pick" => {
            let ComponentInteractionDataKind::StringSelect { ref values } = comp.data.kind else {
                return Ok(());
            };
            let Some(model) = values.first().cloned() else {
                return Ok(());
            };
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let snap = {
                let Some(mut s) = state.model_sessions.get_mut(session_id) else {
                    return Ok(());
                };
                let target_key = s.target_key.clone().unwrap_or_else(|| "chat".into());
                let prov = s.provider_name.clone();
                let _ = state.config.write().unwrap().set_target_model(
                    &target_key,
                    &model,
                    prov.as_deref(),
                    false,
                );
                s.active_model = Some(model.clone());
                s.clone()
            };
            let notice = format!("✅ Diganti ke `{model}` (runtime). Klik Simpan untuk permanen.");
            let (embed, rows) = build_model_view(session_id, &snap, Some(&notice));
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
        }
        "model_save" => {
            let snap = state.model_sessions.remove(session_id).map(|(_, s)| s);
            comp.create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
                .await?;
            let _ = comp.message.delete(&ctx.http).await;
            if let Some(s) = snap {
                let target_key = s.target_key.unwrap_or_else(|| "chat".into());
                let model = s.active_model.unwrap_or_default();
                let saved = state
                    .config
                    .write()
                    .unwrap()
                    .save_target(&target_key, &model, s.provider_name.as_deref());
                let content = if saved {
                    format!("✅ {target_key} disimpan: `{model}`")
                } else {
                    "❌ Gagal menyimpan model. Cek log bot.".into()
                };
                let _ = comp
                    .create_followup(
                        &ctx.http,
                        serenity::all::CreateInteractionResponseFollowup::new().content(content),
                    )
                    .await;
            }
        }
        "model_cancel" => {
            state.model_sessions.remove(session_id);
            let embed = CreateEmbed::new()
                .title("⚙ Model Configuration")
                .description("⏱ Dibatalkan — tidak ada perubahan.")
                .color(0x95a5a6);
            comp.create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .components(vec![]),
                ),
            )
            .await?;
        }
        _ => {}
    }
    Ok(())
}

pub async fn handle_modal(
    ctx: &Context,
    state: &AppState,
    modal: &ModalInteraction,
) -> anyhow::Result<()> {
    let parts: Vec<&str> = modal.data.custom_id.split(':').collect();
    if parts.first().copied() != Some("model_search_modal") {
        return Ok(());
    }
    let session_id = parts.get(1).copied().unwrap_or("");
    let raw_query = modal
        .data
        .components
        .iter()
        .flat_map(|row| row.components.iter())
        .find_map(|c| match c {
            serenity::all::ActionRowComponent::InputText(it) if it.custom_id == "query" => {
                it.value.clone()
            }
            _ => None,
        })
        .unwrap_or_default();

    modal
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;
    let snap = state.model_sessions.get_mut(session_id).map(|mut s| {
        s.query = raw_query.trim().to_string();
        s.page = 0;
        s.clone()
    });
    if let Some(s) = snap {
        let (embed, rows) = build_model_view(session_id, &s, None);
        modal
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(embed).components(rows),
            )
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_rows_respect_discord_5_button_limit() {
        let rows = build_nav_rows("sess1", 1, 5, true);
        assert_eq!(rows.len(), 2);
        for row in rows {
            if let CreateActionRow::Buttons(btns) = row {
                assert!(btns.len() <= 5);
            }
        }
    }

    #[test]
    fn filter_models_matches_all_keywords_case_insensitive() {
        let items = vec![
            ModelCatalogItem { id: "google/gemini-2.5-flash".into(), vision: true, video: true },
            ModelCatalogItem { id: "deepseek/deepseek-v4".into(), vision: false, video: false },
            ModelCatalogItem { id: "z-ai/glm-5-flash".into(), vision: true, video: false },
        ];
        let out = filter_models(&items, "GEMINI flash");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "google/gemini-2.5-flash");
    }

    #[test]
    fn local_provider_keeps_model_ids_without_slash() {
        let entries = vec![
            ModelCatalogItem { id: "gemma-4-e4b".into(), vision: false, video: false },
        ];
        assert_eq!(filter_junk_models("http://127.0.0.1:8080/v1", entries.clone()).len(), 1);

        let remote_many: Vec<ModelCatalogItem> = (0..12)
            .map(|i| ModelCatalogItem {
                id: if i == 0 { "junk".into() } else { format!("org/model-{i}") },
                vision: false,
                video: false,
            })
            .collect();
        let filtered = filter_junk_models("https://openrouter.ai/api/v1", remote_many);
        assert_eq!(filtered.len(), 11);
        assert!(!filtered.iter().any(|m| m.id == "junk"));
    }
}
