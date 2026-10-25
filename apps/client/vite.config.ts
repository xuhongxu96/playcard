import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// Tauri expects a fixed port and no clearing of its output.
export default defineConfig({
  // GitHub Pages serves project sites under /<repo>/. Set VITE_BASE for that
  // build; the desktop/mobile app and dev server keep the root base.
  base: process.env.VITE_BASE || '/',
  plugins: [react()],
  clearScreen: false,
  server: { port: 5173, strictPort: true, host: '0.0.0.0' },
  worker: { format: 'es' },
  build: { target: 'es2021', sourcemap: false },
})
