import { defineConfig } from "vitest/config";

export default defineConfig({
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
  build: { target: "safari17" },
  test: { environment: "jsdom" },
});
