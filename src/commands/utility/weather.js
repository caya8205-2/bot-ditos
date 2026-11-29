const { EmbedBuilder } = require('discord.js');
const { replyEmbedAndSave } = require('../../utils/helpers');
const fetch = (...args) => import('node-fetch').then(({ default: fetch }) => fetch(...args));


module.exports = {
    name: 'w',
    description: 'Cek cuaca di lokasi tertentu',
    aliases: ['weather'],
    async execute(message, args, client) {
        const location = args.join(' ').trim();
        if (!location) {
            return message.reply('Mau cek cuaca mana? Contoh: `d!weather jakarta`');
        }

        const apiKey = process.env.WEATHER_API_KEY;

        try {
            const url = `https://api.openweathermap.org/data/2.5/weather?q=${encodeURIComponent(location)}&appid=${apiKey}&units=metric&lang=id`;

            const res = await fetch(url);
            const data = await res.json();

            if (!data || data.cod !== 200) {
                console.log("[Weather Debug Response]", data);
                return message.reply('Gak bisa ambil data cuacanya, kotanya mungkin salah atau API key bermasalah.');
            }

            const name = data.name;
            const temp = data.main.temp;
            const feels = data.main.feels_like;
            const hum = data.main.humidity;
            const wind = data.wind.speed;
            const desc = data.weather[0].description;

            const round = (n) => Math.round(n);
            const windKmh = Math.round(wind * 3.6);
            const diff = feels - temp;

            const humLabel = (h) => {
                if (h < 40) return 'kering';
                if (h < 60) return 'nyaman';
                if (h < 75) return 'agak lembap';
                if (h < 85) return 'lembap';
                return 'sangat lembap';
            };

            const windLabel = (kmh) => {
                if (kmh < 1) return 'tenang';
                if (kmh < 6) return 'sepoi ringan';
                if (kmh < 12) return 'sepoi';
                if (kmh < 20) return 'sepoi sedang';
                if (kmh < 29) return 'sedang';
                if (kmh < 39) return 'segar';
                if (kmh < 50) return 'kuat';
                return 'kencang';
            };

            // jelasin kenapa "terasa" beda dari suhu asli, biar gak kayak angka ngawur
            let kenapa = '';
            if (diff >= 2) {
                kenapa = `\nGerah — udara lembap (${hum}%) bikin keringat nggak cepat kering.`;
            } else if (diff <= -2) {
                kenapa = `\nKerasa lebih dingin karena angin ${windKmh} km/h.`;
            }

            const weatherEmbed = new EmbedBuilder()
                .setTitle(`🌤 Cuaca: ${name}`)
                .setColor('#4FC3F7')
                .setDescription(`**${desc}**${kenapa}`)
                .addFields(
                    { name: '🌡 Suhu', value: `${round(temp)}°C\n*terasa ${round(feels)}°C*`, inline: true },
                    { name: '💧 Kelembaban', value: `${hum}%\n*${humLabel(hum)}*`, inline: true },
                    { name: '💨 Angin', value: `${windKmh} km/h\n*${windLabel(windKmh)}*`, inline: true }
                )
                .setFooter({ text: '"Terasa" = perkiraan suhu di luar ruangan (teduh, tanpa kipas/AC)' })
                .setTimestamp();

            return replyEmbedAndSave(message, { embeds: [weatherEmbed] });

        } catch (err) {
            console.error('Weather error:', err);

            const errEmbed = new EmbedBuilder()
                .setTitle("⛔ Weather Error")
                .setColor("#E53935")
                .setDescription("Server cuaca nya lagi error, coba sebentar lagi.");
            return replyEmbedAndSave(message, { embeds: [errEmbed] });
        }
    },
};
