module.exports = {
  apps: [
    {
      name: 'bot-ditos',
      script: './target/release/bot-ditos.exe',
      interpreter: 'none',
      cwd: __dirname,
      exec_mode: 'fork',
      instances: 1,
      autorestart: true,
      watch: false,
      max_memory_restart: '1G',
      error_file: 'Log/pm2-error.log',
      out_file: 'Log/pm2-out.log',
      log_date_format: 'YYYY-MM-DD HH:mm:ss',
    },
  ],
};
