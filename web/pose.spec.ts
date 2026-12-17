import { test, expect } from "@playwright/test";
import { copyFile } from "node:fs/promises";

test("pose compares a single SDK frame, pauses locally and never calls the VLM", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_POSE_DIR;
  test.skip(!dir, "Requires isolated camera and both ONNX models");
  const api = "/api/analysis/pose";
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  expect((await request.post(api)).status()).toBe(403);
  await copyFile(process.env.LAB_PERSON_FIXTURE!, dir + "/device/fixture.jpg");
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true });
  await page.setViewportSize({ width: 1366, height: 768 });
  await page.goto("/");
  await button("设备管理").click();
  await page.getByLabel("预览模式").selectOption("jpeg");
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  await page.getByLabel("密码").fill("test");
  await button("连接摄像头").click();
  try {
    await button("实时监控").click();
    await button("开启检测").click();
    await button("手部定位").click();
    await expect(page.getByLabel("同帧手部定位")).toBeVisible({
      timeout: 15000,
    });
    await expect(page.locator("#hand-panel .crop").first()).toBeVisible();
    await expect(page.getByText("手部区域重叠").first()).toBeVisible();
    await button("冻结画面").click();
    const timing = page.locator("#hand-panel .timing");
    const text = await timing.innerText();
    await page.waitForTimeout(850);
    await expect(timing).toHaveText(text);
    await page.screenshot({ path: dir + "/pose.png" });
    await button("继续刷新").click();
    await expect(timing).toBeVisible();
    await expect(timing).not.toHaveText(text);
    const state = await (await request.get("/api/camera")).json();
    expect(state.gloves.stats.calls).toBe(0);
    await button("实时预览").click();
    await expect(page.locator("#hand-panel")).toHaveCount(0);
    await button("手部定位").click();
    await expect(button("冻结画面")).toBeEnabled();
    await button("停止检测").click();
    await expect(page.locator("#hand-panel")).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await request.delete("/api/camera", {
      headers: { "X-Lab-Vision": "camera" },
    });
  }
});
