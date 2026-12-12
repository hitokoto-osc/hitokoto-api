module.exports = {
  apps: [
    {
      name: '@hitokoto/api.v1',
      script: './entry.ts',
      watch: false,
      ignore_watch: ['./data/logs'],
      exec_mode: 'fork',
      cwd: '', // the directory from which your app will be launched
      args: '', // string containing all arguments passed via CLI to script
      env_production: {
        PORT: 8000,
        NODE_ENV: 'production',
      },
    },
  ],
}
