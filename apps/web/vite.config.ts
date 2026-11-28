import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwind from "@tailwindcss/vite";
export default defineConfig({
  plugins: [svelte(), tailwind()],
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      "/api": { target: "http://127.0.0.1:8750", ws: true },
      "/health": "http://127.0.0.1:8750",
    },
  },
  build: { target: "es2022" },
});
