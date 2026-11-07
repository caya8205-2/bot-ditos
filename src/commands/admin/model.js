'use strict';

/**
 * d!model - ganti model tanpa restart bot.
 *
 * Satu selector untuk empat target: chat, vision (gambar), vision (video), dan
 * fallback. Alurnya: pilih target -> pilih model dari katalog provider.
 *
 * Perubahan berlaku langsung di runtime. Tombol Simpan menulis ke config.yaml
 * supaya bertahan setelah restart.
 */

const {
    EmbedBuilder,
    ActionRowBuilder,
    StringSelectMenuBuilder,
    StringSelectMenuOptionBuilder,
    ButtonBuilder,
    ButtonStyle,
    ModalBuilder,
    TextInputBuilder,
    TextInputStyle,
    PermissionFlagsBits,
} = require('discord.js');

const botConfig = require('../../utils/botConfig');
const catalog = require('../../utils/modelCatalog');

const MODELS_PER_PAGE = 25;
// Selector kedaluwarsa supaya tidak menggantung selamanya kalau ditinggal.
const SESSION_TTL_MS = 5 * 60 * 1000;

// Sesi selector aktif per pesan, supaya tidak bocor antar pemakaian.
const sessions = new Map();

/**
 * Hanya pemegang izin Manage Server yang boleh mengganti model.
 */
function canManage(interaction) {
    return Boolean(interaction.memberPermissions?.has(PermissionFlagsBits.ManageGuild));
}

