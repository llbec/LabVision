import { test, expect } from "@playwright/test";
test("WebRTC decodes live video and switches to JPEG and back", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_RTC_DIR;
  test.skip(!dir, "Requires isolated SDK and local RTSP fixture");
  test.setTimeout(60000);
  await page.goto("/");
  await page.getByRole("button", { name: "设备管理", exact: true }).click();
  await page.screenshot({ type: "jpeg", path: dir + "/fixture.jpg" });
  await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
  await page.getByLabel("用户名").fill("test");
  await page.getByLabel("密码").fill("test");
  await page.getByRole("button", { name: "连接摄像头" }).click();
  try {
    const video = page.locator("video");
    await expect(video).toBeVisible({ timeout: 20000 });
    await expect(
      page.getByText(/WebRTC · H26[45] · .* · [1-9]\d* fps/),
    ).toBeVisible();
    if (process.env.LAB_PERSON_FIXTURE) {
      await page.getByRole("button", { name: "开启检测" }).click();
      await expect(page.getByText("未检测到人")).toBeVisible({
        timeout: 10000,
      });
    }
    const sample = () =>
      video.evaluate((el: HTMLVideoElement) => {
        const q = el.getVideoPlaybackQuality();
        return {
          time: performance.now(),
          frames: q.totalVideoFrames - q.droppedVideoFrames,
        };
      });
    const start = await sample();
    await expect
      .poll(async () => (await sample()).time - start.time, { timeout: 15000 })
      .toBeGreaterThan(10000);
    const end = await sample();
    const fps = ((end.frames - start.frames) * 1000) / (end.time - start.time);
    console.log(
      await page.locator(".preview small").first().innerText(),
      "average displayed fps",
      fps.toFixed(1),
    );
    expect(fps).toBeGreaterThan(0);
    const status = await (await request.get("/api/camera")).text();
    expect(status).not.toMatch(/rtsp:|test:test/);
    const mode = page.getByLabel("预览模式");
    await mode.selectOption("jpeg");
    await expect(page.getByAltText("摄像头实时画面")).toBeVisible();
    await page.route("**/whep", (route) => route.abort(), { times: 1 });
    await mode.selectOption("auto");
    await expect(page.getByText(/秒后重试/)).toBeVisible();
    await expect(page.getByAltText("摄像头实时画面")).toBeVisible();
    await expect(video).toBeVisible({ timeout: 20000 });
  } finally {
    await page.getByRole("button", { name: "断开连接" }).click();
  }
});
