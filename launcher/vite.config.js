// SPDX-License-Identifier: LGPL-3.0-only
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// Tauri la define al probar en un dispositivo real por la red.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  root: "src/ui",
  plugins: [tailwindcss(), svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: host || false },
  build: { outDir: "../../dist", emptyOutDir: true },
});
