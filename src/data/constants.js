const SOUNDBOARD_CLIPS = {
    acumalaka: {
        title: 'Acumalaka',
        file: './sounds/acumalaka.mp3',
    },
    tengkorak: {
        title: 'Tengkorak Rawr',
        file: './sounds/tengkorak-rawr.mp3',
    },
    ahlele: {
        title: 'Ahleleele ahlelas',
        file: './sounds/ahlele.mp3',
    },
    ahaha: {
        title: 'aha aha aha',
        file: './sounds/ninjalaughing.mp3',
    },
};

const TOPICS = [
    "liburan",
    "teknologi",
    "game",
    "film",
    "makanan",
    "cuaca",
    "hal random",
];

const MAX_USER_NOTES = 20;
const MAX_GLOBAL_NOTES = 20;
const MAX_CONVERSATION_HISTORY = 15;
const MAX_CHANNEL_HISTORY = 50;
const MAX_CHANNEL_CONTEXT = 10;

module.exports = {
    SOUNDBOARD_CLIPS,
    TOPICS,
    MAX_USER_NOTES,
    MAX_GLOBAL_NOTES,
    MAX_CONVERSATION_HISTORY,
    MAX_CHANNEL_HISTORY,
    MAX_CHANNEL_CONTEXT
};
