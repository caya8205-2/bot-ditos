const state = require('../data/state');
const { activeTrivia, triviaTimers, botActivityTracker, lastUserActivity } = state;
const { saveToChannelHistory, isTriviaCorrect, awardTriviaXP, getLevelFromXP, normalizeTrivia, saveTriviaScore, replyAndSave, reportErrorToDiscord } = require('../utils/helpers');
const { shouldBotReply, scheduleAutoReply } = require('../utils/autoChat');
const { resolveReferencedMessage, buildHistoryMeta } = require('../utils/messageContext');
const { getPrefix } = require('../utils/settingsManager');
const { OWNER_ID } = require('../config');
const { formatLogTimestamp } = require('../utils/logger');
function isTriviaCorrectInner(answer, key) {
    return normalizeTrivia(answer) === normalizeTrivia(key);
}

module.exports = {
    name: 'messageCreate',
    async execute(message, client) {
        const isBot = message.author.bot;
        const isAllowedBot = message.author.username === 'Bot Ditos' || message.author.username === 'Kumarine' || message.author.id === '1446128162764230777';

        if (isBot && !isAllowedBot) {
            return;
        }

        if (message.content) {
            console.log(`[${formatLogTimestamp()}] Message from ${message.author.username}: ${message.content}`);
        }

        if (message.author.id === client.user.id) return;

        if (!message.guild) return;

        const channelId = message.channel.id;
        lastUserActivity.set(channelId, Date.now());

        if (!message.author.bot) {
            const activity = botActivityTracker.get(channelId) || { messageCount: 0, lastMessage: 0 };
            activity.messageCount++;
            botActivityTracker.set(channelId, activity);
        }

        // Strip Discord reasoning subtext block (-# ...) jika ada di awal pesan
        const cleanContent = (message.content || '').replace(new RegExp('^(\\s*-#[^\\n]*[\\r\\n]*)+', 'g'), '').trim();

        if (activeTrivia.has(channelId)) {
            const triviaData = activeTrivia.get(channelId);
            const userAnswer = cleanContent.trim().toLowerCase();
            // [CHANGED] Gunakan fuzzy checker
            const isCorrect = isTriviaCorrect(userAnswer, triviaData.answer);

            if (isCorrect) {
                const rewardXP = Math.floor(Math.random() * 8) + 5;
                const updated = awardTriviaXP(message.author.id, message.author.username, rewardXP);
                await saveTriviaScore(state.triviaScore);

                const level = getLevelFromXP(updated.xp);

                await message.channel.send(
                    `🏆 **${message.author.username} menjawab benar!**\n` +
                    `+${rewardXP} XP | Total XP: ${updated.xp} | Level: ${level}`
                );

                if (triviaTimers.has(channelId)) {
                    clearTimeout(triviaTimers.get(channelId).hint);
                    clearTimeout(triviaTimers.get(channelId).timeout);
                    triviaTimers.delete(channelId);
                }

                activeTrivia.delete(channelId);

                const timeTaken = ((Date.now() - triviaData.startTime) / 1000).toFixed(1);

                return replyAndSave(message,
                    `🎉 **BENAR!**\n` +
                    `Jawaban: **${triviaData.answer}**\n` +
                    `Waktu: ${timeTaken} detik\n\n` +
                    `GG ${message.author.tag}! 🔥`
                );
            }
        }

        if (!cleanContent.toLowerCase().startsWith('d!')) {
            if (!message.author.bot || isAllowedBot) {
                const role = message.author.bot ? 'assistant' : 'user';
                // Simpan metadata gambar & konteks reply ke riwayat, supaya
                // auto-chat bisa "melihat" gambar lama dan paham pesan yang
                // sedang dibalas meskipun isinya sudah lewat dari window chat.
                let referencedForHistory = null;
                if (message.reference?.messageId) {
                    referencedForHistory = await resolveReferencedMessage(message);
                }
                const historyMeta = buildHistoryMeta(message, referencedForHistory);
                saveToChannelHistory(channelId, cleanContent, message.author.username, role, historyMeta);
            }
        }

        if (message.author.bot && !isAllowedBot) return;

        const prefix = getPrefix(message.guild.id);

        // Jika bot di-tag (@Bot Ditos) atau ada user yang me-reply pesan Bot Ditos:
        // jalankan langsung sebagai perintah chat (d!c) tanpa menunggu prefix d!
        let isDirectReplyToBot = false;
        if (message.reference?.messageId) {
            try {
                const referencedMsg = await resolveReferencedMessage(message);
                if (referencedMsg?.author?.id === client.user.id) {
                    isDirectReplyToBot = true;
                }
            } catch (_) {}
        }

        const isDirectMention = Boolean(message.mentions?.has?.(client.user.id));

        if (!cleanContent.toLowerCase().startsWith(prefix) && (isDirectMention || isDirectReplyToBot)) {
            const chatCommand = client.commands.get('chat');
            if (chatCommand) {
                try {
                    // Bersihkan mention bot dari isi prompt agar tidak mengotori pertanyaan
                    const promptText = cleanContent
                        .replace(new RegExp(`<@!?${client.user.id}>`, 'g'), '')
                        .trim();
                    const args = promptText ? promptText.split(/ +/).filter(Boolean) : [];
                    await chatCommand.execute(message, args, client, prefix);
                } catch (error) {
                    console.error(error);
                    reportErrorToDiscord(client, error);
                }
                return;
            }
        }
        if (cleanContent.toLowerCase().startsWith(prefix)) {
            const args = cleanContent.slice(prefix.length).trim().split(/ +/);
            const commandName = args.shift().toLowerCase();

            const command = client.commands.get(commandName) || client.commands.get(client.aliases.get(commandName));

            if (command) {
                try {
                    await command.execute(message, args, client, prefix);
                } catch (error) {
                    console.error(error);
                    reportErrorToDiscord(client, error);
                }
                return;
            } else {
                return message.reply('Salah command luwh, coba `d!help` buat liat list command gwej');
            }
        }

        if (shouldBotReply(message, cleanContent)) {
            // Debounce: pesan beruntun dari orang yang sama digabung jadi satu
            // giliran, lalu dibalas sekali. Mencegah bot membalas 5x saat user
            // mengirim pikirannya dalam 5 pesan terpisah.
            scheduleAutoReply(message, cleanContent, {
                onSent: (reply) => {
                    saveToChannelHistory(channelId, reply, client.user.username, 'assistant');
                },
            });
        }
    },
};