function truncate(text, max) {
    if (!text) return '';
    return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/**
 * Buat sesi baru sekaligus menjadwalkan kedaluwarsa.
 * Timer di-unref supaya tidak menahan proses tetap hidup saat bot dimatikan.
 */
function createSession(sessionId, ownerId) {
    const timer = setTimeout(() => {
        sessions.delete(sessionId);
        console.log(`[Model] Sesi selector ${sessionId} kedaluwarsa`);
    }, SESSION_TTL_MS);
    if (typeof timer.unref === 'function') timer.unref();

    sessions.set(sessionId, {
        ownerId,
        targetKey: null,
        providerName: null,
        models: [],
        page: 0,
        activeModel: null,
        // Kata kunci pencarian model. Kosong berarti tampilkan semua.
        query: '',
        timer,
    });
}

function dropSession(sessionId) {
    const session = sessions.get(sessionId);
    if (session?.timer) clearTimeout(session.timer);
    sessions.delete(sessionId);
}

/**
 * Ringkasan nilai efektif semua target, dipakai di embed utama.
 */
function buildTargetSummary() {
    return botConfig.getModelTargets().map((t) => {
        const value = botConfig.getTargetValue(t.key);
        const provider = value.provider ? ` · ${value.provider}` : '';
        const model = value.model || 'belum diset';
        return {
            ...t,
            model,
            provider: value.provider,
            line: `**${t.label}** — \`${model}\`${provider}`,
        };
    });
}

function buildTargetEmbed(summary) {
    return new EmbedBuilder()
        .setTitle('⚙ Model Configuration')
        .setDescription(
            'Pilih model apa yang mau diubah.\n\n' +
            summary.map((s) => s.line).join('\n')
        )
        .setFooter({ text: 'Berlaku langsung · tombol Simpan untuk permanen' })
        .setColor(0x5865f2);
}

function buildTargetSelect(sessionId, summary) {
    const options = summary.map((s) =>
        new StringSelectMenuOptionBuilder()
            .setLabel(truncate(s.label, 100))
            .setValue(s.key)
            .setDescription(truncate(`${s.model}${s.provider ? ' · ' + s.provider : ''}`, 100))
    );

    return new ActionRowBuilder().addComponents(
        new StringSelectMenuBuilder()
            .setCustomId(`model_target:${sessionId}`)
            .setPlaceholder('Pilih yang mau diubah...')
            .addOptions(options)
    );
}

/**
 * Saring daftar model dengan kata kunci.
 *
 * Semua kata harus muncul di id model (AND), tidak peka huruf besar/kecil.
 * Contoh: "gemini flash" hanya cocok untuk id yang memuat keduanya.
 */
function filterModels(models, query) {
    const terms = String(query || '').toLowerCase().split(/\s+/).filter(Boolean);
    if (!terms.length) return models;
    return models.filter((m) => {
        const hay = String(m.id || '').toLowerCase();
        return terms.every((t) => hay.includes(t));
    });
}

function buildModelEmbed({ target, providerName, models, page, activeModel, total, query, allCount }) {
    const totalPages = Math.max(1, Math.ceil(models.length / MODELS_PER_PAGE));
    const filterLine = query
        ? `**Filter:** \`${query}\` · ${models.length} dari ${allCount ?? models.length} model\n`
        : '';

    return new EmbedBuilder()
        .setTitle(`⚙ ${target.label}`)
        .setDescription(
            `**Provider:** \`${providerName}\`\n` +
            `**Sekarang:** \`${activeModel || 'belum diset'}\`\n` +
            filterLine +
            `\nPilih model dari daftar di bawah. ` +
            `(${models.length} model, halaman ${page + 1}/${totalPages})`
        )
        .setFooter({
            text: total > models.length
                ? `Menampilkan ${models.length} dari ${total} model · pakai tombol navigasi`
                : `${models.length} model tersedia`,
        })
        .setColor(0x5865f2);
}

/**
 * Ambil daftar model dari katalog provider, urutkan: yang vision-capable
 * lebih dulu, lalu alfabetis.
 */
async function fetchProviderModels(providerName) {
    const provider = botConfig.getProviderByName(providerName);
    if (!provider) return { models: [], total: 0, entries: 0, filteredOut: 0 };

    const byId = await catalog.loadCatalog({
        baseURL: provider.base_url,
        apiKey: provider.apiKey || botConfig.resolveProviderKey(provider),
        label: provider.name,
    });

    if (!byId) return { models: [], total: 0, entries: 0, filteredOut: 0 };

    const entries = [...byId.entries()];

    // Sebagian katalog gateway pihak ketiga memuat entri yang bukan model sama
    // sekali, misal "9router" atau "sementara". Entri seperti itu tidak punya
    // "/" dan hanya menghasilkan error kalau dipilih.
    //
    // Tapi server lokal (llama.cpp, Ollama) justru sering memberi satu nama
    // model polos tanpa "/", misal "gemma-4-e4b-hauhau". Filter buta akan
    // membuang satu-satunya model yang tersedia, jadi filter hanya diterapkan
    // pada provider remote dengan katalog besar.
    const isLocalProvider = /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:|\/)/i.test(provider.base_url || '');
    const appliesJunkFilter = !isLocalProvider && entries.length > 10;

    const kept = appliesJunkFilter
        ? entries.filter(([id]) => id.includes('/'))
        : entries;

    // Kalau filter justru mengosongkan daftar, tetap tampilkan apa adanya:
    // lebih baik user melihat nama model asli daripada daftar kosong.
    const usable = kept.length ? kept : entries;

    const all = usable
        .map(([id, info]) => ({
            id,
            vision: info.vision,
            video: info.video,
        }))
        .sort((a, b) => {
            if (a.vision !== b.vision) return a.vision ? -1 : 1;
            return a.id.localeCompare(b.id);
        });

    return {
        models: all,
        total: all.length,
        entries: entries.length,
        filteredOut: entries.length - kept.length,
    };
}

function buildModelSelect(sessionId, page, models, activeModel) {
    const start = page * MODELS_PER_PAGE;
    const slice = models.slice(start, start + MODELS_PER_PAGE);

    const options = slice.map((m, i) => {
        const badges = [m.vision ? '👁' : null, m.video ? '🎬' : null]
            .filter(Boolean)
            .join('');
        const isCurrent = m.id === activeModel;
        return new StringSelectMenuOptionBuilder()
            .setLabel(truncate(m.id, 100))
            .setValue(m.id)
            .setDescription(
                truncate(
                    `${isCurrent ? 'sedang dipakai · ' : ''}${badges || 'teks'} · #${start + i + 1}`,
                    100
                )
            )
            .setDefault(isCurrent);
    });

    return new ActionRowBuilder().addComponents(
        new StringSelectMenuBuilder()
            .setCustomId(`model_pick:${sessionId}`)
            .setPlaceholder('Pilih model...')
            .addOptions(options)
    );
}

