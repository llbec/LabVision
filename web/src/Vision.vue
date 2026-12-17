<script setup lang="ts">
import { ref, computed, onMounted } from "vue";
const panel = ref(0);
const tabs = ["人员检测", "视觉模型", "提示词管理", "预警策略"];
const defaults = () => ({
  enabled: false,
  trigger: 2,
  recovery: 3,
  absence_seconds: 15,
});
const fields = [
  ["trigger", "连续违规确认次数", 1, 100],
  ["recovery", "连续恢复确认次数", 1, 100],
  ["absence_seconds", "无人自动解除时间（秒）", 1, 3600],
] as const;
type Config = {
  alert: ReturnType<typeof defaults>;
  threshold: number;
  enabled: boolean;
  base_url: string;
  model: string;
  prompt: string;
  prompt_version: number;
  temperature: number;
  max_tokens: number;
  interval_seconds: number;
  input_price: number | null;
  output_price: number | null;
  timeout_seconds: number;
};
const cfg = ref<Config>(),
  saved = ref(""),
  preset = ref(""),
  key = ref(""),
  hasKey = ref(false),
  clearKey = ref(false),
  calls = ref(0),
  busy = ref(false),
  message = ref(""),
  failure = ref(false);
const dirty = computed(
  () =>
    JSON.stringify(cfg.value) !== saved.value || !!key.value || clearKey.value,
);
const headers = {
  "X-Lab-Vision": "camera",
  "Content-Type": "application/json",
};
function reveal(e: Event) {
  const target = e.target as HTMLElement;
  const panels = target.closest("fieldset")?.querySelectorAll(".panel");
  panels?.forEach((el, i) => {
    if (el.contains(target)) panel.value = i;
  });
}
async function load() {
  const response = await fetch("/api/vision/config", { cache: "no-store" });
  if (!response.ok) throw Error("配置读取失败");
  const data = await response.json();
  cfg.value = data.config;
  saved.value = JSON.stringify(data.config);
  preset.value = data.default_prompt;
  hasKey.value = data.has_key;
  calls.value = data.calls;
}
onMounted(() =>
  load().catch(() => {
    failure.value = true;
    message.value = "配置读取失败，请检查后台连接。";
  }),
);
async function submit(test = false) {
  if (!cfg.value || busy.value) return;
  busy.value = true;
  failure.value = false;
  message.value = test ? "正在发送空白测试图…" : "正在保存…";
  try {
    const r = await fetch(test ? "/api/vision/test" : "/api/vision/config", {
      method: test ? "POST" : "PUT",
      headers,
      body: test
        ? undefined
        : JSON.stringify({
            config: {
              ...cfg.value,
              input_price:
                typeof cfg.value.input_price === "number"
                  ? cfg.value.input_price
                  : null,
              output_price:
                typeof cfg.value.output_price === "number"
                  ? cfg.value.output_price
                  : null,
            },
            key: key.value,
            clear_key: clearKey.value,
          }),
      signal: AbortSignal.timeout(65000),
    });
    if (!r.ok) {
      failure.value = true;
      message.value = (await r.text()).slice(0, 160) || "操作失败";
      return;
    }
    if (test) {
      message.value = "连接成功，模型已返回有效的空白图识别结果。";
      return;
    }
    key.value = "";
    clearKey.value = false;
    await load();
    message.value = "已保存。人员阈值从下一帧生效，提示词用于下一次识别。";
  } catch {
    failure.value = true;
    message.value = "请求未确认，请检查连接后重新打开设置。";
  } finally {
    busy.value = false;
  }
}
</script>
<template>
  <form v-if="cfg" @submit.prevent="submit()">
    <div class="tabs">
      <button
        type="button"
        v-for="(label, i) in tabs"
        :key="label"
        :aria-pressed="panel === i"
        @click="panel = i"
      >
        {{ label }}
      </button>
    </div>
    <fieldset @invalid.capture="reveal" :disabled="busy">
      <div class="panel" v-show="panel === 0">
        <h2>本地人员检测</h2>
        <label for="sensitivity"
          >人员置信度阈值 <b>{{ cfg.threshold }}%</b></label
        >
        <div class="row">
          <input
            type="range"
            min="1"
            max="99"
            id="sensitivity"
            v-model.number="cfg.threshold"
          /><input
            type="number"
            aria-label="阈值百分比"
            min="1"
            max="99"
            required
            v-model.number="cfg.threshold"
          /><button type="button" @click="cfg.threshold = 40">恢复 40%</button>
        </div>
        <p>
          低于阈值的人员不计入人数，也不送检。调低可减少漏检，调高可减少误检。无需配置云端即可保存。
        </p>
      </div>
      <div class="panel" v-show="panel === 1">
        <h2>视觉模型</h2>
        <label class="toggle"
          ><input
            type="checkbox"
            v-model="cfg.enabled"
          />允许手动或持续发送检测区域到下方模型服务</label
        >
        <p>
          默认关闭。启用前请确认有权发送现场图片，并核对服务地址、地域和图片留存规则。未设置区域时会发送全画面。
        </p>
        <label
          >API Base URL<input
            v-model.trim="cfg.base_url"
            type="url"
            required
            maxlength="512"
        /></label>
        <p>
          使用 OpenAI 兼容接口。填写百炼对应地域的地址，末尾不含
          /chat/completions。
        </p>
        <div class="cols">
          <label
            >模型名称<input required v-model.trim="cfg.model" maxlength="128"
          /></label>
          <label
            >API Key<input
              type="password"
              autocomplete="new-password"
              :disabled="clearKey"
              v-model="key"
              :placeholder="
                hasKey
                  ? '已配置，留空保留'
                  : '输入密钥或设置 LAB_VISION_API_KEY'
              "
          /></label>
        </div>
        <label v-if="hasKey" class="toggle"
          ><input
            type="checkbox"
            v-model="clearKey"
            @change="key = ''"
          />清除当前密钥（需同时关闭云端识别）</label
        >
        <p>页面输入的密钥仅保留到服务退出。变更服务地址需重新输入密钥。</p>
        <label
          >抽帧间隔（秒）<input
            type="number"
            v-model.number="cfg.interval_seconds"
            required
            min="1"
            max="300"
        /></label>
        <p>
          默认 5 秒，范围 1–300
          秒。需在摄像头页单独开启。关闭网页后仍会按需调用，可能产生费用。
        </p>
        <details>
          <summary>高级参数</summary>
          <div class="cols">
            <label
              >请求超时（秒）<input
                type="number"
                v-model.number="cfg.timeout_seconds"
                required
                min="3"
                max="60"
            /></label>
            <label
              >最大输出 Token<input
                type="number"
                min="128"
                max="8192"
                required
                v-model.number="cfg.max_tokens"
            /></label>
            <label
              >Temperature<input
                type="number"
                v-model.number="cfg.temperature"
                min="0"
                max="1"
                step="0.1"
                required
            /></label>
          </div>
          <div class="cols">
            <label
              >输入单价（元 / 百万 Token）<input
                type="number"
                v-model.number="cfg.input_price"
                min="0"
                max="1000000"
                step="any"
                placeholder="可选"
            /></label>
            <label
              >输出单价（元 / 百万 Token）<input
                type="number"
                v-model.number="cfg.output_price"
                min="0"
                max="1000000"
                step="any"
                placeholder="可选"
            /></label>
          </div>
          <p>
            选填两项后按服务返回的用量估算费用，不计阶梯价、免费额度和缓存折扣。实际金额以服务商账单为准。
          </p>
        </details>
      </div>
      <div class="panel" v-show="panel === 2">
        <div class="row">
          <h2>手套识别提示词 · v{{ cfg.prompt_version }}</h2>
          <button type="button" @click="cfg.prompt = preset">
            恢复默认提示词
          </button>
        </div>
        <textarea
          aria-label="手套识别提示词"
          @keydown.ctrl.enter.prevent="submit()"
          @keydown.meta.enter.prevent="submit()"
          v-model="cfg.prompt"
          maxlength="4000"
          rows="7"
          required
        ></textarea>
        <p>
          {{ cfg.prompt.length }} / 4000　Ctrl / ⌘ + Enter
          保存设置。可补充手套颜色、材质和现场判断依据。人员编号、坐标规范和
          JSON 输出格式由服务自动附加。
        </p>
      </div>
      <div class="panel" v-show="panel === 3">
        <div class="row">
          <h2>自动预警</h2>
          <button type="button" @click="cfg.alert = defaults()">
            恢复默认策略
          </button>
        </div>
        <label class="toggle"
          ><input
            type="checkbox"
            v-model="cfg.alert.enabled"
          />开启自动预警</label
        >
        <p>
          仅持续分析参与预警，立即识别用于核对。关闭预警会结束当前事件。当前版本不会自动播报。
        </p>
        <div class="rules">
          <label v-for="[key, label, min, max] in fields" :key="key"
            >{{ label }}
            <input
              required
              type="number"
              :min="min"
              :max="max"
              v-model.number="cfg.alert[key]"
            />
          </label>
        </div>
        <p>
          当前抽帧间隔为
          {{ cfg.interval_seconds }}
          秒，可在视觉模型中修改。连续违规确认次数按不同的送检帧累计。
        </p>
        <h2>违规规则</h2>
        <p>
          裸手仅操作电脑时豁免，同时操作实验器材时不豁免。多人分别判断，任一人明确违规即累计一次。待复核或断流会中断连续计数，保留已有预警。
        </p>
      </div>
      <div class="bar">
        <p>
          本次服务启动后已发起
          {{ calls }} 次现场识别。测试连接仅发送空白图，也可能计费。
        </p>
        <div class="row">
          <button
            type="button"
            :disabled="dirty || !hasKey"
            @click="submit(true)"
          >
            测试连接</button
          ><button type="submit" class="save">保存设置</button
          ><small>{{ dirty ? "有未保存的修改" : "已同步" }}</small>
        </div>
      </div>
    </fieldset>
  </form>
  <p class="notice" :class="{ failure }" aria-live="polite">{{ message }}</p>
