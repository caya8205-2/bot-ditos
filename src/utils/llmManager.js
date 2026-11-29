

const {
    GROQ_KEYS,
    callGroqWithFallback,
} = require('./groqManager');
const niner = require('./ninerManager');
const {
    NINER_BASE_URL,
    getNinerModel,
    getNinerProvider,
    getNinerFallbackModel,
    NINER_FALLBACK_BASE_URL,
    NINER_TIMEOUT_MS,
    isNinerAvailable,
    isFallbackProviderAvailable,
    callNiner,
    callNinerFallbackProvider,
} = niner;
const { isVisionSupported, isVisionSupportedAsync, isVideoSupported } = require('./visionHelper');

const botConfig = require('./botConfig');

/**
 * Konfigurasi dari config.yaml, dengan env sebagai cadangan supaya setup lama
 * tetap jalan. Dibaca sebagai fungsi agar perubahan config langsung berlaku.
 */
function getGroqModel() {
    const section = botConfig.getSection('groq', {});
    return section.model || process.env.GROQ_FALLBACK_MODEL || 'llama-3.3-70b-versatile';
}

function getCooldownConfig() {
    const section = botConfig.getSection('cooldown', {});
    return {
        routerMs: Math.max(10000, botConfig.asNumber(section.router_ms, 60000)),
        groqMs: Math.max(10000, botConfig.asNumber(section.groq_ms, 60000)),
    };
}

const NINER_FALLBACK_COOLDOWN_MS = getCooldownConfig().routerMs;
const GROQ_FALLBACK_MODEL = getGroqModel();

let ninerUnavailableUntil = 0;
let lastNinerError = null;

// Model yang sedang di-cooldown di dalam router, beserta waktu berakhirnya.
// Dipisah dari cooldown provider supaya satu model yang down tidak
// mematikan seluruh router untuk model lain.
const modelCooldownUntil = new Map();
const lastModelErrors = new Map();

function getRouterModelChain() {
    const primary = getNinerModel();
    const chain = [primary];
    if (getNinerFallbackModel() && getNinerFallbackModel() !== primary) {
        chain.push(getNinerFallbackModel());
    }
    return chain.filter(Boolean);
}

/**
 * Chain lengkap dengan provider masing-masing.
 *
 * Base URL tiap entri diambil dari provider yang benar-benar dipilih untuk model
 * itu. Model fallback bisa berada di provider berbeda dari chat, jadi memakai
 * base URL provider utama akan mengirim model ke endpoint yang tidak punya model
 * tersebut.
 */
function getRouterProviderChain() {
    const primaryModel = getNinerModel();
    const primaryProvider = getNinerProvider();
    const chain = [{
        model: primaryModel,
        provider: 'niner-primary',
        baseURL: primaryProvider.baseURL,
        isFallbackProvider: false,
    }];

    const fallbackModel = getNinerFallbackModel();
    if (fallbackModel && fallbackModel !== primaryModel) {
        const fallbackProvider = niner.resolveFallbackProvider();
        chain.push({
            model: fallbackModel,
            provider: fallbackProvider.name || 'niner-fallback',
            baseURL: fallbackProvider.baseURL,
            isFallbackProvider: Boolean(fallbackProvider.isDedicated),
        });
    }

    return chain.filter((entry) => entry.model);
}

function isModelOnCooldown(model) {
    const until = modelCooldownUntil.get(model);
    if (!until) return false;
    if (Date.now() >= until) {
        modelCooldownUntil.delete(model);
        return false;
    }
    return true;
}

function markModelUnavailable(model, error) {
    lastModelErrors.set(model, error);
    modelCooldownUntil.set(model, Date.now() + NINER_FALLBACK_COOLDOWN_MS);
    console.warn(
        `[LLM] Model ${model} unavailable: ${error?.message || error}. ` +
        `Cooldown ${Math.ceil(NINER_FALLBACK_COOLDOWN_MS / 1000)}s.`
    );
}

function isRouterChainExhausted() {
    return getRouterModelChain().every((model) => isModelOnCooldown(model));
}

/**
 * Coba model utama router, lalu model fallback router, baru menyerah.
 * Melempar error terakhir kalau semua model di router gagal.
 */
