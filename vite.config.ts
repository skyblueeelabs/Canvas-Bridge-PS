import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  build: {
    chunkSizeWarningLimit: 600
  },
  server: {
    host: "127.0.0.1",
    port: 1517,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**", "**/uxp-bridge/**"]
    }
  }
});
