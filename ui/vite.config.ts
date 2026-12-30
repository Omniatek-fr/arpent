import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, fs: { allow: ['.', '../LICENSE'] } },
  // Oldest web views the application runs in: WebView2 (evergreen) and WebKitGTK 2.40.
  build: { target: ['es2022', 'safari16.4'] },
});
