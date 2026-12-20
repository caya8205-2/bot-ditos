'use strict';

// test.js dijalankan langsung dengan `node test.js`, bukan lewat bot, jadi
// .env tidak ikut dimuat. Tanpa ini semua pengecekan yang bergantung pada env
// (Groq, router, ZenMux) akan salah menyimpulkan key belum dikonfigurasi.
require('dotenv').config({ quiet: true });

const assert = require('assert');
const r = require('./src/utils/youtubeResolver');
const s = require('./src/utils/spotifyResolver');

async function testAll() {
    console.log('[TEST] Checking searchTracks (YouTube)...');
    const searchRes = await r.searchTracks('King Gnu SPECIALZ', 2);
    assert(Array.isArray(searchRes), 'Search result should be an array');
    assert(searchRes.length > 0, 'Search should return at least 1 track');
    assert(searchRes[0].id && searchRes[0].title, 'Track must have id and title');
    console.log(' -> PASS: searchTracks returned', searchRes.length, 'tracks');

    console.log('[TEST] Checking getYoutubeTrack...');
    const track = await r.getYoutubeTrack('fhzKLBZJC3w');
    assert(track.id === 'fhzKLBZJC3w', 'Track ID mismatch');
    assert(track.title.length > 0, 'Track title must not be empty');
    console.log(' -> PASS: getYoutubeTrack resolved', track.title);

    console.log('[TEST] Checking resolveAudioUrl...');
    const audio = await r.resolveAudioUrl('fhzKLBZJC3w');
    assert(typeof audio.url === 'string' && audio.url.startsWith('http'), 'Audio URL must be valid HTTP(S) URL');
    assert(audio.format === 'm4a' || audio.format === 'webm' || audio.format === 'audio', 'Audio format must be recognized');
    console.log(' -> PASS: resolveAudioUrl resolved audio format:', audio.format);

    console.log('[TEST] Checking getYoutubePlaylistTracks...');
    const pl = await r.getYoutubePlaylistTracks('PLcwSN1dMiPp7-zS0pz_uiRreJopx9EHpY', 2);
    assert(Array.isArray(pl.tracks), 'Playlist tracks must be an array');
    assert(pl.tracks.length > 0, 'Playlist must contain tracks');
    console.log(' -> PASS: getYoutubePlaylistTracks returned playlist:', pl.name, 'with', pl.tracks.length, 'tracks');

    console.log('\n[TEST] Checking SpotifyResolver URL matching & parsing...');
    assert(s.isSpotifyUrl('https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=123'), 'Must detect Spotify track URL');
    assert(s.isSpotifyUrl('spotify:playlist:37i9dQZF1DXcBWIGoYBM5M'), 'Must detect Spotify playlist URI');
    const parsedTrack = s.parseSpotifyUrl('https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=123');
    assert(parsedTrack && parsedTrack.type === 'track' && parsedTrack.id === '4cOdK2wGLETKBW3PvgPWqT', 'Track URL parsing failed');
    console.log(' -> PASS: isSpotifyUrl & parseSpotifyUrl validated');

    console.log('[TEST] Checking spotstream authentication status...');
    const ready = await s.isSpotstreamReady();
    assert(ready === true, 'spotstream must be authenticated and ready');
    console.log(' -> PASS: spotstream authenticated: true');

    console.log('[TEST] Checking spotstream getTrackInfo...');
    const spotInfo = await s.getTrackInfo('4cOdK2wGLETKBW3PvgPWqT');
    assert(spotInfo.title && spotInfo.artists && spotInfo.artists.length > 0, 'Track info must have title and artists');
    console.log(' -> PASS: getTrackInfo resolved:', spotInfo.title, 'by', spotInfo.artists.join(', '));

    console.log('\n[TEST] Checking extractReactionAndCleanReply...');
    const { extractReactionAndCleanReply } = require('./src/utils/helpers');
    const parsedReact = extractReactionAndCleanReply('[react: <:bwakakak2:1299912831826788385>] wkwk kocak');
    assert.strictEqual(parsedReact.reaction, '1299912831826788385', 'Must extract emoji ID');
    assert.strictEqual(parsedReact.cleanText, 'wkwk kocak', 'Must strip reaction tag from reply text');
    console.log(' -> PASS: extractReactionAndCleanReply parsed and stripped correctly');

    console.log('\n[TEST] Checking messageContext (tone, image detection, history meta)...');
    const mc = require('./src/utils/messageContext');
    const seriousCase = mc.detectConversationTone(['kakek baru meninggal tadi pagi', 'sedih banget']);
    assert.strictEqual(seriousCase.tone, 'serious', 'Must detect serious conversation tone');
    const humorCase = mc.detectConversationTone(['wkwkwk anjir receh banget', '🗿']);
    assert.strictEqual(humorCase.tone, 'humor', 'Must detect humor conversation tone');
    assert.strictEqual(mc.isImageAttachment({ contentType: 'image/jpeg' }), true, 'PNG/JPEG must be recognized as image');
    assert.strictEqual(mc.isImageAttachment({ name: 'foto.PNG' }), true, 'Fallback by extension must work');
    assert.strictEqual(mc.isImageAttachment({ name: 'video.mp4' }), false, 'Non-image must be rejected');

    const meta = mc.buildHistoryMeta({
        attachments: new Map([['1', { url: 'https://cdn.discord/a.jpg', contentType: 'image/jpeg' }]]),
        reference: { messageId: '123' },
    }, { author: { username: 'udin' }, content: 'pesan asal' });
    assert.strictEqual(meta.imageUrls?.[0], 'https://cdn.discord/a.jpg', 'Image URLs must be stored in history meta');
    assert.strictEqual(meta.replyTo?.username, 'udin', 'Referenced author must be stored in history meta');
    console.log(' -> PASS: messageContext helpers passed unit checks');

    console.log('\n[TEST] Checking router model chain fallback (NINER_FALLBACK_MODEL)...');
    const llm = require('./src/utils/llmManager');
    const chain = llm.getRouterModelChain();
    assert(chain.length >= 1, 'Router chain must contain at least the primary model');
    assert.strictEqual(chain[0], llm.getNinerModel(), 'Chain must start with the primary model');
    if (llm.getNinerFallbackModel()) {
        assert.strictEqual(chain[1], llm.getNinerFallbackModel(), 'Chain must include the router fallback model second');
    }

    {
        const calls = [];
        const okResult = (text) => ({ choices: [{ message: { content: text } }] });
        const fail500 = () => { const err = new Error('upstream 500'); err.status = 500; return err; };

        const routerPartial = async (fn) => fn({
            chat: { completions: { create: async (opts) => {
                calls.push(opts.model);
                if (opts.model === llm.getNinerModel()) throw fail500();
                return okResult('fallback-router-answer');
            } } },
        });
        const groqSpy = async () => { calls.push('GROQ'); return okResult('groq-answer'); };

        // Model fallback router bisa berada di provider berbeda (base URL
        // sendiri), jadi caller-nya pun terpisah. Keduanya harus di-inject
        // supaya test tidak menembak jaringan sungguhan.
        const fallbackProviderSpy = async (fn) => fn({
            chat: { completions: { create: async (opts) => {
                calls.push(opts.model);
                if (opts.model === llm.getNinerModel()) throw fail500();
                return okResult('fallback-router-answer');
            } } },
        });

        const result = await llm.callLLMWithFallback(
            async (client) => client.chat.completions.create({ model: 'x', messages: [] }),
            {
                ninerCaller: routerPartial,
                ninerFallbackCaller: fallbackProviderSpy,
                groqCaller: groqSpy,
            }
        );
        assert.strictEqual(result.choices[0].message.content, 'fallback-router-answer', 'Router fallback model must serve the request');
        assert(!calls.includes('GROQ'), 'Groq must not be called when a router fallback model succeeds');
        console.log(' -> PASS: router fallback model used before Groq');
    }

    console.log('\n[TEST] Checking non-vision model message sanitization (array to string flattening)...');
    {
        let capturedMessages = null;
        const fakeGroq = {
            chat: {
                completions: {
                    create: async (opts) => {
                        capturedMessages = opts.messages;
                        return { choices: [{ message: { content: 'ok' } }] };
                    },
                },
            },
        };
        const groqBoundClient = llm.createModelBoundClient(fakeGroq, llm.GROQ_FALLBACK_MODEL);
        await groqBoundClient.chat.completions.create({
            messages: [
                { role: 'system', content: 'system prompt' },
                {
                    role: 'user',
                    content: [
                        { type: 'text', text: 'teks pertanyaan user' },
                        { type: 'image_url', image_url: { url: 'https://cdn.discord/test.png' } },
                    ],
                },
            ],
        });
        assert.ok(capturedMessages, 'create harus dipanggil');
        assert.strictEqual(
            typeof capturedMessages[1].content,
            'string',
            'Model non-vision (Groq) tidak boleh menerima content berbentuk array'
        );
        assert.strictEqual(
            capturedMessages[1].content,
            'teks pertanyaan user',
            'Teks harus diekstrak dan dipertahankan saat content di-flatten'
        );
        console.log(' -> PASS: non-vision client automatically flattens multipart content to string');
    }

    console.log('\n[TEST] Checking fallback provider routing (per-target provider)...');
    {
        const nm = require('./src/utils/ninerManager');
        const bc = require('./src/utils/botConfig');
        const providerChain = llm.getRouterProviderChain();
        assert(providerChain.length >= 1, 'Provider chain must not be empty');
        assert.strictEqual(providerChain[0].provider, 'niner-primary', 'First entry must use the primary provider');
        assert(providerChain[0].baseURL, 'Entry pertama harus punya base URL');

        // Base URL tiap entri harus milik provider model itu sendiri. Model
        // fallback bisa berada di provider berbeda dari chat, dan dulu entri
        // fallback selalu memakai base URL provider chat sehingga modelnya tidak
        // pernah ditemukan.
        const fallbackModel = bc.getTargetValue('fallback').model;
        if (fallbackModel && fallbackModel !== providerChain[0].model) {
            const fallbackEntry = providerChain.find((e) => e.model === fallbackModel);
            assert(fallbackEntry, 'Entri fallback harus ada di chain');

            const fallbackProviderName = bc.getTargetValue('fallback').provider;
            const fallbackProvider = bc.getProviderByName(fallbackProviderName);
            if (fallbackProvider) {
                const expected = fallbackProvider.base_url.replace(/\/+$/, '');
                assert.strictEqual(
                    fallbackEntry.baseURL,
                    expected,
                    `Fallback harus memakai provider target fallback (${fallbackProviderName})`
                );
            }

            // Skenario bug: chat dipindah ke provider lain, fallback tidak boleh
            // ikut terbawa ke provider chat.
            const chatValue = bc.getTargetValue('chat');
            const otherProvider = bc.getProviders()
                .find((p) => p.name !== chatValue.provider && p.name !== fallbackProviderName);
            if (otherProvider) {
                bc.setTargetModel('chat', chatValue.model, otherProvider.name, false);
                const shifted = llm.getRouterProviderChain()
                    .find((e) => e.model === fallbackModel);
                assert.notStrictEqual(
                    shifted.baseURL,
                    otherProvider.base_url.replace(/\/+$/, ''),
                    'Fallback tidak boleh ikut pindah ke provider chat'
                );
                if (fallbackProvider) {
                    assert.strictEqual(
                        shifted.baseURL,
                        fallbackProvider.base_url.replace(/\/+$/, ''),
                        'Fallback harus tetap di provider target fallback'
                    );
                }
                bc.setTargetModel('chat', chatValue.model, chatValue.provider, false);
            }
        }

        const hasDedicatedProvider = nm.isFallbackProviderAvailable();

        if (hasDedicatedProvider) {
            const fallbackEntry = providerChain.find((e) => e.isFallbackProvider);
            assert(fallbackEntry, 'Fallback provider entry must exist when configured');
            assert(fallbackEntry.baseURL, 'Fallback entry harus punya base URL');

            // Base URL-nya berasal dari provider target fallback (config.yaml)
            // atau env khusus fallback, bukan dari konstanta yang mungkin kosong.
            const resolved = nm.resolveFallbackProvider();
            assert.strictEqual(fallbackEntry.baseURL, resolved.baseURL,
                'Fallback entry harus memakai base URL hasil resolusi provider');
        } else if (providerChain.length > 1) {
            // Tanpa provider khusus, model fallback memakai provider utama.
            const fallbackEntry = providerChain[1];
            assert.strictEqual(
                fallbackEntry.baseURL,
                providerChain[0].baseURL,
                'Fallback tanpa provider khusus harus memakai base URL utama'
            );
        }

        // Request harus diarahkan ke caller provider yang benar, bukan satu caller.
        // Diuji hanya kalau provider terpisah memang ada, karena tanpa itu
        // kedua entry memakai caller yang sama.
        if (hasDedicatedProvider) {
            const trace = [];
            const okResult = (text) => ({ choices: [{ message: { content: text } }] });
            const fail500 = () => { const err = new Error('upstream 500'); err.status = 500; return err; };

            const primaryCaller = async (fn) => {
                trace.push('primary-caller');
                return fn({ chat: { completions: { create: async () => { throw fail500(); } } } });
            };
            const fallbackCaller = async (fn) => {
                trace.push('fallback-caller');
                return fn({ chat: { completions: { create: async () => okResult('fallback-provider-answer') } } });
            };
            const groqSpy = async () => { trace.push('GROQ'); return okResult('groq-answer'); };

            const res = await llm.callLLMWithFallback(
                async (client) => client.chat.completions.create({ model: 'x', messages: [] }),
                { ninerCaller: primaryCaller, ninerFallbackCaller: fallbackCaller, groqCaller: groqSpy }
            );
            assert.strictEqual(res.choices[0].message.content, 'fallback-provider-answer', 'Fallback provider must serve the request');
            assert(trace.includes('fallback-caller'), 'Fallback provider caller must be invoked');
            assert(!trace.includes('GROQ'), 'Groq must not be called while fallback provider works');
            console.log(' -> PASS: fallback provider used with its own caller and base URL');
        } else {
            console.log(' -> PASS: base URL fallback model mengikuti provider utama');
        }
    }

    console.log('\n[TEST] Checking chat command reply context helper...');
    {
        // chat.js memakai resolveReferencedMessage yang sama dengan auto-chat.
        const mc = require('./src/utils/messageContext');
        const repliedMsg = {
            author: { username: 'rendi' },
            content: 'joke lama yang lucu',
            attachments: new Map([['a1', { url: 'https://cdn.discord/x.jpg', contentType: 'image/png' }]]),
        };
        const cmdMsg = { reference: { messageId: '999', message: repliedMsg } };

        const ref = await mc.resolveReferencedMessage(cmdMsg);
        assert.strictEqual(ref.author.username, 'rendi', 'Reply author must resolve');
        assert.strictEqual(ref.content, 'joke lama yang lucu', 'Reply content must resolve');
        assert.strictEqual(mc.getImageAttachments(ref).length, 1, 'Reply image must be detected');
        console.log(' -> PASS: chat reply context resolves with image');
    }

    console.log('\n[TEST] Checking video capability detection...');
    {
        const { isVideoSupported, isVisionSupported } = require('./src/utils/visionHelper');
        const bc = require('./src/utils/botConfig');
        const cat = require('./src/utils/modelCatalog');

        // Deteksi bergantung pada provider aktif: model yang sama bisa
        // video-capable di ZenMux tapi tidak lewat 9router, karena 9router
        // membuang lampiran video. Jadi hasilnya diuji sesuai konfigurasi.
        const blocked = cat.getNoPassthroughBaseURLs();
        const activeBlocked = blocked.has(bc.getActiveProvider().base_url);

        if (activeBlocked) {
            assert.strictEqual(isVideoSupported('gemini-2.5-flash'), false,
                'lewat gateway yang membuang video, Gemini pun tidak dianggap video-capable');
            assert.strictEqual(isVideoSupported('z-ai/glm-4.6v-flash-free'), false,
                'model 9router tidak boleh dianggap video-capable');
        } else {
            assert.strictEqual(isVideoSupported('gemini-2.5-flash'), true,
                'Gemini 2.5 harus video-capable di provider yang meneruskan video');
            assert.strictEqual(isVideoSupported('z-ai/glm-4.6v-flash-free'), true,
                'GLM 4.6V harus video-capable');
        }

        assert.strictEqual(isVideoSupported('gpt-4o'), false, 'GPT-4o vision tapi bukan video');
        assert.strictEqual(isVideoSupported('deepseek-chat'), false, 'DeepSeek bukan video');
        assert.strictEqual(isVisionSupported('z-ai/glm-4.6v-flash-free'), true, 'GLM 4.6V harus vision');
        console.log(' -> PASS: video/vision detection benar');

        const mc = require('./src/utils/messageContext');
        assert.strictEqual(mc.isVideoAttachment({ contentType: 'video/mp4' }), true);
        assert.strictEqual(mc.isVideoAttachment({ name: 'clip.MOV' }), true);
        assert.strictEqual(mc.isVideoAttachment({ contentType: 'image/png' }), false);
        console.log(' -> PASS: deteksi attachment video benar');
    }

    console.log('\n[TEST] Checking vision detection is async-safe when catalog cache is cold...');
    {
        // Bug: deteksi vision di jalur gambar memakai versi sinkron yang hanya
        // membaca cache katalog. Kalau provider baru hidup setelah bot start
        // (cache dingin), model vision seperti deepseek v4.1 jatuh ke pola nama
        // yang mem-blacklist "deepseek", sehingga gambarnya terbuang ke vision
        // manager. Versi async harus memuat katalog sendiri.
        const cat = require('./src/utils/modelCatalog');
        const bc = require('./src/utils/botConfig');

        const visionModel = 'cmc/deepseek/deepseek-v4.1-flash';
        const provider = bc.getActiveProvider();

        // Pola nama inilah jebakannya: "deepseek" tanpa "vl" sengaja dianggap
        // bukan vision. Deteksi tidak boleh bergantung pada pola ini ketika
        // katalog sebenarnya menyediakan jawabannya.
        assert.strictEqual(
            cat.isVisionSupportedFallback(visionModel),
            false,
            'pola nama memang menganggap deepseek bukan vision (sumber bug)'
        );

        if (provider && /:20128\b/.test(provider.base_url)) {
            assert.strictEqual(
                await cat.isVisionSupportedAsync(visionModel),
                true,
                'deteksi async harus memuat katalog dan menemukan model vision'
            );
            assert.strictEqual(
                cat.isVisionSupportedSync(visionModel),
                true,
                'cache katalog harus terisi setelah deteksi async'
            );
            console.log(' -> PASS: model vision tidak lagi salah dideteksi lewat pola nama');
        } else {
            console.log(' -> SKIP: provider aktif bukan 9router');
        }

        // Router harus meneruskan hasil deteksi async lewat boundInfo, supaya
        // pemanggil tidak perlu mengulang cek sinkron yang bisa keliru.
        const llm = require('./src/utils/llmManager');
        const active = llm.getActiveChatModelInfo();
        let seen = null;
        await llm.callLLMWithFallback(async (client, boundInfo) => {
            seen = boundInfo;
            return { choices: [{ message: { content: 'ok' } }] };
        }, {
            ninerCaller: async (fn) => fn({
                chat: { completions: { create: async () => ({ choices: [{ message: { content: 'ok' } }] }) } },
            }),
        });
        assert.strictEqual(seen.model, active.model, 'boundInfo.model harus model yang melayani');
        assert.strictEqual(
            seen.supportsVision,
            await cat.isVisionSupportedAsync(active.model),
            'boundInfo.supportsVision harus hasil deteksi async'
        );
        console.log(' -> PASS: router meneruskan kapabilitas vision hasil async');
    }

    console.log('\n[TEST] Checking bound client keeps image parts for vision models...');
    {
        const llm = require('./src/utils/llmManager');
        const imagePart = { type: 'image_url', image_url: { url: 'data:image/jpeg;base64,AAA' } };

        const run = async (options) => {
            let captured = null;
            const fake = {
                chat: { completions: { create: async (opts) => { captured = opts; return { choices: [{ message: { content: 'ok' } }] }; } } },
            };
            const bound = options === undefined
                ? llm.createModelBoundClient(fake, 'openai/gpt-oss-120b')
                : llm.createModelBoundClient(fake, 'openai/gpt-oss-120b', undefined, options);
            await bound.chat.completions.create({
                messages: [{ role: 'user', content: [{ type: 'text', text: 'halo' }, imagePart] }],
            });
            return captured.messages[0].content;
        };

        const visionContent = await run({ supportsVision: true });
        assert.ok(Array.isArray(visionContent), 'model vision harus menerima image part utuh');
        assert.strictEqual(visionContent.filter((p) => p.type === 'image_url').length, 1,
            'image_url tidak boleh dibuang untuk model vision');

        const textContent = await run({ supportsVision: false });
        assert.strictEqual(typeof textContent, 'string', 'model non-vision harus diratakan jadi string');

        const defaultContent = await run(undefined);
        assert.strictEqual(typeof defaultContent, 'string',
            'tanpa override, model non-vision tetap diratakan seperti sebelumnya');
        console.log(' -> PASS: image part dipertahankan hanya untuk model vision');
    }

    console.log('\n[TEST] Checking video compression settings...');
    {
        const vv = require('./src/utils/videoVisionManager');
        const cfg = vv.getVideoConfig();
        // Clip Discord ~50MB harus bisa diunduh, dan hasil kompresi di bawah target.
        assert(cfg.downloadMaxBytes >= 50 * 1024 * 1024,
            'Batas unduh harus mengakomodasi clip Discord ~50MB');
        assert(cfg.targetBytes <= 12 * 1024 * 1024,
            'Target kompresi harus cukup kecil untuk base64');
        assert(cfg.maxHeight >= 360,
            'Resolusi hasil minimal 360p supaya teks masih terbaca');
        assert(cfg.baseURL, 'Provider video harus ter-resolve dari config.yaml');
        assert.strictEqual(typeof cfg.targetBytes, 'number', 'Nilai config harus angka, bukan string');
        console.log(' -> PASS: konfigurasi video masuk akal');
    }

    console.log('\n[TEST] Checking video format and fallback behaviour...');
    {
        const vv = require('./src/utils/videoVisionManager');
        const mc = require('./src/utils/messageContext');

        // `video_url` adalah format yang diterima mayoritas model video-capable.
        // Tipe `file` hanya diterima sebagian model; sebagian lain menolaknya
        // dengan "type类型错误" atau "Supported values are
        // text,image_url,video_url and video".
        const direct = mc.renderVideoParts([{
            mode: 'direct', dataUrl: 'data:video/mp4;base64,AAA', label: 'Video', filename: 'a.mp4',
        }]);
        assert(direct.some((p) => p.type === 'video_url'), 'Video direct harus jadi part video_url');
        assert(!direct.some((p) => p.type === 'file'), 'Part file tidak boleh jadi format utama');

        // Estimasi token untuk kedua format harus wajar, bukan dari panjang base64.
        const pb2 = require('./src/utils/promptBuilder');
        for (const part of [
            { type: 'video_url', video_url: { url: 'data:video/mp4;base64,' + 'A'.repeat(1000000) } },
            { type: 'file', file: { filename: 'a.mp4', file_data: 'data:video/mp4;base64,' + 'A'.repeat(1000000) } },
        ]) {
            const t = pb2.estimateTokens([part]);
            assert(t < 5000, `Token ${part.type} tidak boleh meledak (dapat ${t})`);
        }

        // Model yang tidak menerima video harus ditandai supaya tidak diulang.
        assert.strictEqual(vv.isModelMarkedVideoUnsupported('uji-model'), false);
        vv.markModelVideoUnsupported('uji-model');
        assert.strictEqual(vv.isModelMarkedVideoUnsupported('uji-model'), true);
        console.log(' -> PASS: format video dan penanda model benar');
    }

    console.log('\n[TEST] Checking vision manager generik...');
    {
        const vm = require('./src/utils/visionManager');
        // Modul tidak boleh lagi terikat Gemini.
        assert(typeof vm.describeImage === 'function', 'describeImage harus ada');
        assert(typeof vm.extractTextFromImage === 'function', 'extractTextFromImage harus ada');
        assert(typeof vm.getVisionCandidates === 'function', 'getVisionCandidates harus ada');

        // geminiManager hanya wrapper kompatibilitas, bukan SDK Gemini.
        const gm = require('./src/utils/geminiManager');
        assert(typeof gm.analyzeImageWithGemini === 'function', 'Wrapper lama harus tetap ada');
        assert.strictEqual(gm.describeImage, vm.describeImage, 'Wrapper harus meneruskan ke visionManager');
        console.log(' -> PASS: vision manager generik dan wrapper kompatibilitas benar');
    }

    console.log('\n[TEST] Checking config.yaml runtime model switching...');
    {
        const botConfig = require('./src/utils/botConfig');
        const llm = require('./src/utils/llmManager');

        // Provider dari config.yaml harus terbaca lengkap.
        const providers = botConfig.getProviders();
        assert(Array.isArray(providers), 'providers harus array');
        assert(providers.length > 0, 'config.yaml harus punya minimal satu provider');
        providers.forEach((p) => {
            assert(p.name && p.base_url, 'Setiap provider butuh name dan base_url');
        });
        console.log(` -> PASS: ${providers.length} provider terbaca dari config.yaml`);

        // Ganti model saat runtime harus langsung terlihat di llmManager.
        const original = botConfig.getActiveModel();
        const probeModel = 'uji/runtime-switch';
        botConfig.setActiveModel(probeModel, null, false);
        assert.strictEqual(botConfig.getActiveModel(), probeModel, 'Model aktif harus berubah');
        assert.strictEqual(
            llm.getActiveChatModelInfo().model,
            probeModel,
            'llmManager harus memakai model baru tanpa restart'
        );

        // Kembalikan ke semula supaya test tidak mengubah perilaku bot.
        botConfig.setActiveModel(original, null, false);
        assert.strictEqual(botConfig.getActiveModel(), original, 'Model harus bisa dikembalikan');
        console.log(' -> PASS: ganti model runtime tanpa restart');
    }

    console.log('\n[TEST] Checking vision and video config from config.yaml...');
    {
        const bc = require('./src/utils/botConfig');
        const vm = require('./src/utils/visionManager');
        const vv = require('./src/utils/videoVisionManager');

        const cfg = bc.getConfig();
        assert(cfg.vision, 'config.yaml harus punya bagian vision');
        assert(cfg.vision_video, 'config.yaml harus punya bagian vision_video');

        const vc = vm.getVisionConfig();
        assert(vc.baseURL, 'vision baseURL harus ter-resolve dari provider');
        assert(vc.apiKey, 'vision apiKey harus ter-resolve dari key_env');
        assert.strictEqual(typeof vc.timeoutMs, 'number', 'timeoutMs harus angka');
        assert.strictEqual(typeof vc.maxAttempts, 'number', 'maxAttempts harus angka');

        const vid = vv.getVideoConfig();
        assert(vid.baseURL, 'video baseURL harus ter-resolve');
        assert(vid.model, 'video model harus terisi');
        assert.strictEqual(typeof vid.targetBytes, 'number', 'targetBytes harus angka');

        // Semua provider di config harus punya key yang benar-benar ada di .env.
        for (const p of bc.getProviders()) {
            assert(bc.resolveProviderKey(p),
                `Provider "${p.name}" tidak menemukan key di env (key_env: ${p.key_env})`);
        }
        console.log(' -> PASS: konfigurasi vision, video, dan semua provider valid');
    }

    console.log('\n[TEST] Checking multi-target model selector...');
    {
        const bc = require('./src/utils/botConfig');
        const cmd = require('./src/commands/admin/model');

        const targets = bc.getModelTargets();
        assert.strictEqual(targets.length, 4, 'Harus ada 4 target model');
        ['chat', 'vision', 'vision_video', 'fallback'].forEach((k) =>
            assert(bc.getModelTarget(k), `Target ${k} harus terdaftar`));

        // Selector harus punya batas waktu supaya tidak menggantung.
        assert.strictEqual(typeof cmd.SESSION_TTL_MS, 'number', 'TTL sesi harus angka');
        assert(cmd.SESSION_TTL_MS > 0 && cmd.SESSION_TTL_MS <= 15 * 60 * 1000,
            'TTL sesi harus wajar (<= 15 menit)');

        // Ganti satu target tidak boleh mengubah target lain.
        const before = {};
        targets.forEach((t) => { before[t.key] = bc.getTargetValue(t.key).model; });

        const probe = 'uji/target-vision';
        bc.setTargetModel('vision', probe, null, false);
        assert.strictEqual(bc.getTargetValue('vision').model, probe, 'Target vision harus berubah');
        assert.strictEqual(bc.getTargetValue('chat').model, before.chat, 'Chat tidak boleh ikut berubah');
        assert.strictEqual(bc.getTargetValue('fallback').model, before.fallback,
            'Fallback tidak boleh ikut berubah');

        // Vision manager harus membaca nilai target, bukan konstanta.
        const vm = require('./src/utils/visionManager');
        assert.strictEqual(vm.getVisionConfig().model, probe,
            'visionManager harus memakai model dari target');

        // Kembalikan: kalau sebelumnya kosong, hapus override-nya.
        if (before.vision) {
            bc.setTargetModel('vision', before.vision, null, false);
        } else {
            bc.clearTargetOverride('vision');
        }
        assert.strictEqual(bc.getTargetValue('vision').model, before.vision,
            'Target vision harus kembali seperti semula');
        console.log(' -> PASS: selector 4 target, TTL, dan isolasi target benar');

        // Alur selector harus tiga langkah: target -> provider -> model.
        // Melewati langkah provider membuat daftar model tidak sesuai, karena
        // tiap provider punya katalog sendiri.
        const fsMod = require('fs');
        const srcModel = fsMod.readFileSync('src/commands/admin/model.js', 'utf8');

        assert(/async function showProviders/.test(srcModel),
            'harus ada langkah pemilihan provider');
        assert(/model_provider:/.test(srcModel),
            'select menu provider harus ada');
        assert(/kind === 'model_provider'/.test(srcModel),
            'handler model_provider harus ada');

        // Target tidak boleh langsung menuju daftar model.
        const targetHandler = srcModel.split("kind === 'model_target'")[1]?.split("kind === 'model_provider'")[0] || '';
        assert(/showProviders/.test(targetHandler),
            'pilih target harus membuka pemilihan provider dulu');
        assert(!/showModels/.test(targetHandler),
            'pilih target tidak boleh langsung ke daftar model');

        // Ada jalan kembali ke provider dari daftar model.
        assert(/model_providerback/.test(srcModel),
            'harus bisa kembali ke pemilihan provider');

        // Discord menolak pesan dengan lebih dari 5 komponen per baris, dan
        // error itu baru muncul saat dikirim ke Discord, bukan saat dibangun.
        // Jadi batasnya diuji langsung pada komponen yang dihasilkan.
        const navRows = cmd.internals.buildNavRows('uji', 1, 5)
            .map((r) => (r.toJSON ? r.toJSON() : r));
        assert(navRows.length <= 5, `ActionRow maksimal 5, dapat ${navRows.length}`);
        for (const row of navRows) {
            const count = row.components?.length ?? 0;
            assert(count >= 1 && count <= 5,
                `tiap ActionRow harus berisi 1-5 komponen, dapat ${count}`);
        }

        const allIds = navRows.flatMap((r) => (r.components || []).map((c) => c.custom_id));
        for (const needed of ['model_page', 'model_providerback', 'model_back', 'model_save', 'model_cancel']) {
            assert(allIds.some((id) => id.startsWith(needed)),
                `tombol ${needed} harus ada di layar model`);
        }

        // Pencarian model: katalog besar harus bisa dicari, bukan hanya di-next.
        const searchRows = cmd.internals.buildNavRows('uji', 0, 9, { hasQuery: true })
            .map((r) => (r.toJSON ? r.toJSON() : r));
        for (const row of searchRows) {
            const count = row.components?.length ?? 0;
            assert(count >= 1 && count <= 5,
                `ActionRow dengan pencarian harus 1-5 komponen, dapat ${count}`);
        }
        const searchIds = searchRows.flatMap((r) => (r.components || []).map((c) => c.custom_id));
        assert(searchIds.some((id) => id.startsWith('model_search:')),
            'tombol cari harus ada di layar model');
        assert(searchIds.some((id) => id.startsWith('model_searchclear:')),
            'tombol hapus filter harus muncul saat filter aktif');

        const sample = [
            { id: 'anthropic/claude-fable-5', vision: true },
            { id: 'z-ai/glm-5.3-flash', vision: false },
            { id: 'google/gemini-3-flash', vision: true },
        ];
        assert.strictEqual(cmd.internals.filterModels(sample, '').length, 3, 'tanpa filter semua tampil');
        assert.strictEqual(cmd.internals.filterModels(sample, 'GLM')[0].id, 'z-ai/glm-5.3-flash',
            'pencarian tidak peka huruf besar/kecil');
        assert.strictEqual(cmd.internals.filterModels(sample, 'gemini flash')[0].id, 'google/gemini-3-flash',
            'beberapa kata harus cocok semua');
        assert.strictEqual(cmd.internals.filterModels(sample, 'tidakada').length, 0,
            'kata kunci tanpa hasil mengembalikan daftar kosong');

        const filteredEmbed = cmd.internals.buildModelEmbed({
            target: bc.getModelTargets()[0],
            providerName: 'zenmux',
            models: sample.slice(0, 1),
            page: 0,
            activeModel: null,
            total: 3,
            query: 'glm',
            allCount: 3,
        }).toJSON();
        assert(/Filter/.test(filteredEmbed.description || ''),
            'embed harus menampilkan filter yang sedang aktif');

        // Dropdown provider tidak boleh punya option ter-default. Option yang
        // di-default tampil seolah sudah dipilih, dan memilih ulang nilai yang
        // sama tidak memicu interaksi sehingga langkah ke model tidak jalan.
        const providers = bc.getProviders();
        const providerRow = cmd.internals.buildProviderSelect('uji', providers, providers[1].name)
            .toJSON();
        const defaults = (providerRow.components?.[0]?.options || []).filter((o) => o.default);
        assert.strictEqual(defaults.length, 0,
            `tidak boleh ada provider ter-default, dapat ${defaults.length}`);
        assert.strictEqual(providerRow.components[0].options.length, providers.length,
            'semua provider harus muncul sebagai pilihan');

        console.log(' -> PASS: alur target -> provider -> model benar');
    }

    console.log('\n[TEST] Checking video token accounting and refusal handling...');
    {
        const pb = require('./src/utils/promptBuilder');
        const vv = require('./src/utils/videoVisionManager');

        // Base64 video tidak boleh dihitung sebagai teks. Dulu 8MB video jadi
        // ~2.7 juta token, memicu trimming yang membuang videonya.
        const bigB64 = 'A'.repeat(10 * 1024 * 1024);
        const videoPart = {
            type: 'file',
            file: { filename: 'v.mp4', file_data: `data:video/mp4;base64,${bigB64}` },
        };
        const tokens = pb.estimateTokens([{ type: 'text', text: 'halo' }, videoPart]);
        assert(tokens < 5000, `Token video tidak boleh jutaan (dapat ${tokens})`);
        assert(tokens > 500, 'Video tetap harus punya bobot token');

        // Video tidak boleh dibuang oleh budget.
        const prepared = pb.preparePromptMessages([
            { role: 'system', content: 'persona '.repeat(100) },
            { role: 'user', content: [{ type: 'text', text: 'cek video' }, videoPart] },
        ], { label: 'uji' });
        const list = Array.isArray(prepared) ? prepared : prepared.messages;
        const last = list[list.length - 1].content;
        assert(Array.isArray(last) && last.some((p) => p.type === 'file'),
            'Video tidak boleh dipangkas oleh token budget');

        // Penolakan video harus dikenali, jawaban normal tidak.
        assert(vv.looksLikeVideoRefusal('file-nya ga nyampe ke gue'),
            'Penolakan berbahasa santai harus terdeteksi');
        assert(vv.looksLikeVideoRefusal('Saya tidak bisa memproses video secara langsung'),
            'Penolakan formal harus terdeteksi');
        assert(!vv.looksLikeVideoRefusal('Videonya keren, 4-0 sama Dynamo Kyiv'),
            'Jawaban normal tidak boleh dianggap penolakan');
        console.log(' -> PASS: token video wajar dan penolakan terdeteksi');
    }

    console.log('\n[TEST] Checking video passthrough is blocked for gateways that drop it...');
    {
        const bc = require('./src/utils/botConfig');
        const cat = require('./src/utils/modelCatalog');
        const vh = require('./src/utils/visionHelper');

        const section = bc.getSection('vision_video', {});
        assert(Array.isArray(section.no_passthrough_providers),
            'no_passthrough_providers harus berupa list');

        const blocked = cat.getNoPassthroughBaseURLs();
        assert(blocked.size > 0, 'harus ada provider yang diblokir');

        // Base URL di daftar harus benar-benar ter-resolve dari config, bukan
        // sekadar nama yang tidak dikenal.
        for (const name of section.no_passthrough_providers) {
            const provider = bc.getProviderByName(name);
            assert(provider, `provider "${name}" harus ada di config`);
            assert(blocked.has(provider.base_url),
                `base URL "${name}" harus masuk daftar blokir`);
        }

        // Model dari gateway yang diblokir tidak boleh dianggap video-capable,
        // walau katalognya bilang `videoInput: true`. Ini yang dulu membuat bot
        // mengirim video ke model chat lalu menerima jawaban "file tidak sampai".
        const chatModel = bc.getTargetValue('chat').model;
        const activeProvider = bc.getActiveProvider();
        if (blocked.has(activeProvider.base_url)) {
            assert.strictEqual(vh.isVideoSupported(chatModel), false,
                'model dari provider terblokir tidak boleh video-capable');
            assert.strictEqual(await vh.isVideoSupportedAsync(chatModel), false,
                'versi async juga harus menolak');

            // Blokir hanya untuk video. Vision gambar harus mengikuti katalog
            // apa adanya: model yang katalognya menyatakan vision tetap vision,
            // dan model teks murni tetap bukan vision. Yang tidak boleh terjadi
            // adalah blokir video ikut mematikan vision.
            const caps = await cat.lookupModelCapabilities(chatModel);
            if (caps) {
                assert.strictEqual(
                    vh.isVisionSupported(chatModel),
                    caps.vision,
                    'vision gambar harus sama dengan katalog, tidak terpengaruh blokir video'
                );
            }
        }

        console.log(' -> PASS: video diblokir di provider, gambar tetap jalan');
    }

    console.log('\n[TEST] Checking audio jitter buffer waits for data before playback...');
    {
        const { PassThrough } = require('stream');
        const vm = require('./src/utils/voiceManager');
        assert.strictEqual(typeof vm.waitForPrebuffer, 'function', 'waitForPrebuffer harus diekspor');
        assert.ok(vm.PREBUFFER_BYTES >= 64 * 1024, 'prebuffer minimal 4 detik audio');

        // Sumber yang mengalir: harus selesai begitu ambang byte tercapai.
        const flowing = new PassThrough({ highWaterMark: 8192 });
        setTimeout(() => flowing.write(Buffer.alloc(4096)), 20);
        setTimeout(() => flowing.write(Buffer.alloc(4096)), 40);
        const reached = await vm.waitForPrebuffer(flowing, 8192, 2000);
        assert.strictEqual(reached, true, 'prebuffer harus true saat data cukup');

        // Sumber diam: harus menyerah tepat waktu, bukan menggantung.
        const idle = new PassThrough();
        const t0 = Date.now();
        const timedOut = await vm.waitForPrebuffer(idle, 8192, 120);
        const waited = Date.now() - t0;
        assert.strictEqual(timedOut, false, 'prebuffer harus false saat timeout');
        assert.ok(waited >= 100 && waited < 1500, `timeout harus sekitar 120ms, dapat ${waited}ms`);
        console.log(' -> PASS: jitter buffer menunggu data dan tidak menggantung');
    }

    console.log('\n[TEST] Checking model selector keeps local provider model ids without slash...');
    {
        const cat = require('./src/utils/modelCatalog');
        const bc = require('./src/utils/botConfig');
        const modelCmd = require('./src/commands/admin/model');
        const fetchProviderModels = modelCmd.internals.fetchProviderModels;
        assert.strictEqual(typeof fetchProviderModels, 'function', 'fetchProviderModels harus bisa dites');

        const original = cat.loadCatalog;
        try {
            // Server lokal (llama.cpp) memberi nama model polos tanpa "/".
            if (bc.getProviderByName('llama-cpp')) {
                cat.loadCatalog = async () => new Map([
                    ['gemma-4-e4b-hauhau', { vision: true, video: false }],
                ]);
                const local = await fetchProviderModels('llama-cpp');
                assert.strictEqual(local.total, 1, 'model lokal tanpa "/" tidak boleh dibuang');
                assert.strictEqual(local.models[0].id, 'gemma-4-e4b-hauhau');
            }

            // Gateway remote besar tetap memfilter entri sampah.
            const remote = bc.getProviders().find((p) => !/^(https?:\/\/)(127\.0\.0\.1|localhost|\[::1\])(:|\/)/i.test(p.base_url || ''));
            if (remote) {
                const junk = new Map([
                    ['9router', { vision: false, video: false }],
                    ...Array.from({ length: 12 }, (_, i) => [`vendor/model-${i}`, { vision: false, video: false }]),
                ]);
                cat.loadCatalog = async () => junk;
                const filtered = await fetchProviderModels(remote.name);
                assert.strictEqual(filtered.total, 12, 'entri sampah tanpa "/" harus difilter di gateway besar');
                assert(!filtered.models.some((m) => m.id === '9router'), 'entri "9router" harus dibuang');
            }
        } finally {
            cat.loadCatalog = original;
        }
        console.log(' -> PASS: id model lokal dipertahankan, sampah gateway tetap difilter');
    }

    console.log('\n[TEST] Checking thinking control keeps reasoning out of replies...');
    {
        const tc = require('./src/utils/thinkingControl');
        const cat = require('./src/utils/modelCatalog');
        const llm = require('./src/utils/llmManager');

        // Config terbaca.
        const cfg = tc.getThinkingConfig();
        assert.strictEqual(typeof cfg.disable, 'boolean');
        assert.strictEqual(typeof cfg.never_use_as_reply, 'boolean');

        // Param dipilih dari format katalog, bukan ditebak.
        assert.deepStrictEqual(
            tc.DISABLE_PARAMS.deepseek(),
            { thinking: { type: 'disabled' } },
            'format deepseek memakai thinking.disabled'
        );
        assert.deepStrictEqual(
            tc.DISABLE_PARAMS.qwen(),
            { enable_thinking: false },
            'format qwen memakai enable_thinking'
        );
        assert.strictEqual(tc.DISABLE_PARAMS.minimax, null,
            'format minimax tidak punya cara mematikan');

        // Blok berpikir dibuang dari jawaban.
        assert.strictEqual(tc.stripReasoning('<thinking>pikir</thinking>Halo'), 'Halo');
        assert.strictEqual(tc.stripReasoning('Jawaban bersih'), 'Jawaban bersih');
        assert.strictEqual(tc.stripReasoning('<analysis>terbuka'), '');

        // Model reasoning fallback seperti Nemotron harus mematikan thinking via reasoning_effort: none
        const nemotronParams = tc.buildThinkingParams('openrouter/nvidia/nemotron-3.5-lightning:free');
        assert.deepStrictEqual(
            nemotronParams,
            { reasoning_effort: 'none' },
            'nemotron harus memakai reasoning_effort: none'
        );

        // Model yang wajib reasoning seperti GLM-5 harus dibatasi dengan reasoning_effort: low
        const glmParams = tc.buildThinkingParams('z-ai/glm-5.3-flash');
        assert.deepStrictEqual(
            glmParams,
            { reasoning_effort: 'low' },
            'GLM harus dibatasi dengan reasoning_effort: low'
        );
        assert.strictEqual(
            tc.isThinkingUnavoidable('z-ai/glm-5.3-flash'),
            true,
            'GLM harus ditandai sebagai thinking unavoidable'
        );

        // Param benar-benar masuk ke request yang dikirim.
        let captured = null;
        const fakeClient = {
            chat: { completions: { create: async (opts) => { captured = opts; return { choices: [{ message: { content: 'ok' } }] }; } } },
        };
        await llm.createModelBoundClient(fakeClient, 'oc/deepseek-v4.1-flash-free')
            .chat.completions.create({ messages: [] });

        const info = cat.lookupThinkingInfoSync('oc/deepseek-v4.1-flash-free');
        if (info?.reasoning && info.canDisable) {
            assert.ok(captured.thinking || captured.reasoning_effort || captured.enable_thinking,
                'parameter thinking harus terkirim untuk model yang bisa dimatikan');
        }

        // Penolakan param di-retry tanpa param, bukan menggagalkan chat.
        let calls = 0;
        const rejectingClient = {
            chat: {
                completions: {
                    create: async (opts) => {
                        calls += 1;
                        if (opts.thinking || opts.reasoning_effort) {
                            const err = new Error('[400] invalid params: thinking not supported');
                            err.status = 400;
                            throw err;
                        }
                        return { choices: [{ message: { content: 'setelah retry' } }] };
                    },
                },
            },
        };
        const out = await llm.createModelBoundClient(rejectingClient, 'oc/deepseek-v4.1-flash-free')
            .chat.completions.create({ messages: [] });
        assert.strictEqual(out.choices[0].message.content, 'setelah retry');
        assert.ok(calls >= 1);

        // Tidak boleh ada jalur yang memakai reasoning sebagai jawaban.
        const fs = require('fs');
        const src = fs.readFileSync('src/utils/llmManager.js', 'utf8');
        assert.ok(!/message\.content\s*=\s*reasoning/.test(src),
            'reasoning tidak boleh dipakai sebagai jawaban');

        console.log(' -> PASS: reasoning tidak bocor ke chat');
    }

    console.log('\n[TEST] Checking chronological multi-image ordering & history formatting...');
    {
        const mc = require('./src/utils/messageContext');
        const historyMessages = [
            { username: 'caya', content: 'foto lama bengkok', imageUrls: ['https://cdn/1.jpg'] },
            { username: 'caya', content: '', imageUrls: ['https://cdn/2.jpg'] },
            {
                username: 'caya',
                content: 'ini shockbreaker lama pasca tabrakan',
                imageUrls: ['https://cdn/3.jpg'],
                replyTo: { messageId: 'm1', username: 'Bot Ditos', content: 'baca lagi' },
            },
        ];
        const currentMsg = {
            author: { username: 'caya' },
            content: 'ini shockbreaker lama pasca tabrakan',
            attachments: new Map([['cur', { url: 'https://cdn/3.jpg', contentType: 'image/jpeg' }]]),
        };

        const withCurrent = mc.collectImageCandidates({
            message: currentMsg,
            historyMessages,
            historyMode: 'always',
        });
        assert.strictEqual(withCurrent.length, 3, 'Total kandidat gambar harus 3');
        assert.strictEqual(withCurrent[0].attachment.url, 'https://cdn/3.jpg', 'Gambar pesan sekarang harus di urutan pertama');
        assert.ok(withCurrent[0].label.includes('SEKARANG (FOKUS UTAMA)'), 'Gambar pesan sekarang harus berlabel FOKUS UTAMA');
        assert.strictEqual(withCurrent[1].attachment.url, 'https://cdn/1.jpg', 'Gambar history harus berurutan kronologis (lebih awal dulu)');
        assert.strictEqual(withCurrent[2].attachment.url, 'https://cdn/2.jpg', 'Gambar history berikutnya harus menyusul kronologis');
        assert.ok(withCurrent[1].label.includes('#1 (lebih awal, teks: "foto lama bengkok")'));

        const historyOnly = mc.collectImageCandidates({
            message: { author: { username: 'caya' }, content: 'baca lagi bos', attachments: new Map() },
            historyMessages,
            historyMode: 'always',
        });
        assert.deepStrictEqual(
            historyOnly.map((c) => c.attachment.url),
            ['https://cdn/1.jpg', 'https://cdn/2.jpg', 'https://cdn/3.jpg'],
            'Tanpa lampiran baru, gambar history harus urut kronologis dari yang paling awal'
        );

        const formatted = mc.formatHistoryLines(historyMessages);        assert.ok(formatted[1].includes('[mengirim gambar]'), 'Pesan gambar tanpa teks harus tetap ditandai [mengirim gambar]');
        assert.ok(formatted[2].includes('(membalas @Bot Ditos: "baca lagi")'), 'Info reply harus ikut terformat');
        console.log(' -> PASS: multi-image context ordered chronologically with clear labels');
    }

    console.log('\n[TEST] Checking history images are gated (token saving)...');
    {
        const mc = require('./src/utils/messageContext');
        const history = [{ username: 'caya', content: 'foto', imageUrls: ['https://cdn/old.jpg'] }];
        const emptyMsg = { author: { username: 'caya' }, content: '', attachments: new Map() };

        const trivial = mc.collectImageCandidates({
            message: emptyMsg, historyMessages: history, promptText: 'tets woioioio', historyMode: 'keyword',
        });
        assert.strictEqual(trivial.length, 0, 'Chat biasa tidak boleh membawa gambar riwayat');

        const bareDemonstrative = mc.collectImageCandidates({
            message: emptyMsg, historyMessages: history, promptText: 'ini bener gak sih', historyMode: 'keyword',
        });
        assert.strictEqual(bareDemonstrative.length, 0, 'Kata "ini" saja tidak boleh memicu gambar riwayat');

        for (const text of ['baca lagi bos', 'liat foto ini', 'gimana menurut lu yang tadi', 'ini apa']) {
            const hit = mc.collectImageCandidates({
                message: emptyMsg, historyMessages: history, promptText: text, historyMode: 'keyword',
            });
            assert.strictEqual(hit.length, 1, `"${text}" harus memicu gambar riwayat`);
        }

        const off = mc.collectImageCandidates({
            message: emptyMsg, historyMessages: history, promptText: 'liat foto ini', historyMode: 'off',
        });
        assert.strictEqual(off.length, 0, 'Mode off tidak pernah mengirim gambar riwayat');

        const withAttachment = mc.collectImageCandidates({
            message: {
                author: { username: 'caya' }, content: 'tets',
                attachments: new Map([['a', { url: 'https://cdn/new.jpg', contentType: 'image/jpeg' }]]),
            },
            historyMessages: history, promptText: 'tets', historyMode: 'keyword',
        });
        assert.deepStrictEqual(withAttachment.map((c) => c.attachment.url), ['https://cdn/new.jpg'],
            'Gambar di pesan sekarang tetap dikirim, riwayat tidak ikut');
        console.log(' -> PASS: gambar riwayat hanya dikirim saat dirujuk');
    }

    console.log('\nALL SUITE TESTS PASSED SUCCESSFULLY.');
}

testAll().catch((err) => {
    console.error('[TEST FAILED]', err);
    process.exit(1);
});
