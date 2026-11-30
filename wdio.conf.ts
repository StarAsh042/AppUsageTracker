export const config = {
  runner: 'local',
  specs: ['./e2e/**/*.spec.ts'],
  maxInstances: 1,
  logLevel: 'info',
  bail: 0,
  waitforTimeout: 10000,
  connectionRetryTimeout: 90000,
  connectionRetryCount: 3,
  services: [
    [
      '@wdio/tauri-service',
      {
        appBinaryPath: './target/debug/app-usage-tracker.exe',
        driverProvider: 'external',
        tauriDriverPath: process.env.TAURI_DRIVER_PATH,
        nativeDriverPath: process.env.MSEDGE_DRIVER_PATH,
        autoInstallTauriDriver: false,
        autoDownloadEdgeDriver: true,
      },
    ],
  ],
  capabilities: [
    {
      browserName: 'tauri',
      'tauri:options': {
        application: './target/debug/app-usage-tracker.exe',
        args: [],
      },
    },
  ],
  framework: 'mocha',
  reporters: ['spec'],
  mochaOpts: {
    ui: 'bdd',
    timeout: 120000,
  },
};
