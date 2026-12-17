import { test, expect } from "@playwright/test";
import { createServer } from "node:http";
import { copyFile, writeFile } from "node:fs/promises";
test("continuous analysis gates, recovers and invalidates late responses", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_VISION_FIXTURE_DIR;
  test.skip(!dir, "Requires isolated runtime with simulated SDK and YOLO");
  test.setTimeout(60000);
  let activity = "experiment";
  let active = 0,
    peak = 0,
    delay = 0,
    fail = true;
  const sent: number[] = [];
  const server = createServer(async (req, res) => {
    const parts = [];
    for await (const p of req) parts.push(p);
    const body = JSON.parse(Buffer.concat(parts).toString());
    const persons = JSON.parse(
      body.messages[1].content[1].text.replace(/^[^[]*/, ""),
    );
    active++;
    peak = Math.max(peak, active);
    sent.push(Date.now());
    res.on("close", () => active--);
    if (fail) {
      fail = false;
      res.statusCode = 429;
      res.end();
      return;
    }
    const people = persons.map(({ id, bbox: [l, t, r, b] }) => {
      const x = Math.floor((l + r) / 2),
        y = Math.floor((t + b) / 2);
      return {
        id,
        left_hand: "worn",
        right_hand: id === 1 ? "bare" : "worn",
        status: id === 1 ? "bare" : "worn",
        hand_boxes: id === 1 ? [[x - 12, y - 10, x + 12, y + 10]] : [],
        reason: "模拟",
        activity,
        activity_reason:
          activity === "computer" ? "正在操作键盘" : "操作实验器具",
      };
    });
    await new Promise((done) => setTimeout(done, delay));
    res.end(
      JSON.stringify({
        choices: [{ message: { content: JSON.stringify({ people }) } }],
        usage: { prompt_tokens: 100, completion_tokens: 20 },
      }),
    );
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as { port: number }).port;
  const headers = { "X-Lab-Vision": "camera" };
  const api = "/api/analysis/gloves/continuous";
  const camera = async () => await (await request.get("/api/camera")).json();
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true });
  const photo = dir + "/device/fixture.jpg";
  const people = () => copyFile(process.env.LAB_PERSON_FIXTURE!, photo);
  const empty = () => copyFile(dir + "/empty.jpg", photo);
  try {
    await page.goto("/");
    await page.screenshot({ type: "jpeg", path: dir + "/empty.jpg" });
    await empty();
    await button("系统设置").click();
    await button("视觉模型").click();
    await page.getByLabel(/允许手动/).check();
    await page
      .getByLabel("API Base URL")
      .fill("http://127.0.0.1:" + port + "/v1");
    await page.getByLabel("API Key", { exact: true }).fill("mock-test");
    await page.getByLabel("抽帧间隔（秒）").fill("1");
    await page.getByText("高级参数").click();
    await page.getByLabel("输入单价（元 / 百万 Token）").fill("1");
    await page.getByLabel("输出单价（元 / 百万 Token）").fill("5");
    await page.getByLabel("请求超时（秒）").fill("3");
    await button("预警策略").click();
    await page.getByLabel("开启自动预警").check();
    await button("保存设置").click();
    await expect(page.getByText(/已保存。/)).toBeVisible();
    await button("设备管理").click();
    await page.getByLabel("预览模式").selectOption("jpeg");
    await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
    await page.getByLabel("用户名").fill("test");
    await page.getByLabel("密码").fill("test");
    await button("连接摄像头").click();
    await button("开启检测").click();
    await button("实时监控").click();
    await expect(page.getByText("未检测到人")).toBeVisible({ timeout: 10000 });
    expect((await camera()).gloves.continuous).toBe(false);
    expect((await request.post(api)).status()).toBe(403);
    await button("开启持续分析").click();
    await expect(
      page.locator(".ongoing").getByText("等待人员进入"),
    ).toBeVisible();
    await page.waitForTimeout(1200);
    expect(sent).toHaveLength(0);
    await people();
    await expect(page.getByText(/服务限流/)).toBeVisible();
    await expect(page.getByText(/人员 1 · 未佩戴/)).toBeVisible({
      timeout: 8000,
    });
    await button("系统状态").click();
    await expect(page.getByText(/估算费用/)).toBeVisible();
    expect(sent[1] - sent[0]).toBeGreaterThanOrEqual(1900);
    const initial = (await camera()).gloves.result;
    delay = 1600;
    await page.goto("about:blank");
    await expect.poll(() => sent.length).toBeGreaterThanOrEqual(3);
    await expect
      .poll(async () => (await camera()).gloves.stats.success)
      .toBeGreaterThanOrEqual(2);
    expect((await camera()).gloves.result.frame.frame_id).toBeGreaterThan(
      initial.frame.frame_id,
    );
    expect(sent[2] - sent[1]).toBeGreaterThanOrEqual(950);
    expect((await camera()).gloves.alert).toMatchObject({
      active: true,
      id: 1,
    });
    await empty();
    await expect.poll(async () => (await camera()).analysis.count).toBe(0);
    await expect.poll(async () => (await camera()).gloves.result).toBeNull();
    const before = sent.length;
    await page.waitForTimeout(1600);
    expect(sent.length).toBe(before);
    delay = 3800;
    await people();
    await expect
      .poll(async () => (await camera()).gloves.error, { timeout: 7000 })
      .toContain("超时");
    delay = 0;
    await expect
      .poll(async () => !!(await camera()).gloves.result, { timeout: 8000 })
      .toBe(true);
    await writeFile(dir + "/device/crash", "1");
    await expect.poll(async () => (await camera()).status).not.toBe("online");
    expect((await camera()).gloves.result).toBeNull();
    await expect
      .poll(async () => !!(await camera()).gloves.result, { timeout: 10000 })
      .toBe(true);
    await page.goto("/");
    await expect(button("停止持续分析")).toBeVisible();
    await expect(page.getByText(/未佩戴手套预警 #1/)).toBeVisible();
    for (const [width, height] of [
      [1366, 768],
      [1920, 1080],
    ]) {
      await page.setViewportSize({ width, height });
      await expect(page.locator(".banner")).toBeInViewport({ ratio: 1 });
      await expect(page.locator(".shot").first()).toBeInViewport({ ratio: 1 });
      if (process.env.LAB_MONITOR_CAPTURE)
        await page.screenshot({ path: dir + "/monitor-" + width + ".png" });
    }
    activity = "computer";
    await expect(page.getByText("豁免", { exact: true })).toBeVisible();
    await expect
      .poll(async () => (await camera()).gloves.alert.active, { timeout: 8000 })
      .toBe(false);
    activity = "experiment";
    await expect(page.getByText(/未佩戴手套预警 #2/)).toBeVisible({
      timeout: 8000,
    });
    delay = 1400;
    const n = sent.length;
    await expect.poll(() => sent.length).toBeGreaterThan(n);
    await button("停止持续分析").click();
    await expect
      .poll(async () => (await camera()).gloves.continuous)
      .toBe(false);
    await page.waitForTimeout(1700);
    const end = await camera();
    expect(end.gloves.result).toBeNull();
    expect(end.gloves.stats.discarded).toBeGreaterThan(0);
    expect(end.gloves.stats.failed).toBeGreaterThanOrEqual(2);
    expect(end.analysis.state).toBe("running");
    expect(peak).toBe(1);
  } finally {
    await request.delete("/api/camera", { headers });
    server.close();
  }
});
