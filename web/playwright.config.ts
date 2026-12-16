import { defineConfig } from "@playwright/test";
export default defineConfig({
  use: {
    baseURL: "http://127.0.0.1:18787",
    channel: process.env.CHROME_CHANNEL,
  },
  webServer: {
    command: process.env.LAB_BINARY || "../target/debug/lab-vision",
    env: { LAB_VISION_PORT: "18787" },
    url: "http://127.0.0.1:18787/api/health",
  },
});