/**
 * Baris tombol navigasi dan aksi.
 *
 * Discord membatasi 5 komponen per ActionRow, jadi navigasi halaman dipisah
 * dari tombol aksi. Menggabungkan keenamnya dalam satu baris membuat seluruh
 * pesan ditolak dengan "Must be between 1 and 5 in length".
 */
function buildNavRows(sessionId, page, totalPages, opts = {}) {
    const paginationButtons = [
        new ButtonBuilder()
            .setCustomId(`model_page:${sessionId}:${page - 1}`)
            .setLabel('◀')
            .setStyle(ButtonStyle.Secondary)
            .setDisabled(page <= 0),
        new ButtonBuilder()
            .setCustomId(`model_page:${sessionId}:${page + 1}`)
            .setLabel('▶')
            .setStyle(ButtonStyle.Secondary)
            .setDisabled(page >= totalPages - 1),
        new ButtonBuilder()
            .setCustomId(`model_search:${sessionId}`)
            .setLabel(opts.hasQuery ? '🔍 Cari lagi' : '🔍 Cari model')
            .setStyle(ButtonStyle.Primary),
    ];

    if (opts.hasQuery) {
        paginationButtons.push(
            new ButtonBuilder()
                .setCustomId(`model_searchclear:${sessionId}`)
                .setLabel('✖ Hapus filter')
                .setStyle(ButtonStyle.Secondary)
        );
    }

    // Discord membatasi 5 komponen per baris, jadi navigasi dan aksi dipisah.
    const pagination = new ActionRowBuilder().addComponents(...paginationButtons);

    const actions = new ActionRowBuilder().addComponents(
        new ButtonBuilder()
            .setCustomId(`model_providerback:${sessionId}`)
            .setLabel('↩ Ganti provider')
            .setStyle(ButtonStyle.Secondary),
        new ButtonBuilder()
            .setCustomId(`model_back:${sessionId}`)
            .setLabel('↩ Ganti target')
            .setStyle(ButtonStyle.Secondary),
        new ButtonBuilder()
            .setCustomId(`model_save:${sessionId}`)
            .setLabel('💾 Simpan')
            .setStyle(ButtonStyle.Success),
        new ButtonBuilder()
            .setCustomId(`model_cancel:${sessionId}`)
            .setLabel('Batal')
            .setStyle(ButtonStyle.Danger)
    );

    return [pagination, actions];
}

/**
 * Modal pencarian model.
 *
 * Katalog provider berbayar (ZenMux, dsb.) bisa berisi ratusan model, jadi
 * menelusuri halaman satu per satu tidak praktis. Modal dipakai karena Discord
 * tidak menyediakan input teks bebas di dalam pesan biasa.
 */
async function showSearchModal(interaction, sessionId, session) {
    const modal = new ModalBuilder()
        .setCustomId(`model_search_modal:${sessionId}`)
        .setTitle('Cari model');

    const input = new TextInputBuilder()
        .setCustomId('query')
        .setLabel('Kata kunci (kosongkan untuk hapus filter)')
        .setPlaceholder('contoh: gemini, glm, deepseek, claude')
        .setStyle(TextInputStyle.Short)
        .setRequired(false)
        .setMaxLength(80)
        .setValue(session.query || '');

    modal.addComponents(new ActionRowBuilder().addComponents(input));
    return interaction.showModal(modal);
}

/**
 * Tampilkan daftar model sebuah target.
 * @param {object} ctx message atau interaction
 */
