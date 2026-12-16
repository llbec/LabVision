import { test, expect } from "@playwright/test";
import { writeFile } from "node:fs/promises";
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
  await password.fill("wrong");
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
});
