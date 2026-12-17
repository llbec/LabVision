<script setup lang="ts">
import { ref, onMounted, onUnmounted } from "vue";
import { ElButton } from "element-plus";
import "element-plus/es/components/button/style/css";
import { Refresh, Monitor, Timer, Odometer } from "@element-plus/icons-vue";
import Camera from "./Camera.vue";
import Vision from "./Vision.vue";
const tab = ref("camera");
type Health = {
  version: string;
  platform: string;
  arch: string;
  uptime_seconds: number;
};
const info = ref<Health>();
const busy = ref(false);
const samples = ref<(number | null)[]>([]);
const checked = ref("");
let timer: number;
const duration = (s: number) =>
  [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60]
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
async function check() {
  if (busy.value) return;
  busy.value = true;
  const start = performance.now();
  let ms: number | null = null;
  try {
    const r = await fetch("/api/health", {
      signal: AbortSignal.timeout(3000),
      cache: "no-store",
    });
    if (!r.ok) throw Error();
    const data = await r.json();
    if (
      data.status !== "ok" ||
      !Number.isInteger(data.uptime_seconds) ||
      !data.version ||
      !data.platform ||
      !data.arch
    )
      throw Error();
    ms = Math.round(performance.now() - start);
    info.value = data;
  } catch {
    info.value = undefined;
  }
  checked.value = new Date().toLocaleTimeString("zh-CN", { hour12: false });
  samples.value = [...samples.value.slice(-39), ms];
  busy.value = false;
}
onMounted(() => {
  check();
  timer = window.setInterval(check, 5000);
});
onUnmounted(() => clearInterval(timer));
</script>

<template>
  <header>
    <div>
      <svg width="34" height="34" viewBox="0 0 34 34" fill="none">
        <rect width="34" height="34" rx="10" fill="#147466" />
        <path
          d="M5 17Q17 1 29 17Q17 33 5 17Z"
          stroke="white"
          stroke-width="2"
        />
        <circle cx="17" cy="17" r="4" fill="white" />
      </svg>
      <strong>LabVision</strong>
      <code v-if="info">v{{ info.version }}</code>
    </div>
  </header>
  <main>
    <nav>
      <button :aria-pressed="tab === 'camera'" @click="tab = 'camera'">
        摄像头接入</button
      ><button :aria-pressed="tab === 'health'" @click="tab = 'health'">
        服务概览
      </button>
      <button :aria-pressed="tab === 'vision'" @click="tab = 'vision'">
        系统设置
      </button>
    </nav>
    <Camera v-if="tab === 'camera'" @settings="tab = 'vision'" /><Vision
      v-else-if="tab === 'vision'"
    />
    <template v-else>
      <section>
        <h1>服务概览</h1>
        <ElButton :icon="Refresh" :loading="busy" @click="check"
          >立即检查</ElButton
        >
      </section>
      <article :class="{ error: !info && checked }">
        <div aria-live="polite">
          <b>{{
            info ? "服务运行正常" : checked ? "服务连接异常" : "正在连接服务"
          }}</b>
          <p>
            {{
              info
                ? "管理后台已连接至业务服务"
                : checked
                  ? "请检查服务进程与网络连接，系统将自动重试。"
                  : "正在检查业务服务状态…"
            }}
          </p>
        </div>
        <svg
          width="240"
          height="68"
          viewBox="0 0 240 68"
          fill="none"
          aria-hidden="true"
        >
          <path
            :d="
              info
                ? 'M0 36H72L83 21L99 59L117 5L133 47L144 36H230'
                : 'M0 36H230'
            "
            stroke="currentColor"
            stroke-width="3"
          />
          <circle cx="230" cy="36" r="6" fill="currentColor" />
        </svg>
      </article>
      <div class="grid">
        <div>
          <label><Timer />持续运行时间</label
          ><strong>{{ info ? duration(info.uptime_seconds) : "—" }}</strong>
        </div>
        <div>
          <label><Odometer />接口响应时间</label
          ><strong>{{ info ? samples.at(-1) + " ms" : "—" }}</strong>
        </div>
        <div>
          <label><Monitor />运行平台</label
          ><strong>{{ info ? info.platform + " / " + info.arch : "—" }}</strong>
        </div>
      </div>
      <aside>
        <section>
          <h2>健康检查记录</h2>
          <small>每 5 秒检查一次</small>
        </section>
        <div class="bars">
          <i
            v-for="n in 40"
            :key="n"
            :class="{
              up: typeof samples[n - 1] === 'number',
              down: samples[n - 1] === null,
            }"
            :title="
              samples[n - 1] === undefined
                ? '暂无记录'
                : samples[n - 1] === null
                  ? '异常'
                  : samples[n - 1] + ' ms'
            "
          ></i>
        </div>
        <section>
          <small
            >正常 {{ samples.filter((s) => s !== null).length }}　异常
            {{ samples.filter((s) => s === null).length }}</small
          ><small>最近检查 {{ checked || "—" }}</small>
        </section>
      </aside>
      <footer>GET /api/health　·　仅显示本页最近 40 次检查结果</footer>
    </template>
  </main>
