import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  // Fixed port: the Tauri dev URL points at it.
  server: { port: 1420, strictPort: true },
});