async function showModels(ctx, sessionId, targetKey, isInteraction = false, opts = {}) {
    const session = sessions.get(sessionId);
    if (!session) return;

    const target = botConfig.getModelTarget(targetKey);
    if (!target) return;

    const value = botConfig.getTargetValue(targetKey);
    // Provider yang dipilih di langkah sebelumnya. Kalau tidak ada (mis. halaman
    // dipanggil ulang), pakai provider target atau provider chat sebagai acuan.
    const providerName = opts.providerName || session.providerName || value.provider
        || botConfig.getActiveProviderName();
    const provider = botConfig.getProviderByName(providerName);

    if (!provider) {
        const embed = new EmbedBuilder()
            .setTitle('⚙ Model Configuration')
            .setDescription(
                `❌ Target \`${target.label}\` belum punya provider yang valid ` +
                `(sekarang: \`${providerName || 'kosong'}\`).`
            )
            .setColor(0xed4245);
        return isInteraction
            ? ctx.editReply({ embeds: [embed], components: [] })
            : ctx.reply({ embeds: [embed] });
    }

    const { models, total, entries, filteredOut } = await fetchProviderModels(providerName);
    session.models = models;
    session.providerName = providerName;
    session.targetKey = targetKey;
    session.activeModel = value.model;

    if (!models.length) {
        console.warn(
            `[Model] ${providerName}: katalog ${entries} entri, ${filteredOut} difilter, ` +
            `${models.length} dipakai`
        );
        const embed = new EmbedBuilder()
            .setTitle(`⚙ ${target.label}`)
            .setDescription(
                entries === 0
                    ? `❌ Tidak bisa membaca daftar model dari \`${providerName}\`.\n` +
                      'Provider tidak mengembalikan model apa pun. Pastikan base URL dan API key provider benar.'
                    : `⚠️ \`${providerName}\` mengembalikan ${entries} entri, ` +
                      'tapi semuanya tidak dikenali sebagai nama model.\n' +
                      'Cek output `GET /v1/models` provider tersebut.'
            )
            .setColor(0xed4245);
        return isInteraction
            ? ctx.editReply({ embeds: [embed], components: [] })
            : ctx.reply({ embeds: [embed] });
    }

    const query = session.query || '';
    const visible = filterModels(models, query);

    if (!visible.length) {
        const embed = new EmbedBuilder()
            .setTitle(`⚙ ${target.label}`)
            .setDescription(
                `**Provider:** \`${providerName}\`\n` +
                `**Filter:** \`${query}\`\n\n` +
                `❌ Tidak ada model yang cocok. Coba kata kunci lain, atau hapus filternya.`
            )
            .setColor(0xed4245);

        const row = new ActionRowBuilder().addComponents(
            new ButtonBuilder()
                .setCustomId(`model_search:${sessionId}`)
                .setLabel('🔍 Cari lagi')
                .setStyle(ButtonStyle.Primary),
            new ButtonBuilder()
                .setCustomId(`model_searchclear:${sessionId}`)
                .setLabel('✖ Hapus filter')
                .setStyle(ButtonStyle.Secondary),
            new ButtonBuilder()
                .setCustomId(`model_providerback:${sessionId}`)
                .setLabel('↩ Ganti provider')
                .setStyle(ButtonStyle.Secondary),
            new ButtonBuilder()
                .setCustomId(`model_back:${sessionId}`)
                .setLabel('↩ Ganti target')
                .setStyle(ButtonStyle.Secondary)
        );

        return isInteraction
            ? ctx.editReply({ embeds: [embed], components: [row] })
            : ctx.reply({ embeds: [embed], components: [row] });
    }

    const totalPages = Math.max(1, Math.ceil(visible.length / MODELS_PER_PAGE));
    const page = Math.min(session.page, totalPages - 1);
    session.page = page;

    const embed = buildModelEmbed({
        target,
        providerName,
        models: visible,
        page,
        activeModel: session.activeModel,
        total,
        query,
        allCount: models.length,
    });
    if (opts.notice) embed.setDescription(`${opts.notice}\n\n${embed.data.description}`);

    const components = [
        buildModelSelect(sessionId, page, visible, session.activeModel),
        ...buildNavRows(sessionId, page, totalPages, { hasQuery: Boolean(query) }),
    ];

    return isInteraction
        ? ctx.editReply({ embeds: [embed], components })
        : ctx.reply({ embeds: [embed], components });
}