</template>
<style>
nav {
  flex-wrap: wrap;
  display: flex;
  gap: 24px;
  border-bottom: 1px solid #dfe7e9;
  margin-bottom: 22px;
}
nav button {
  background: none;
  font: inherit;
  font-weight: 600;
  color: #627580;
  border: 0;
  border-bottom: 3px solid transparent;
  padding: 0 2px 12px;
  cursor: pointer;
}
nav button[aria-pressed="true"] {
  border-color: #147466;
  color: #147466;
}
* {
  box-sizing: border-box;
}
body {
  font:
    15px system-ui,
    sans-serif;
  background: #f4f7f8;
  color: #162e36;
}
header {
  background: white;
  border-bottom: 1px solid #dfe7e9;
}
header div,
main {
  width: min(1050px, 92%);
  margin: auto;
}
header div,
section,
article,
label,
.bars {
  display: flex;
  align-items: center;
  gap: 10px;
}
header div {
  height: 72px;
  font-size: 21px;
}
code {
  margin-left: auto;
  font-size: 14px;
  color: #147466;
  background: #eef8f5;
  padding: 5px 10px;
  border-radius: 6px;
}
main {
  padding: 28px 0;
}
section,
article {
  justify-content: space-between;
}
h1 {
  font-size: 26px;
}
h2 {
  font-size: 17px;
  margin: 0;
}
article,
.grid div,
aside {
  border-radius: 16px;
  padding: 26px;
  background: white;
  border: 1px solid #e0e8ea;
}
article {
  background: linear-gradient(110deg, #103638, #11685e);
  color: #76f4c8;
  padding: 35px 30px;
}
article.error {
  background: #803639;
  color: #ffd3c3;
}
b {
  font-size: 23px;
  color: white;
}
b:before {
  content: "●";
  color: currentColor;
  font-size: 14px;
  margin-right: 12px;
}
p {
  color: #fffe;
  margin: 8px 0 0;
}
.grid {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 16px;
  margin: 18px 0;
}
label,
small,
footer {
  font-size: 14px;
  color: #627580;
}
label svg {
  width: 19px;
  color: #147466;
}
.grid strong {
  display: block;
  margin-top: 14px;
  font: 600 21px monospace;
}
.bars {
  gap: 4px;
  margin: 27px 0 14px;
}
i {
  height: 34px;
  background: #edf1f2;
  flex: 1;
  border-radius: 4px;
}
.up {
  background: #20a080;
}
.down {
  background: #df6565;
}
footer {
  font-size: 12px;
  margin-top: 18px;
}
@media (max-width: 750px) {
  article svg {
    display: none;
  }
  .grid {
    grid-template-columns: 1fr;
    gap: 8px;
  }
  .grid div {
    display: flex;
    justify-content: space-between;
    padding: 18px;
  }
  .grid strong {
    margin: 0;
    font-size: 16px;
  }
  aside {
    padding: 16px;
  }
  small {
    font-size: 12px;
  }
  .bars {
    gap: 2px;
  }
  main {
    padding: 10px 0;
  }
}
</style>
