import { defineConfig } from 'vite'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import babel from '@rolldown/plugin-babel'
// https://vite.dev/config/
export default defineConfig({
  plugins: [
    react(),
    babel({ presets: [reactCompilerPreset()] })
  ],
  server: {
    allowedHosts: ['www.nefertitiai.com'],
    proxy: {
      '/api': 'http://127.0.0.1:42617',
      '/ws': {
        target: 'ws://127.0.0.1:42617',
        ws: true,
        changeOrigin: true,
      }
    }
  },
  preview: {
    allowedHosts: ['www.nefertitiai.com'],
    proxy: {
      '/api': 'http://127.0.0.1:42617',
      '/ws': {
        target: 'ws://127.0.0.1:42617',
        ws: true,
        changeOrigin: true,
      }
    }
  }
})