</template>
<style scoped>
form,
.notice {
  max-width: 880px;
  margin: auto;
}
fieldset {
  border: 0;
  padding: 0;
  margin: 0;
  min-width: 0;
}
.panel,
.bar {
  border: 1px solid #dce7e5;
  border-radius: 14px;
  padding: 22px;
  background: white;
  margin-bottom: 14px;
}
h2 {
  margin: 0;
  font-size: 17px;
}
label {
  display: grid;
  gap: 7px;
  color: #25443f;
  margin-top: 16px;
}
.toggle,
.row {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
.row h2 {
  margin-right: auto;
}
.cols {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 225px), 1fr));
  gap: 12px;
}
input,
textarea,
button {
  font: inherit;
  font-size: 14px;
  border-radius: 7px;
  border: 1px solid #cbdad8;
  padding: 10px;
  min-width: 0;
  accent-color: #235cc7;
  color: #183e38;
  background: white;
}
input[type="range"] {
  flex: 1;
  padding: 0;
  min-width: 100px;
}
input[type="number"] {
  max-width: 110px;
}
input[type="checkbox"] {
  width: 17px;
  height: 17px;
}
textarea {
  margin-top: 14px;
  line-height: 1.7;
  width: 100%;
  resize: vertical;
}
button,
summary {
  cursor: pointer;
}
button:disabled {
  opacity: 0.5;
  cursor: default;
}
.save {
  background: #235cc7;
  color: white;
  border-color: #235cc7;
}
p,
summary {
  font-size: 13px;
  color: #627580;
  line-height: 1.7;
}
.notice {
  color: #235cc7;
  font-size: 14px;
  padding-bottom: 20px;
}
.failure {
  color: #b13727;
}
.tabs {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}
.tabs button[aria-pressed="true"] {
  background: #235cc7;
  color: white;
}
.rules {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 14px;
}
.rules label {
  display: grid;
}
</style>
