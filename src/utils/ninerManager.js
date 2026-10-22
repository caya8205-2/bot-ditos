
const OpenAI = require('openai');

function readEnv(primaryKey, fallbackKey) {
    return process.env[primaryKey] || process.env[fallbackKey];
}

function normalizeBaseURL(url) {
    return (url || '').replace(/\/+$/, '');
}

const NINER_BASE_URL = normalizeBaseURL(
    readEnv('NINER_BASE_URL', '9ROUTER_BASE_URL')
);
const NINER_API_KEY = readEnv('NINER_API_KEY', '9ROUTER_API_KEY');

/**
 * Model aktif dibaca dari config.yaml lewat botConfig, dengan env sebagai
 * cadangan. Sengaja berupa fungsi, bukan konstanta, supaya model bisa diganti
 * saat bot berjalan tanpa restart.
 */
function getNinerModel() {
    try {
        const botConfig = require('./botConfig');
        const fromConfig = botConfig.getActiveModel();
        if (fromConfig) return fromConfig;
    } catch {
        // botConfig belum tersedia (misal saat test terisolasi).
    }
    return readEnv('NINER_MODEL', '9ROUTER_MODEL') || 'auto';
}

/**
 * Base URL dan API key provider aktif. Kalau config.yaml punya daftar provider,
 * nilai dari sana yang dipakai; kalau tidak, jatuh ke env lama.
 */
function getNinerProvider() {
    try {
        const botConfig = require('./botConfig');
        const provider = botConfig.getActiveProvider();
        if (provider?.base_url) {
            return {
                baseURL: normalizeBaseURL(provider.base_url),
                apiKey: provider.apiKey || NINER_API_KEY,
                name: provider.name,
            };
        }
    } catch {
        // abaikan, pakai env
    }
    return { baseURL: NINER_BASE_URL, apiKey: NINER_API_KEY, name: 'env-default' };
}

/**
 * Model cadangan di router. Diambil dari config.yaml (fallback_model.model),
 * dengan env NINER_FALLBACK_MODEL sebagai cadangan supaya konfigurasi lama
 * tetap jalan.
 */
function getNinerFallbackModel() {
    try {
        const botConfig = require('./botConfig');
        // Target "fallback" bisa diubah saat runtime lewat d!model.
        const target = botConfig.getTargetValue('fallback');
        if (target.model) return target.model;
    } catch {
        // abaikan
    }
    return readEnv('NINER_FALLBACK_MODEL', '9ROUTER_FALLBACK_MODEL') || '';
}

/**
 * Provider milik target fallback, diambil dari config.yaml.
 *
 * Model fallback bisa berasal dari provider yang berbeda dari chat (misal chat
 * di 9router-office sementara fallback di 9router-local). Tanpa ini, model
 * fallback dikirim ke base URL provider chat dan selalu gagal karena model itu
 * tidak ada di sana.
 */
function getNinerFallbackProvider() {
    try {
        const botConfig = require('./botConfig');
        const target = botConfig.getTargetValue('fallback');
        if (target.provider) {
            const provider = botConfig.getProviderByName(target.provider);
            if (provider?.base_url) {
                return {
                    baseURL: normalizeBaseURL(provider.base_url),
                    apiKey: provider.apiKey || NINER_API_KEY,
                    name: provider.name,
                };
            }
        }
    } catch {
        // abaikan, pakai env
    }
    return null;
}

// Provider fallback terpisah (base URL + API key sendiri). Dipakai kalau model
// cadangan di atas di-set untuk endpoint yang berbeda dari provider utama.
// Contoh: NINER_BASE_URL_2 / NINER_API_KEY_2.
const NINER_FALLBACK_BASE_URL = normalizeBaseURL(
    readEnv('NINER_FALLBACK_BASE_URL', '9ROUTER_FALLBACK_BASE_URL') ||
    readEnv('NINER_BASE_URL_2', '9ROUTER_BASE_URL_2')
);
const NINER_FALLBACK_API_KEY =
    readEnv('NINER_FALLBACK_API_KEY', '9ROUTER_FALLBACK_API_KEY') ||
    readEnv('NINER_API_KEY_2', '9ROUTER_API_KEY_2') ||
    NINER_API_KEY;

const NINER_TIMEOUT_MS = Number(
    readEnv('NINER_TIMEOUT_MS', '9ROUTER_TIMEOUT_MS')
) || 120000;

let ninerClient = null;
let ninerClientBaseURL = null;
let ninerFallbackClient = null;

function isNinerAvailable() {
    return Boolean(getNinerProvider().baseURL);
}

