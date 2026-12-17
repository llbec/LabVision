import { test, expect } from "@playwright/test";
import { createServer } from "node:http";
import { copyFile, readFile } from "node:fs/promises";

test("threshold, prompt, single-shot upload and stale result handling", async ({
  page,
  request,
}) => {
  const dir = process.env.LAB_VISION_FIXTURE_DIR;
  test.skip(!dir, "Requires isolated writable runtime with fake SDK and YOLO");
  const calls: any[] = [];
  let delay = 0,
    code = 200;
  const server = createServer(async (req, res) => {
    const parts = [];
    for await (const part of req) parts.push(part);
    const body = JSON.parse(Buffer.concat(parts).toString());
    calls.push({ body, auth: req.headers.authorization, url: req.url });
    if (code !== 200) {
      res.statusCode = code;
      res.end("rate limited");
      return;
    }
    if (calls.length === 4) {
      res.end("invalid");
      return;
    }
    const persons = JSON.parse(
      body.messages[1].content[1].text.replace(/^[^[]*/, ""),
    );
    const people = persons.map(({ id, bbox: [l, t, r, b] }) => {
      const x = Math.floor((l + r) / 2),
        y = Math.floor((t + b) / 2);
      return {
        id,
        left_hand: "worn",
        right_hand: id === 1 ? "bare" : "worn",
        status: id === 1 ? "bare" : "worn",
        hand_boxes: id === 1 ? [[x - 12, y - 10, x + 12, y + 10]] : [],
        reason: "测试返回",
        activity: "experiment",
        activity_reason: "操作器材",
      };
    });
    await new Promise((done) => setTimeout(done, delay));
    res.end(
      JSON.stringify({
        choices: [{ message: { content: JSON.stringify({ people }) } }],
        usage: { prompt_tokens: 123, completion_tokens: 42 },
      }),
    );
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as { port: number }).port;
  const headers = { "X-Lab-Vision": "camera" };
  const config = async () =>
    (await (await request.get("/api/vision/config")).json()).config;
  const camera = async () => await (await request.get("/api/camera")).json();
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true });
  try {
    await page.goto("/");
    await button("系统设置").click();
    await page.getByLabel("阈值百分比").fill("99");
    await button("视觉模型").click();
    await page
      .getByLabel("API Base URL")
      .fill("http://127.0.0.1:" + port + "/v1");
    await page.getByLabel("API Key", { exact: true }).fill("mock-secret");
    await page.getByLabel(/允许手动/).check();
    await button("提示词管理").click();
    await page.getByLabel("手套识别提示词").fill("验证提示词");
    await button("预警策略").click();
    await page.getByLabel("开启自动预警").check();
    await button("保存设置").click();
    await expect(page.getByText(/已保存。/)).toBeVisible();
    expect(
      await (await request.get("/api/vision/config")).text(),
    ).not.toContain("mock-secret");
    expect(await readFile(dir + "/config/vision.toml", "utf8")).not.toContain(
      "mock-secret",
    );
    await button("测试连接").click();
    await expect(page.getByText(/连接成功/)).toBeVisible();
    expect(calls[0].body.messages[0].content).toContain("验证提示词");
    expect(calls[0].url).toBe("/v1/chat/completions");
    expect(calls[0].auth).toBe("Bearer mock-secret");
    await button("提示词管理").click();
    await button("恢复默认提示词").click();
    await expect(page.getByLabel("手套识别提示词")).not.toHaveValue(
      "验证提示词",
    );
    await button("设备管理").click();
    await copyFile(
      process.env.LAB_PERSON_FIXTURE!,
      dir + "/device/fixture.jpg",
    );
    await page.getByLabel("预览模式").selectOption("jpeg");
    await page.getByLabel("设备 IPv4 地址").fill("127.0.0.1");
    await page.getByLabel("用户名").fill("test");
    await page.getByLabel("密码").fill("test");
    await button("连接摄像头").click();
    await button("开启检测").click();
    await button("实时监控").click();
    await expect(page.getByText("未检测到人")).toBeVisible({ timeout: 10000 });
    await expect(button("立即识别")).toBeDisabled();
    expect(
      (await request.post("/api/analysis/gloves", { headers })).status(),
    ).toBe(400);
    expect(calls.length).toBe(1);
    await button("分析设置").click();
    await expect(page.getByLabel("手套识别提示词")).toHaveValue("验证提示词");
    await button("恢复 40%").click();
    await button("保存设置").click();
    await expect(page.getByText(/已保存。/)).toBeVisible();
    await button("实时监控").click();
    await expect(button("立即识别")).toBeEnabled();
    await button("立即识别").click();
    await expect(page.getByText("人员 1 · 未佩戴")).toBeVisible();
    await expect(button("手套识别")).toHaveAttribute("aria-pressed", "true");
    await page.getByText("分析详情").click();
    await expect(page.getByText(/输入 123/)).toBeVisible();
    expect(calls.length).toBe(2);
    expect(calls[1].body.messages[1].content[0].image_url.url).toMatch(
      /^data:image\/jpeg;base64,/,
    );
    const result = (await camera()).gloves.result;
    expect(result.people[0].decision).toBe("violation");
    expect((await camera()).gloves.alert.pending).toBe(0);
    expect(result.people[0].hand_boxes.length).toBe(1);
    expect(
      (await request.get("/api/analysis/gloves/frame/" + result.id)).status(),
    ).toBe(200);
    code = 429;
    await button("立即识别").click();
    await expect(page.getByText(/服务限流/)).toBeVisible();
    code = 200;
    await button("立即识别").click();
    await expect(page.getByText(/响应不是 JSON/)).toBeVisible();
    delay = 900;
    await button("立即识别").click();
    await expect.poll(() => calls.length).toBe(5);
    expect(
      (await request.post("/api/analysis/gloves", { headers })).status(),
    ).toBe(409);
    await request.put("/api/analysis/roi", {
      headers,
      data: [0, 0, 10000, 2500],
    });
    await expect.poll(async () => (await camera()).analysis.count).toBe(0);
    await page.waitForTimeout(1100);
    expect((await camera()).gloves.result).toBeNull();
    expect(
      (await request.get("/api/analysis/gloves/frame/" + result.id)).status(),
    ).toBe(404);
  } finally {
    server.close();
    await request.delete("/api/camera", { headers });
    await request.put("/api/vision/config", {
      headers,
      data: {
        config: { ...(await config()), enabled: false, threshold: 40 },
        clear_key: true,
      },
    });
  }
});