/**
 * Embed untuk langkah pemilihan provider, di antara target dan model.
 */
function buildProviderEmbed(target, providers, currentProvider) {
    const lines = providers.map((p) => {
        const mark = p.name === currentProvider ? ' ← sekarang' : '';
        return `• **${p.name}**${mark}\n  \`${p.base_url}\``;
    });

    return new EmbedBuilder()
        .setTitle(`⚙ ${target.label} → Pilih provider`)
        .setDescription(
            `Model diambil dari katalog provider, jadi provider dipilih dulu.\n\n` +
            lines.join('\n')
        )
        .setFooter({ text: 'Setelah provider dipilih, daftar modelnya muncul' })
        .setColor(0x5865f2);
}

function buildProviderSelect(sessionId, providers, currentProvider) {
    const options = providers.map((p) => {
        const isCurrent = p.name === currentProvider;
        const option = new StringSelectMenuOptionBuilder()
            .setLabel(truncate(p.name, 100))
            .setValue(p.name)
            .setDescription(
                truncate(`${isCurrent ? 'sedang dipakai · ' : ''}${p.base_url}`, 100)
            );

        // Jangan pakai setDefault untuk provider aktif. Option yang di-default
        // tampil seolah sudah dipilih sebelum user menyentuhnya, dan memilih
        // ulang nilai yang sama tidak memicu interaksi — akibatnya langkah ke
        // daftar model tidak pernah jalan. Status aktif ditandai di deskripsi.
        return option;
    });

    return new ActionRowBuilder().addComponents(
        new StringSelectMenuBuilder()
            .setCustomId(`model_provider:${sessionId}`)
            .setPlaceholder('Pilih provider...')
            .addOptions(options)
    );
}

/**
 * Langkah pemilihan provider untuk sebuah target.
 *
 * Provider menentukan model apa saja yang tersedia, jadi tidak boleh dilewati:
 * daftar model hanya bermakna untuk satu provider tertentu.
 */
async function showProviders(ctx, sessionId, targetKey, isInteraction = false) {
    const session = sessions.get(sessionId);
    if (!session) return;

    const target = botConfig.getModelTarget(targetKey);
    if (!target) return;

    const providers = botConfig.getProviders();
    if (!providers.length) {
        const embed = new EmbedBuilder()
            .setTitle('⚙ Model Configuration')
            .setDescription('❌ Belum ada provider di `config.yaml`. Tambahkan dulu daftar provider.')
            .setColor(0xed4245);
        return isInteraction
            ? ctx.editReply({ embeds: [embed], components: [] })
            : ctx.reply({ embeds: [embed] });
    }

    const value = botConfig.getTargetValue(targetKey);
    const currentProvider = value.provider || botConfig.getActiveProviderName();

    session.targetKey = targetKey;
    session.providerName = null;
    session.models = [];
    session.page = 0;

    const embed = buildProviderEmbed(target, providers, currentProvider);

    // Provider saat ini ditandai, tapi tetap bisa memilih yang lain. Tombol
    // kembali mengarah ke menu target, bukan ke daftar model, karena belum ada
    // model yang dipilih.
    const components = [
        buildProviderSelect(sessionId, providers, currentProvider),
        new ActionRowBuilder().addComponents(
            new ButtonBuilder()
                .setCustomId(`model_back:${sessionId}`)
                .setLabel('↩ Ganti target')
                .setStyle(ButtonStyle.Secondary),
            new ButtonBuilder()
                .setCustomId(`model_cancel:${sessionId}`)
                .setLabel('Batal')
                .setStyle(ButtonStyle.Danger)
        ),
    ];

    return isInteraction
        ? ctx.editReply({ embeds: [embed], components })
        : ctx.reply({ embeds: [embed], components });
}

