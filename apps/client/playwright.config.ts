import { defineConfig, devices } from '@playwright/test'

// Runs against the production build (what ships in the desktop/mobile app),
// in Chromium and WebKit (the engine the macOS / iOS app uses).
export default defineConfig({
  testDir: 'e2e',
  timeout: 180_000,
  // Each page runs the game engine and bots: keep the machine responsive.
  workers: 2,
  fullyParallel: true,
  reporter: [['list']],
  use: { baseURL: 'http://localhost:4173', locale: 'zh-CN', trace: 'retain-on-failure' },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'webkit', use: { ...devices['Desktop Safari'] } },
    { name: 'phone', use: { ...devices['iPhone 13'], defaultBrowserType: 'webkit' } },
  ],
  // e2e/lan.spec.ts starts target/release/playcard-server itself (built here).
  globalSetup: './e2e/global-setup.ts',
  webServer: [
    { command: 'npx vite build && npx vite preview --port 4173 --strictPort', port: 4173, reuseExistingServer: true, timeout: 180_000 },
  ],
})
