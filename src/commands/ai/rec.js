const state = require('../../data/state');

module.exports = {
    name: 'rec',
    description: 'Ngecek Saved Memory',
    aliases: ['recall'],
    help: '`d!rec` lihat memory pribadi · `d!rec global` (atau `g`) lihat memory global',
    async execute(message, args, client) {
        const memory = state.memoryData;

        const scope = args[0]?.toLowerCase();
        const isGlobal = scope === 'global' || scope === 'g';

        const userId = isGlobal ? 'global' : message.author.id;
        const data = memory[userId];

        if (!data) {
            if (isGlobal) {
                return message.reply(
                    'Belum ada global memory yang di save. Coba pake `d!rem global <teks>` dulu.'
                );
            }
            return message.reply('Belum ada memory yang di save. Coba pake `d!remember/d!rem` dulu.');
        }

        let notes = [];
        if (Array.isArray(data.notes)) {
            notes = data.notes;
        } else if (data.note) {
            notes = [
                {
                    note: data.note,
                    updatedAt: data.updatedAt || new Date().toISOString(),
                },
            ];
        }

        if (!notes.length) {
            if (isGlobal) {
                return message.reply('Belum ada global memory yang di save.');
            }
            return message.reply('Belum ada memory yang di save.');
        }

        const lines = notes
            .map((n, idx) => {
                const date = new Date(n.updatedAt).toLocaleString('id-ID');
                return `**${idx + 1}.** ${n.note} (update: ${date})`;
            });

        const header = isGlobal
            ? 'Global memory yang gwe inget (berlaku buat semua user):\n'
            : `Yang gwe inget tentang lu (${message.author.tag}):\n`;

        const fullText = header + lines.join('\n');
        if (fullText.length <= 1950) {
            return message.reply(fullText);
        }

        // Kalau lebih dari batas 2000 karakter Discord, kirim bertahap per-chunk
        const chunks = [];
        let current = header;

        for (const line of lines) {
            if ((current + '\n' + line).length > 1900) {
                if (current) chunks.push(current);
                current = line;
            } else {
                current += (current === header ? '' : '\n') + line;
            }
        }
        if (current) chunks.push(current);

        const safeChunks = [];
        for (const c of chunks) {
            if (c.length > 1950) {
                const sub = c.match(/[\s\S]{1,1900}/g) || [c];
                safeChunks.push(...sub);
            } else {
                safeChunks.push(c);
            }
        }

        await message.reply(safeChunks[0]);
        for (let i = 1; i < safeChunks.length; i++) {
            await message.channel.send(safeChunks[i]);
        }
        return;
    },
};