async function callRouterChain(requestFn, options = {}) {
    const chain = getRouterProviderChain();
    const errors = [];
    let connectivityFailure = false;

    for (const entry of chain) {
        const { model, provider, baseURL, isFallbackProvider } = entry;

        if (isModelOnCooldown(model)) {
            const remaining = Math.ceil((modelCooldownUntil.get(model) - Date.now()) / 1000);
            console.log(`[LLM] Skip ${model}: masih cooldown (${remaining}s)`);
            continue;
        }

        try {
            // Kapabilitas dicek async di sini supaya katalog bisa dimuat kalau
            // cache masih kosong. Versi sinkron hanya membaca cache, dan kalau
            // provider baru hidup setelah bot start, model vision seperti
            // deepseek v4.1 salah dianggap teks murni.
            const supportsVision = await isVisionSupportedAsync(model);

            // Provider fallback punya base URL & API key sendiri, jadi caller-nya
            // juga berbeda. Test bisa inject lewat ninerFallbackCaller.
            const caller = isFallbackProvider
                ? (options.ninerFallbackCaller || callNinerFallbackProvider)
                : (options.ninerCaller || callNiner);

            const result = await caller((client) => requestFn(
                createModelBoundClient(client, model, undefined, { supportsVision }),
                { provider, model, baseURL, supportsVision }
            ));

            const content = extractChoiceContent(result);
            if (!content) {
                throw new Error(`${model} returned empty response`);
            }

            lastNinerError = null;
            lastModelErrors.delete(model);
            if (isFallbackProvider) {
                console.log(`[LLM] Request dilayani provider fallback ${baseURL} dengan model ${model}`);
            } else if (model !== getNinerModel()) {
                console.log(`[LLM] Request dilayani model fallback router: ${model}`);
            }
            return result;
        } catch (error) {
            errors.push(error);
            const fatal = isConnectivityError(error);
            if (fatal) {
                connectivityFailure = true;
                markModelUnavailable(model, error);
            } else {
                console.warn(
                    `[LLM] Model ${model} error non-fatal (${error.message}), coba model berikutnya.`
                );
            }
        }
    }

    const aggregate = new AggregateError(
        errors.length ? errors : [new Error('Semua model router sedang cooldown')],
        `Semua model provider gagal: ${chain.map((e) => e.model).join(' -> ')}`
    );
    aggregate.routerExhausted = true;
    aggregate.connectivityFailure = connectivityFailure;
    throw aggregate;
}

function createModelBoundClient(client, model, transformOptions = (options) => options, options = {}) {
    // Parameter untuk mematikan thinking dipasang di sini supaya berlaku untuk
    // semua pemanggil tanpa perlu diulang di setiap call site.
    const thinkingParams = require('./thinkingControl').buildThinkingParams(model);
    // Pemanggil yang sudah mengecek kapabilitas secara async boleh meneruskan
    // hasilnya. Kalau tidak, jatuh ke pembacaan cache seperti sebelumnya.
    const supportsVision = typeof options.supportsVision === 'boolean'
        ? options.supportsVision
        : isVisionSupported(model);

    const create = async (options = {}) => {
        let merged = transformOptions({ ...thinkingParams, ...options, model });

        // Normalisasi pesan untuk model non-vision:
        // Provider text-only seperti Groq melempar 400 "content must be a string"
        // jika dikirimi content berbentuk array of parts. Jika model tidak mendukung vision,
        // ekstrak teksnya dan gabungkan menjadi string tunggal.
        if (!supportsVision && Array.isArray(merged.messages)) {
            merged = {
                ...merged,
                messages: merged.messages.map((msg) => {
                    if (Array.isArray(msg?.content)) {
                        const text = msg.content
                            .filter((part) => part && (part.type === 'text' || typeof part === 'string'))
                            .map((part) => (typeof part === 'string' ? part : part.text || ''))
                            .filter(Boolean)
                            .join('\n');
                        return { ...msg, content: text };
                    }
                    return msg;
                }),
            };
        }

        if (!Object.keys(thinkingParams).length) {
            return client.chat.completions.create(merged);
        }

        try {
            return await client.chat.completions.create(merged);
        } catch (error) {
            // Metadata katalog bisa keliru: ada model yang dilaporkan bisa
            // dimatikan thinking-nya tapi justru menolak parameternya. Chat
            // tidak boleh gagal hanya karena itu, jadi dicoba sekali lagi tanpa
            // parameter thinking.
            if (!isThinkingParamRejection(error)) throw error;

            console.warn(
                `[Thinking] ${model} menolak parameter thinking ` +
                `(${JSON.stringify(thinkingParams)}), diulang tanpa parameter itu.`
            );

            const { thinking, reasoning_effort, enable_thinking, ...rest } = merged;
            return client.chat.completions.create(rest);
        }
    };

    return {
        chat: {
            completions: { create },
        },
    };
}

