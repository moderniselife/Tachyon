/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// The Rust server serves web/dist as static files with SPA fallback, so base is "/".
export default defineConfig({
  base: '/',
  plugins: [react()],
  server: {
    port: 5173,
    // Without VITE_MOCK, /api and /stream are proxied to a locally running server.
    proxy: {
      '/api': 'http://127.0.0.1:8096',
      '/stream': 'http://127.0.0.1:8096',
    },
  },
  build: { outDir: 'dist', sourcemap: false, target: 'es2020' },
  test: { environment: 'jsdom', include: ['src/**/*.test.ts', 'src/**/*.test.tsx'] },
});
