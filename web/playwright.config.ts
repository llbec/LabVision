import { defineConfig } from "@playwright/test";
const port = process.env.LAB_TEST_PORT ?? "18787";
export default defineConfig({
  use: {
    baseURL: "http://127.0.0.1:" + port,
    channel: process.env.CHROME_CHANNEL,
  },
  webServer: {
    command: process.env.LAB_BINARY || "../target/debug/lab-vision",
    env: { LAB_VISION_PORT: port },
    url: "http://127.0.0.1:" + port + "/api/health",
  },
});
