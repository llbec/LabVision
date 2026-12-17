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
  await page.getByRole("button", { name: "设备管理", exact: true }).click();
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
  await page.getByRole("button", { name: "设备管理", exact: true }).click();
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
test("region editing and matching inference frames", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_FAKE_DIR,
    sample = process.env.LAB_PERSON_FIXTURE;
  test.skip(!dir || !sample, "Requires isolated SDK and model");
  const api = async () =>
    (await (await request.get("/api/camera")).json()).analysis;
  await page.goto("/");
  await page.getByRole("button", { name: "设备管理", exact: true }).click();
  await copyFile(sample!, dir + "/fixture.jpg");
  await page.getByLabel("预览模式").selectOption("jpeg");
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  await page.getByLabel("密码").fill("test");
  const click = (name: string) =>
    page.getByRole("button", { name, exact: true }).click();
  await click("连接摄像头");
  try {
    await click("开启检测");
    await expect
      .poll(api, { timeout: 10000 })
      .toMatchObject({ count: 3, image_width: 810, image_height: 1080 });
    const result = await api();
    expect(result.persons).toHaveLength(3);
    expect(result.persons[0].confidence).toBeGreaterThan(0.4);
    const invalid = await request.put("/api/analysis/roi", {
      headers: { "X-Lab-Vision": "camera" },
      data: [0, 0, 12000, 10000],
    });
    expect(invalid.status()).toBe(400);
    await click("检测画面");
    await expect(page.getByText(/标注与画面同步/)).toBeVisible();
    const canvas = page.locator("canvas");
    const marks = () =>
      canvas.evaluate((e: HTMLCanvasElement) => {
        const c = e.getContext("2d")!;
        const data = c.getImageData(0, 0, e.width, e.height).data;
        let n = 0;
        for (let i = 0; i < data.length; i += 4)
          if (data[i] === 84 && data[i + 1] === 244 && data[i + 2] === 206) n++;
        return n;
      });
    await expect.poll(marks).toBeGreaterThan(30);
    if (process.env.LAB_CAPTURE)
      await page
        .locator(".preview")
        .screenshot({ path: process.env.LAB_CAPTURE });
    await page.getByLabel("显示人员框").uncheck();
    await expect.poll(marks).toBeLessThan(30);
    await page.getByLabel("显示人员框").check();
    await page.setViewportSize({ width: 960, height: 760 });
    await expect.poll(marks).toBeGreaterThan(30);
    await click("设置检测区域");
    await canvas.scrollIntoViewIfNeeded();
    const box = (await canvas.boundingBox())!;
    const width = box.height * 0.75;
    const mid = box.x + box.width / 2;
    await page.mouse.move(mid + width * 0.45, box.y + box.height * 0.24);
    await page.mouse.down();
    await page.mouse.move(mid - width * 0.45, box.y + box.height * 0.02);
    await page.mouse.up();
    await click("确认区域");
    await expect.poll(api).toMatchObject({ count: 0, persons: [] });
    const cropped = await api();
    expect(cropped.roi[0]).toBeCloseTo(500, -2);
    expect(cropped.roi[3]).toBeCloseTo(2400, -2);
    expect(
      (await request.get("/api/analysis/frame/" + result.frame_id)).status(),
    ).toBe(404);
    await click("恢复全画面");
    await expect
      .poll(api)
      .toMatchObject({ count: 3, roi: [0, 0, 10000, 10000] });
    await click("实时预览");
    await click("停止检测");
    await expect.poll(marks).toBe(0);
  } finally {
    await click("断开连接");
  }
});
