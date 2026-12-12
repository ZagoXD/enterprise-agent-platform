import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const proxy = {
  '/api': { target: process.env.PORTAL_API_ORIGIN ?? 'http://localhost:8080', changeOrigin: false },
  '/ready': { target: process.env.PORTAL_API_ORIGIN ?? 'http://localhost:8080', changeOrigin: false },
}

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: { proxy },
  preview: { proxy },
})
