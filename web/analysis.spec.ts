import { test, expect } from "@playwright/test";
import { copyFile, writeFile } from "node:fs/promises";

test("analysis requires local header and connected camera", async ({
  request,
}) => {
  expect((await request.post("/api/analysis")).status()).toBe(403);
  expect(
    (
      await request.post("/api/analysis", {
        headers: { "X-Lab-Vision": "camera" },
      })
    ).status(),
  ).toBe(409);
});

test("local YOLO processes new SDK frames, pauses on loss and resets on disconnect", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_FAKE_DIR,
    sample = process.env.LAB_PERSON_FIXTURE;
  test.skip(!dir || !sample, "Requires fake SDK, local model and people image");
  await page.goto("/");
  const target = dir + "/fixture.jpg";
  await page.screenshot({ path: target, type: "jpeg" });
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  await page.getByLabel("密码").fill("test");
  await page.getByRole("button", { name: "连接摄像头" }).click();
  const start = page.getByRole("button", { name: "开启检测" });
  const status = async () =>
    (await (await request.get("/api/camera")).json()).analysis;
  try {
    await start.click();
    await expect(page.getByText("未检测到人")).toBeVisible({ timeout: 10000 });
    await copyFile(sample!, target);
    await expect(page.getByText(/检测到 [1-9]\d* 人/)).toBeVisible({
      timeout: 10000,
    });
    const current = await status();
    expect(current.total_ms).toBeGreaterThanOrEqual(current.inference_ms);
    await writeFile(dir + "/crash", "1");
    await expect.poll(status).toMatchObject({ state: "waiting", count: null });
    await expect
      .poll(async () => (await status()).frame_id, { timeout: 10000 })
      .toBeGreaterThan(current.frame_id);
    await page.getByRole("button", { name: "停止检测" }).click();
    await expect.poll(status).toMatchObject({ state: "off", count: null });
    await start.click();
    await expect.poll(status).toMatchObject({ state: "running" });
  } finally {
    await page.getByRole("button", { name: "断开连接" }).click();
  }
  await expect.poll(status).toMatchObject({ state: "off", count: null });
});

test("missing model keeps preview available", async ({ page }) => {
  const dir = process.env.LAB_NO_MODEL_DIR;
  test.skip(!dir, "Requires an isolated runtime without the model");
  await page.goto("/");
  await page.screenshot({ path: dir + "/fixture.jpg", type: "jpeg" });
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  await page.getByLabel("密码").fill("test");
  await page.getByRole("button", { name: "连接摄像头" }).click();
  await page.getByRole("button", { name: "开启检测" }).click();
  await expect(page.getByText(/找不到 ai/)).toBeVisible();
  await expect(page.getByAltText("摄像头实时画面")).toBeVisible();
  await page.getByRole("button", { name: "停止检测" }).click();
  await page.getByRole("button", { name: "断开连接" }).click();
});