/**
 * Apakah error ini berasal dari parameter thinking yang tidak diterima model.
 *
 * Provider menyebut nama parameternya di pesan error, jadi dicocokkan ke nama
 * parameter yang kita kirim. Status 400/422 dipakai sebagai pembatas supaya
 * error lain tidak ikut diulang.
 */
function isThinkingParamRejection(error) {
    const status = error?.status || error?.statusCode || error?.response?.status;
    if (status && status !== 400 && status !== 422) return false;

    const detail = [
        error?.message,
        error?.response?.data?.error?.message,
        error?.response?.data?.message,
        JSON.stringify(error?.response?.data?.error || ''),
    ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();

    if (!detail) return false;

    const mentionsParam = ['thinking', 'reasoning_effort', 'enable_thinking', 'reasoning']
        .some((name) => detail.includes(name));
    const looksLikeRejection = [
        'invalid', 'unsupported', 'not support', 'unknown', 'unrecognized',
        'not allowed', 'unexpected', 'extra', 'failed',
    ].some((word) => detail.includes(word));

    return mentionsParam && looksLikeRejection;
}

function isGroqFallbackAvailable() {
    return GROQ_KEYS.length > 0;
}

function isConnectivityError(error) {
    if (!error) return false;
    const msg = (error.message || '').toLowerCase();
    const code = error.code || error.cause?.code;
    const status = error.status || error.statusCode || error.cause?.status;

    if (code && ['ECONNREFUSED', 'ECONNRESET', 'ETIMEDOUT', 'ENOTFOUND', 'EAI_AGAIN'].includes(code)) {
        return true;
    }
    if (status && (status >= 500 || status === 404)) {
        return true;
    }
    if (msg.includes('econnrefused') || msg.includes('timeout') || msg.includes('network') || msg.includes('fetch failed')) {
        return true;
    }
    return false;
}

function extractChoiceContent(result) {
    const message = result?.choices?.[0]?.message;
    if (!message) return '';

    const { stripReasoning } = require('./thinkingControl');

    // Hanya `content` yang boleh jadi jawaban. `reasoning_content` adalah proses
    // berpikir model, dan mengirimkannya ke chat berarti user membaca pikiran
    // mentah model, bukan jawabannya. Dulu isi reasoning dipakai sebagai
    // jawaban ketika content kosong, dan itulah yang membuat reasoning bocor.
    const content = stripReasoning(message.content?.trim());
    if (content) return content;

    return '';
}

function markNinerUnavailable(error) {
    lastNinerError = error;
    ninerUnavailableUntil = Date.now() + NINER_FALLBACK_COOLDOWN_MS;
    console.warn(
        `[LLM] Router unavailable: ${error?.message || error}. ` +
        `Semua model router di-cooldown ${Math.ceil(NINER_FALLBACK_COOLDOWN_MS / 1000)}s, pakai Groq.`
    );
}

async function callGroqFallback(requestFn, options = {}) {
    if (!isGroqFallbackAvailable() && !options.allowWithoutConfiguredKey) {
        throw new Error('Groq fallback tidak tersedia karena API key belum dikonfigurasi.');
    }

    const groqCaller = options.groqCaller || callGroqWithFallback;
    const result = await groqCaller((groq) => requestFn(
        createModelBoundClient(groq, GROQ_FALLBACK_MODEL),
        { provider: 'groq', model: GROQ_FALLBACK_MODEL }
    ));

    const content = extractChoiceContent(result);
    if (!content) {
        throw new Error('Groq returned empty response');
    }

    return result;
}

async function callNinerFallback(requestFn, options = {}) {
    if (!isNinerAvailable()) {
        return callGroqFallback(requestFn, options);
    }

    // Kalau semua model di router sedang cooldown, langsung ke Groq.
    if (Date.now() < ninerUnavailableUntil || isRouterChainExhausted()) {
        return callGroqFallback(requestFn, options);
    }

    try {
        // Coba model utama router dulu, lalu model fallback, baru Groq.
        return await callRouterChain(requestFn, options);
    } catch (routerError) {
        if (routerError.connectivityFailure) {
            markNinerUnavailable(routerError);
        } else {
            console.warn(
                `[LLM] Router gagal non-fatal (${routerError.message}), fallback ke Groq tanpa cooldown provider.`
            );
        }

        try {
            return await callGroqFallback(requestFn, options);
        } catch (groqError) {
            throw new AggregateError(
                [routerError, groqError],
                `Fallback router dan Groq sama-sama gagal. Router: ${routerError.message}. Groq: ${groqError.message}`
            );
        }
    }
}

async function callLLMWithFallback(requestFn, options = {}) {
    return callNinerFallback(requestFn, options);
}

/**
 * Cek model aktif yang akan digunakan di chat request berikutnya.
 * Memperhitungkan cooldown per-model di dalam router: kalau model utama
 * sedang cooldown tapi fallback router masih sehat, yang dilaporkan adalah
 * model fallback router (bukan langsung Groq).
 */
function getActiveChatModelInfo() {
    if (isNinerAvailable() && Date.now() >= ninerUnavailableUntil) {
        const chain = getRouterProviderChain();
        const active = chain.find((entry) => !isModelOnCooldown(entry.model));
        if (active) {
            return {
                provider: active.provider,
                baseURL: active.baseURL,
                model: active.model,
                supportsVision: isVisionSupported(active.model),
                isRouterFallback: active.model !== getNinerModel(),
                isFallbackProvider: active.isFallbackProvider,
            };
        }
    }

    return {
        provider: 'groq',
        baseURL: null,
        model: GROQ_FALLBACK_MODEL,
        supportsVision: isVisionSupported(GROQ_FALLBACK_MODEL),
        isRouterFallback: false,
        isFallbackProvider: false,
    };
}

function getLLMProviderStatus() {
    const chain = getRouterProviderChain();
    const now = Date.now();
    const activeInfo = getActiveChatModelInfo();

    return {
        primary: {
            provider: 'niner-primary',
            baseURL: NINER_BASE_URL,
            model: getNinerModel(),
            timeoutMs: NINER_TIMEOUT_MS,
            available: isNinerAvailable(),
            onCooldown: isModelOnCooldown(getNinerModel()),
            unavailableUntil: modelCooldownUntil.get(getNinerModel()) || 0,
            lastError: lastModelErrors.get(getNinerModel())?.message || null,
            supportsVision: isVisionSupported(getNinerModel()),
        },
        secondary: {
            provider: isFallbackProviderAvailable() ? 'niner-fallback' : 'niner-primary',
            baseURL: isFallbackProviderAvailable() ? NINER_FALLBACK_BASE_URL : NINER_BASE_URL,
            model: getNinerFallbackModel() || null,
            timeoutMs: NINER_TIMEOUT_MS,
            configured: Boolean(getNinerFallbackModel()),
            dedicatedProvider: isFallbackProviderAvailable(),
            available: Boolean(getNinerFallbackModel()) && isNinerAvailable(),
            onCooldown: getNinerFallbackModel() ? isModelOnCooldown(getNinerFallbackModel()) : false,
            unavailableUntil: getNinerFallbackModel() ? (modelCooldownUntil.get(getNinerFallbackModel()) || 0) : 0,
            lastError: getNinerFallbackModel()
                ? (lastModelErrors.get(getNinerFallbackModel())?.message || null)
                : null,
            supportsVision: isVisionSupported(getNinerFallbackModel()),
        },
        router: {
            baseURL: NINER_BASE_URL,
            fallbackBaseURL: NINER_FALLBACK_BASE_URL || null,
            chain: chain.map((entry) => entry.model),
            providerChain: chain,
            providerOnCooldown: now < ninerUnavailableUntil,
            providerUnavailableUntil: ninerUnavailableUntil,
            lastError: lastNinerError?.message || null,
            activeModel: activeInfo.model,
            activeProvider: activeInfo.provider,
        },
        fallback: {
            provider: 'groq',
            model: GROQ_FALLBACK_MODEL,
            available: isGroqFallbackAvailable(),
            supportsVision: isVisionSupported(GROQ_FALLBACK_MODEL),
        },
    };
}

module.exports = {
    // Nama model pelayan request selalu ditentukan oleh createModelBoundClient,
    // jadi nilai ini hanya placeholder untuk payload yang dibangun pemanggil.
    LLM_MODEL: getNinerModel(),
    getNinerModel,
    getNinerFallbackModel,
    getGroqModel,
    getCooldownConfig,
    NINER_FALLBACK_COOLDOWN_MS,
    GROQ_FALLBACK_MODEL,
    callLLMWithFallback,
    createModelBoundClient,
    getRouterModelChain,
    getRouterProviderChain,
    getLLMProviderStatus,
    getActiveChatModelInfo,
    isVisionSupported,
    isVideoSupported,
};