/**
 * Base URL dan API key untuk model fallback.
 *
 * Urutan prioritas: provider yang dipilih untuk target fallback di config.yaml,
 * lalu env khusus fallback, lalu provider utama. Provider target menang karena
 * itulah yang dipilih user lewat d!model, dan model yang dipilih belum tentu
 * ada di provider chat.
 */
function resolveFallbackProvider() {
    const fromTarget = getNinerFallbackProvider();
    if (fromTarget?.baseURL) {
        return { ...fromTarget, isDedicated: true, source: 'target' };
    }

    if (NINER_FALLBACK_BASE_URL) {
        return {
            baseURL: NINER_FALLBACK_BASE_URL,
            apiKey: NINER_FALLBACK_API_KEY,
            name: 'env-fallback',
            isDedicated: true,
            source: 'env',
        };
    }

    const primary = getNinerProvider();
    return {
        baseURL: primary.baseURL,
        apiKey: primary.apiKey,
        name: primary.name,
        isDedicated: false,
        source: 'primary',
    };
}

/**
 * Provider fallback punya base URL sendiri dan berbeda dari provider utama.
 */
function isFallbackProviderDistinct() {
    const fallback = resolveFallbackProvider();
    if (!fallback.baseURL) return false;
    return fallback.baseURL !== getNinerProvider().baseURL;
}

function isFallbackProviderAvailable() {
    if (!getNinerFallbackModel()) return false;
    return Boolean(resolveFallbackProvider().baseURL);
}

function buildClient(apiKey, baseURL) {
    return new OpenAI({
        apiKey: apiKey || 'niner',
        baseURL,
        timeout: NINER_TIMEOUT_MS,
        maxRetries: 0,
    });
}

function getNinerClient() {
    const provider = getNinerProvider();
    if (!provider.baseURL) {
        throw new Error('Niner fallback tidak tersedia karena base URL belum dikonfigurasi.');
    }

    // Client di-cache per base URL, supaya ganti provider saat runtime
    // langsung memakai client baru tanpa restart.
    if (!ninerClient || ninerClientBaseURL !== provider.baseURL) {
        ninerClient = buildClient(provider.apiKey, provider.baseURL);
        ninerClientBaseURL = provider.baseURL;
    }

    return ninerClient;
}

/**
 * Client untuk model fallback, memakai provider target fallback.
 *
 * Di-cache per base URL + key, jadi mengganti provider fallback saat runtime
 * langsung memakai client baru.
 */
let ninerFallbackClientKey = null;

function getNinerFallbackClient() {
    if (!isFallbackProviderAvailable()) {
        throw new Error(
            'Provider fallback belum dikonfigurasi. Set provider untuk target ' +
            '`fallback` lewat d!model, atau isi NINER_FALLBACK_BASE_URL.'
        );
    }

    const fallback = resolveFallbackProvider();
    const cacheKey = `${fallback.baseURL}|${fallback.apiKey || ''}`;

    if (!ninerFallbackClient || ninerFallbackClientKey !== cacheKey) {
        ninerFallbackClient = buildClient(fallback.apiKey, fallback.baseURL);
        ninerFallbackClientKey = cacheKey;
    }

    return ninerFallbackClient;
}

async function callNiner(requestFn) {
    try {
        return await requestFn(getNinerClient());
    } catch (error) {
        const reason = error?.error?.message || error?.message || 'Unknown error';
        throw new Error(`Niner fallback gagal di ${getNinerProvider().baseURL}: ${reason}`, {
            cause: error,
        });
    }
}

async function callNinerFallbackProvider(requestFn) {
    try {
        return await requestFn(getNinerFallbackClient());
    } catch (error) {
        const reason = error?.error?.message || error?.message || 'Unknown error';
        const fallback = resolveFallbackProvider();
        throw new Error(`Provider fallback gagal di ${fallback.baseURL}: ${reason}`, {
            cause: error,
        });
    }
}

module.exports = {
    NINER_BASE_URL,
    NINER_API_KEY,
    getNinerModel,
    getNinerProvider,
    getNinerFallbackModel,
    getNinerFallbackProvider,
    resolveFallbackProvider,
    NINER_FALLBACK_BASE_URL,
    NINER_FALLBACK_API_KEY,
    NINER_TIMEOUT_MS,
    isNinerAvailable,
    isFallbackProviderDistinct,
    isFallbackProviderAvailable,
    getNinerClient,
    getNinerFallbackClient,
    callNiner,
    callNinerFallbackProvider,
};