/**
 * Kembali ke menu pilih target.
 */
async function showTargets(ctx, sessionId, isInteraction, notice = null) {
    const summary = buildTargetSummary();
    const embed = buildTargetEmbed(summary);
    if (notice) embed.setDescription(`${notice}\n\n${embed.data.description}`);

    const components = [buildTargetSelect(sessionId, summary)];
    return isInteraction
        ? ctx.editReply({ embeds: [embed], components })
        : ctx.reply({ embeds: [embed], components });
}

module.exports = {
    name: 'model',
    description: 'Ganti model chat, vision, video, atau fallback tanpa restart',
    aliases: ['models', 'llmmodel'],
    help: '`set <target> <model> [--save]` ubah model · `info`/`status` lihat model aktif · tanpa argumen buka selector',
    adminOnly: true,

    // Dipakai test untuk memastikan batas komponen Discord tidak dilanggar.
    internals: {
        buildNavRows,
        buildProviderSelect,
        buildProviderEmbed,
        buildModelSelect,
        buildModelEmbed,
        fetchProviderModels,
        filterModels,
        showSearchModal,
        SESSION_TTL_MS,
    },

    async execute(message, args) {
        // Ganti model memengaruhi semua orang di server, jadi dibatasi.
        if (!message.member?.permissions?.has(PermissionFlagsBits.ManageGuild)) {
            return message.reply('❌ Kamu butuh izin **Manage Server** untuk memakai command ini.');
        }

        const sub = (args[0] || '').toLowerCase();

        // d!model set <target> <nama-model> [--save]
        if (sub === 'set') {
            const targetKey = (args[1] || '').toLowerCase();
            const model = args.slice(2).filter((a) => a !== '--save').join(' ').trim();
            const persist = args.includes('--save');

            if (!targetKey || !model) {
                const targets = botConfig.getModelTargets().map((t) => t.key).join(' | ');
                return message.reply(
                    `Format: \`d!model set <target> <nama-model> [--save]\`\nTarget: \`${targets}\``
                );
            }

            try {
                botConfig.setTargetModel(targetKey, model, null, persist);
                return message.reply(
                    `✅ ${targetKey} diganti ke \`${model}\`${persist ? ' dan disimpan' : ' (runtime saja)'}.`
                );
            } catch (error) {
                return message.reply(`❌ ${error.message}`);
            }
        }

        if (sub === 'info' || sub === 'status') {
            const summary = buildTargetSummary();
            const embed = new EmbedBuilder()
                .setTitle('⚙ Model Configuration')
                .addFields(
                    summary.map((s) => ({
                        name: s.label,
                        value: `\`${s.model}\`${s.provider ? `\n${s.provider}` : ''}`,
                        inline: true,
                    }))
                )
                .setFooter({ text: botConfig.getConfigPath() })
                .setColor(0x5865f2);
            return message.reply({ embeds: [embed] });
        }

        if (!botConfig.getProviders().length) {
            return message.reply(
                '❌ Belum ada provider di `config.yaml`. Tambahkan dulu daftar provider.'
            );
        }

        const sessionId = `${message.id}`;
        createSession(sessionId, message.author.id);
        return showTargets(message, sessionId, false);
    },

    /**
     * Handler interaksi untuk komponen yang dibuat command ini.
     * @returns {Promise<boolean>} true kalau interaksi ini ditangani
     */
    async handleInteraction(interaction) {
        const id = interaction.customId || '';
        if (!id.startsWith('model_')) return false;

        const [kind, sessionId, extra] = id.split(':');
        const session = sessions.get(sessionId);

        if (!session) {
            await interaction.reply({
                content: '⌛ Selector ini sudah kedaluwarsa. Jalankan `d!model` lagi.',
                ephemeral: true,
            });
            return true;
        }

        if (!canManage(interaction)) {
            await interaction.reply({
                content: '❌ Kamu butuh izin **Manage Server** untuk mengganti model.',
                ephemeral: true,
            });
            return true;
        }

        if (kind === 'model_target' && interaction.isStringSelectMenu()) {
            const targetKey = interaction.values?.[0];
            if (!targetKey) return true;

            session.page = 0;
            session.providerName = null;
            session.query = '';
            await interaction.deferUpdate();
            // Provider dulu: daftar model hanya bermakna untuk satu provider.
            await showProviders(interaction, sessionId, targetKey, true);
            return true;
        }

        if (kind === 'model_provider' && interaction.isStringSelectMenu()) {
            const providerName = interaction.values?.[0];
            if (!providerName) return true;

            session.page = 0;
            session.providerName = providerName;
            session.query = '';
            await interaction.deferUpdate();
            await showModels(interaction, sessionId, session.targetKey, true, { providerName });
            return true;
        }

        if (kind === 'model_providerback' && interaction.isButton()) {
            session.page = 0;
            session.query = '';
            await interaction.deferUpdate();
            await showProviders(interaction, sessionId, session.targetKey, true);
            return true;
        }

        if (kind === 'model_search' && interaction.isButton()) {
            // showModal harus jadi respons pertama, jadi tidak boleh deferUpdate.
            return showSearchModal(interaction, sessionId, session).then(() => true);
        }

        if (kind === 'model_searchclear' && interaction.isButton()) {
            session.query = '';
            session.page = 0;
            await interaction.deferUpdate();
            await showModels(interaction, sessionId, session.targetKey, true);
            return true;
        }

        if (kind === 'model_search_modal' && interaction.isModalSubmit()) {
            const raw = interaction.fields.getTextInputValue('query') || '';
            session.query = raw.trim();
            session.page = 0;
            await interaction.deferUpdate();
            await showModels(interaction, sessionId, session.targetKey, true);
            return true;
        }

        if (kind === 'model_back' && interaction.isButton()) {
            session.page = 0;
            session.query = '';
            await interaction.deferUpdate();
            await showTargets(interaction, sessionId, true);
            return true;
        }

        if (kind === 'model_page' && interaction.isButton()) {
            session.page = Math.max(0, Number(extra) || 0);
            await interaction.deferUpdate();
            await showModels(interaction, sessionId, session.targetKey, true);
            return true;
        }

        if (kind === 'model_pick' && interaction.isStringSelectMenu()) {
            const model = interaction.values?.[0];
            if (!model) {
                await interaction.reply({
                    content: '❌ Tidak ada model yang dipilih.',
                    ephemeral: true,
                });
                return true;
            }

            botConfig.setTargetModel(session.targetKey, model, session.providerName, false);
            session.activeModel = model;

            await interaction.deferUpdate();
            await showModels(interaction, sessionId, session.targetKey, true, {
                notice: `✅ Diganti ke \`${model}\` (runtime). Klik Simpan untuk permanen.`,
            });
            return true;
        }

        if (kind === 'model_save' && interaction.isButton()) {
            const model = session.activeModel;
            const targetKey = session.targetKey;
            const saved = botConfig.saveTargetToDisk(targetKey, model, session.providerName);

            // Embed selector dihapus setelah disimpan supaya tidak menggantung.
            await interaction.deferUpdate();
            await interaction.message.delete().catch(() => {});

            // Konfirmasi dikirim biasa (bukan ephemeral) supaya semua orang
            // di channel tahu model sudah berganti.
            await interaction.followUp({
                content: saved
                    ? `✅ ${targetKey} disimpan: \`${model}\``
                    : '❌ Gagal menyimpan model. Cek log bot.',
            });

            dropSession(sessionId);
            return true;
        }

        if (kind === 'model_cancel' && interaction.isButton()) {
            dropSession(sessionId);
            await interaction.update({
                embeds: [
                    new EmbedBuilder()
                        .setTitle('⚙ Model Configuration')
                        .setDescription('⏱ Dibatalkan — tidak ada perubahan.')
                        .setColor(0x95a5a6),
                ],
                components: [],
            });
            return true;
        }

        return false;
    },

    sessions,
    SESSION_TTL_MS,
};
