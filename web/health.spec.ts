import { test, expect } from "@playwright/test";
test("health, outage, recovery and narrow view", async ({ page, request }) => {
  const health = await request.get("/api/health");
  expect(health.ok()).toBeTruthy();
  expect(await health.json()).toMatchObject({
    status: "ok",
    version: "0.5.1.2",
    uptime_seconds: expect.any(Number),
  });
  await page.goto("/");
  await page.getByRole("button", { name: "系统状态" }).click();
  await expect(page.getByText("服务运行正常")).toBeVisible();
  await expect(page.getByText(/正常 2/)).toBeVisible({ timeout: 8000 });
  await page.route("**/api/health", (route) => route.abort());
  await page.getByText("立即检查").click();
  await expect(page.getByText("服务连接异常")).toBeVisible();
  await page.unroute("**/api/health");
  await page.getByText("立即检查").click();
  await expect(page.getByText("服务运行正常")).toBeVisible();
  await page.setViewportSize({ width: 375, height: 812 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(
    375,
  );
});
