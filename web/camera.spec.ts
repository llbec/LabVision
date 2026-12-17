import { test, expect } from "@playwright/test";
import { readFile, writeFile } from "node:fs/promises";
test("camera rejects invalid parameters and foreign form posts", async ({
  request,
}) => {
  expect((await request.post("/api/camera", { data: {} })).status()).toBe(403);
  expect(
    (
      await request.post("/api/camera", {
        headers: { "x-lab-vision": "camera" },
        data: {
          ip: "127.0.0.1",
          port: 3000,
          username: "test",
          password: "test",
          channel: 0,
        },
      })
    ).status(),
  ).toBe(400);
});
test("camera login, preview, worker crash, recovery and disconnect", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_FAKE_DIR;
  test.skip(!dir, "Requires isolated fake SDK");
  await page.goto("/");
  await page.getByRole("button", { name: "设备管理", exact: true }).click();
  await page.getByLabel("预览模式").selectOption("jpeg");
  await page.screenshot({ type: "jpeg", path: dir + "/fixture.jpg" });
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  const password = page.getByLabel("密码");
  const submit = page.getByRole("button", { name: "连接摄像头" });
  await page.getByLabel("SDK 端口").fill("3001");
  await password.fill("test");
  await submit.click();
  await expect(page.getByRole("status")).toContainText("-304");
  await page.getByRole("button", { name: "断开连接" }).click();
  await expect(submit).toBeEnabled();
  await page.getByLabel("SDK 端口").fill("3000");
  await password.fill("SECRET-LV-123");
  await submit.click();
  await expect(page.getByText(/登录失败，请检查用户名/)).toBeVisible();
  await password.fill("test");
  await submit.click();
  const img = page.getByAltText("摄像头实时画面");
  await expect(img).toBeVisible();
  await expect
    .poll(() => img.evaluate((el: HTMLImageElement) => el.naturalWidth))
    .toBeGreaterThan(0);
  const frame = await request.get("/api/camera/frame");
  expect(Number(frame.headers()["x-frame-id"])).toBeGreaterThan(0);
  const play = page.getByRole("button", { name: "向现场试播" });
  await writeFile(dir + "/fail_open", "1");
  await play.click();
  await expect(page.getByText(/打开对讲失败/)).toBeVisible();
  await expect(img).toBeVisible();
  await writeFile(dir + "/fail_send", "1");
  await play.click();
  await expect(page.getByText(/音频发送失败/)).toBeVisible();
  await page.getByLabel("对讲目标").selectOption("channel");
  await play.click();
  await expect(page.getByText(/正在发送语音/)).toBeVisible();
  await expect(play).toBeDisabled();
  expect(
    (
      await request.post("/api/camera/talk", {
        data: JSON.stringify("device"),
        headers: {
          "X-Lab-Vision": "camera",
          "Content-Type": "application/json",
        },
      })
    ).status(),
  ).toBe(409);
  await expect
    .poll(async () =>
      Number((await request.get("/api/camera/frame")).headers()["x-frame-id"]),
    )
    .toBeGreaterThan(Number(frame.headers()["x-frame-id"]) + 3);
  await expect(page.getByText(/语音已发送/)).toBeVisible({ timeout: 9000 });
  await expect(play).toBeEnabled();
  await writeFile(dir + "/crash", "1");
  await expect(page.getByRole("status")).toContainText("设备进程异常");
  expect((await request.get("/api/camera/frame")).status()).toBe(204);
  expect((await request.get("/api/health")).ok()).toBeTruthy();
  await expect(img).toBeVisible();
  await page.getByRole("button", { name: "断开连接" }).click();
  await expect(submit).toBeEnabled();
  await expect
    .poll(async () => (await (await request.get("/api/camera")).json()).status)
    .toBe("idle");
  if (process.env.LAB_VISION_LOG_DIR) {
    await expect
      .poll(async () =>
        (
          await readFile(
            process.env.LAB_VISION_LOG_DIR + "/lab-vision.log",
            "utf8",
          )
        ).includes('operation="StopRealPlay"'),
      )
      .toBeTruthy();
    const log = await readFile(
      process.env.LAB_VISION_LOG_DIR + "/lab-vision.log",
      "utf8",
    );
    for (const message of [
      "Startup_V4",
      "SyncLogon",
      "-302",
      "SyncRealPlay",
      "first JPEG received",
      "SycVoiceTalkInputData",
      "SycVoiceTalkStop",
      "reconnect scheduled",
      "camera disconnect requested",
    ]) {
      expect(log).toContain(message);
    }
    expect(log).toContain('operation="Logoff"');
    expect(log).toContain('operation="Cleanup"');
    expect(log).not.toContain("worker did not exit within grace period");
    expect(log).not.toContain("SECRET-LV-123");
    expect(log).not.toContain("fixture.jpg");
  }
});
