<script setup lang="ts">
import PoseView from "./PoseView.vue";
import Inspection from "./Inspection.vue";
import AlertPanel, { type AlertState } from "./AlertPanel.vue";
import { watch, ref, onMounted, onUnmounted, computed } from "vue";
import { ElButton } from "element-plus";
import { VideoCamera, Microphone } from "@element-plus/icons-vue";

import { usePreview } from "./preview";
const { video, endpoint, mode, live, details } = usePreview();
const ip = ref(""),
  username = ref(""),
  password = ref(""),
  port = ref(3000),
  channel = ref(1);
const state = ref("loading"),
  frame = ref(""),
  meta = ref(""),
  error = ref(""),
  busy = ref(false);
const talk = ref("idle"),
  target = ref("device"),
  posting = ref(false),
  talkError = ref("");
const sending = computed(
  () => posting.value || ["queued", "sending"].includes(talk.value),
);
const talkMessage: Record<string, string> = {
  idle: "仅在点击试播后向现场发送语音。",
  queued: "正在打开对讲通道…",
  sending: "正在发送语音，请留意现场扬声器。",
  sent: "语音已发送，请在现场确认是否清晰完整。",
  unsupported: "当前 SDK 缺少对讲接口，请检查设备运行库。",
  invalid_audio: "提示音缺失或格式不符，请检查 device/gloves.wav。",
  start_failed: "打开对讲失败，请检查权限、通道占用和对讲目标。",
  input_failed: "音频发送失败，请检查设备支持的音频格式。",
  stop_failed: "释放对讲通道失败，请断开设备后重新连接。",
  cancelled: "试播已取消。",
};
async function play() {
  if (state.value !== "online" || sending.value) return;
  posting.value = true;
  talkError.value = "";
  try {
    const r = await fetch("/api/camera/talk", {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Lab-Vision": "camera" },
      body: JSON.stringify(target.value),
      signal: AbortSignal.timeout(3000),
    });
    if (!r.ok) talkError.value = "设备不在线或正在试播，请检查当前连接。";
    else talk.value = "queued";
  } catch {
    talkError.value = "请求未确认，请先核对现场是否已播报。";
  } finally {
    posting.value = false;
  }
}
import {
  useOverlay,
  full,
  type Analysis,
  type Rect,
  type Finding,
  labelsByStatus,
} from "./overlay";
const analysis = ref<Analysis>({ state: "off" });
defineEmits(["settings", "device"]);
const props = defineProps<{ page: string }>();
const screen = ref<HTMLElement>();
watch(
  () => props.page,
  () => {
    cancel();
    selectView("live");
  },
);
async function fullscreen() {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await screen.value?.requestFullscreen();
  } catch {
    analysisError.value = "当前浏览器无法全屏";
  }
}
const issue = computed(() =>
  !online.value
    ? "设备未就绪"
    : analysis.value.state !== "running"
      ? "等待本地检测"
      : report.value.error
        ? "识别异常"
        : "",
);

type Report = {
  alert?: AlertState;
  continuous?: boolean;
  interval_seconds?: number;
  next_seconds?: number;
  stats?: {
    calls: number;
    success: number;
    failed: number;
    discarded: number;
    input_tokens: number;
    output_tokens: number;
    usage_samples: number;
    average_ms: number;
    last_ms: number;
    priced_samples: number;
    estimated_yuan: number;
  };
  enabled: boolean;
  threshold: number;
  busy: boolean;
  error?: string;
  result?: {
    id: number;
    frame: Analysis;
    model: string;
    prompt_version: number;
    usage: { input: number | null; output: number | null };
    people: Finding[];
    elapsed_ms: number;
  };
};
const report = ref<Report>({ enabled: false, threshold: 40, busy: false }),
  gloveView = ref(false),
  submitting = ref(false),
  requestError = ref("");
const switching = ref(false);
const stats = computed(() => report.value.stats);
const progress = computed(() => {
  const r = report.value;
  if (state.value === "unavailable") return "无法确认后台状态，请检查服务连接";
  if (!online.value) return "设备离线，等待恢复";
  if (analysis.value.state !== "running") return "等待本地检测恢复";
  if (!analysis.value.count) return "等待人员进入";
  if (r.busy) return "正在识别";
  if (r.error) return "识别异常，" + r.next_seconds + " 秒后重试";
  return r.next_seconds
    ? "下次送检约 " + r.next_seconds + " 秒后"
    : "等待最新检测帧";
});
async function toggleContinuous() {
  if (switching.value) return;
  const stop = report.value.continuous;
  switching.value = true;
  requestError.value = "";
  try {
    const response = await fetch("/api/analysis/gloves/continuous", {
      method: stop ? "DELETE" : "POST",
      headers: { "X-Lab-Vision": "camera" },
      signal: AbortSignal.timeout(4000),
    });
    if (!response.ok) {
      requestError.value = await response.text();
      return;
    }
    pending = false;
    report.value = {
      ...report.value,
      continuous: !stop,
      result: undefined,
      busy: false,
      error: undefined,
    };
    gloveView.value = false;
  } catch {
    requestError.value = "未确认持续分析状态，请核对后台连接。";
  } finally {
    update++;
    switching.value = false;
  }
}
const result = computed(() => report.value.result);
const displayed = computed(() =>
  gloveView.value && result.value
    ? {
        ...result.value.frame,
        glovesId: result.value.id,
        findings: result.value.people,
      }
    : analysis.value,
);
const hands = ref(false);
const compare = ref(false);
let pending = false;
function selectView(view: string) {
  compare.value = view === "yoloe";
  hands.value = view === "hands" || compare.value;
  gloveView.value = view === "gloves";
  exact.value = view === "detect" || view === "gloves";
}
async function recognize() {
  if (submitting.value || report.value.busy) return;
  submitting.value = true;
  requestError.value = "";
  try {
    const response = await fetch("/api/analysis/gloves", {
      method: "POST",
      headers: { "X-Lab-Vision": "camera" },
      signal: AbortSignal.timeout(4000),
    });
    if (!response.ok) {
      requestError.value = await response.text();
      return;
    }
    report.value = {
      ...report.value,
      result: undefined,
      busy: true,
      error: undefined,
    };
    pending = true;
  } catch {
    requestError.value = "请求状态未知，请检查连接。";
  } finally {
    update++;
    submitting.value = false;
  }
}
const online = computed(() => state.value === "online" && !busy.value);
const {
  canvas,
  photo,
  exact,
  boxes,
  editing,
  draft,
  valid,
  cancel,
  cropped,
  region,
  shown,
  draw,
  down,
  move,
  up,
} = useOverlay(displayed, online, video, live);
let update = 0;
async function saveRegion(roi: Rect) {
  if (changing.value) return;
  changing.value = true;
  analysisError.value = "";
  try {
    const r = await fetch("/api/analysis/roi", {
      method: "PUT",
      headers: { "X-Lab-Vision": "camera", "Content-Type": "application/json" },
      body: JSON.stringify(roi),
      signal: AbortSignal.timeout(3000),
    });
    if (!r.ok) throw Error();
    analysis.value = { state: enabled.value ? "waiting" : "off", roi };
    cancel();
  } catch {
    analysisError.value = "区域未确认，请检查连接后重试。";
  } finally {
    update++;
    changing.value = false;
  }
}
const changing = ref(false),
  analysisError = ref("");
const enabled = computed(() => analysis.value.state !== "off");
watch(enabled, (on) => {
  if (!on) hands.value = false;
});
const detectionLabels: Record<string, string> = {
  off: "未开启",
  loading: "正在加载模型",
  waiting: "等待实时画面",
  running: "检测中",
  missing_model: "找不到 ai/yolo11n.onnx",
  missing_runtime: "缺少 ONNX Runtime 运行库",
  worker_error: "检测进程启动失败",
  vc_runtime: "请安装或修复 Microsoft Visual C++ v14 x64 运行库",
  runtime_error: "ONNX Runtime 初始化失败，请查看日志或运行 --check-ai",
  model_error: "无法加载 ai/yolo11n.onnx，请检查文件完整性及读取权限",
  load_error: "检测进程未就绪，请查看日志中的退出码",
  inference_error: "推理失败",
  timeout: "推理超时",
  failed: "任务已退出，请停止后重新开启",
};
async function toggleAnalysis() {
  if (changing.value) return;
  changing.value = true;
  analysisError.value = "";
  try {
    const response = await fetch("/api/analysis", {
      method: enabled.value ? "DELETE" : "POST",
      headers: { "X-Lab-Vision": "camera" },
      signal: AbortSignal.timeout(3000),
    });
    if (!response.ok) throw Error();
    analysis.value = {
      state: enabled.value ? "off" : "loading",
      roi: region.value,
    };
  } catch {
    analysisError.value = "无法更新检测状态，请检查设备和服务连接。";
  } finally {
    update++;
    changing.value = false;
  }
}
const lastIssue = ref("");
const messages: Record<string, string> = {
  loading: "正在检查连接",
  idle: "未连接",
  connecting: "正在连接摄像头",
  stopping: "正在释放连接",
  online: "在线",
  auth_failed: "登录失败，请检查用户名和密码",
  locked: "设备账号已锁定，请先解除锁定",
  port_error: "设备通信端口错误",
  login_failed: "登录失败，请检查设备设置",
  logging_in: "正在登录设备",
  starting_stream: "登录成功，正在连接视频通道",
  waiting_frame: "已建立视频连接，正在等待首帧",
  checking: "正在确认设备进程状态",
  login_timeout: "SDK 登录超时（-300），请确认使用厂商 SDK 端口",
  network_error: "SDK 网络连接失败（-304），请核对设备 IP、端口和网络连通性",
  stream_timeout: "登录成功，等待视频头超时（-307）",
  frame_timeout: "视频连接已建立，但未收到新画面",
  worker_timeout: "设备进程响应超时，请检查 SDK 运行环境",
  stream_error: "登录成功，取流失败（-308），请检查通道和预览权限",
  decode_error: "无法解码画面，请检查视频格式与解码库",
  sdk_error: "SDK 加载或初始化失败，请检查设备运行库",
  worker_missing: "设备程序不可用，请检查运行包",
  worker_error: "设备进程异常，正在重启",
  unavailable: "无法连接业务服务",
};
const active = computed(() =>
  [
    "connecting",
    "online",
    "logging_in",
    "starting_stream",
    "waiting_frame",
    "checking",
    "login_timeout",
    "network_error",
    "stream_timeout",
    "frame_timeout",
    "worker_timeout",
    "stream_error",
    "worker_error",
    "stopping",
  ].includes(state.value),
);
let timer: number,
  revision = 0;
function clear() {
  if (frame.value) URL.revokeObjectURL(frame.value);
  frame.value = "";
  meta.value = "";
}
async function poll() {
  const stamp = update;
  const id = revision;
  try {
    const r = await fetch("/api/camera", {
      cache: "no-store",
      signal: AbortSignal.timeout(2500),
    });
    if (!r.ok) throw Error();
    const data = await r.json();
    if (id !== revision) return;
    state.value = data.status;
    endpoint.value =
      ["camera", "device"].includes(props.page) && data.status === "online"
        ? data.whep || ""
        : "";
    talk.value = data.talk;
    if (!changing.value && stamp === update) {
      analysis.value = data.analysis ?? { state: "off" };
      if (data.gloves && !submitting.value && !switching.value) {
        report.value = data.gloves;
        if (!report.value.result) gloveView.value = false;
        if (pending && !report.value.busy) {
          pending = false;
          if (
            report.value.result &&
            !hands.value &&
            !editing.value &&
            props.page === "camera"
          )
            selectView("gloves");
        }
      }
    }
    if (state.value !== "online") talkError.value = "";
    if (
      [
        "network_error",
        "login_timeout",
        "stream_timeout",
        "frame_timeout",
        "worker_timeout",
        "stream_error",
        "worker_error",
      ].includes(data.status)
    )
      lastIssue.value = messages[data.status];
    if (!active.value || data.status === "online") lastIssue.value = "";
    if (state.value !== "online") {
      clear();
      return;
    }
    if (live.value || !["camera", "device"].includes(props.page)) {
      clear();
      return;
    }
    const shot = await fetch("/api/camera/frame", {
      cache: "no-store",
      signal: AbortSignal.timeout(2500),
    });
    if (!shot.ok || shot.status === 204) throw Error();
    const blob = await shot.blob();
    if (id !== revision) return;
    clear();
    frame.value = URL.createObjectURL(blob);
    meta.value =
      "帧 #" +
      shot.headers.get("x-frame-id") +
      " · " +
      new Date(Number(shot.headers.get("x-received-ms"))).toLocaleTimeString(
        "zh-CN",
        { hour12: false },
      );
  } catch {
    if (id === revision) {
      clear();
      endpoint.value = "";
      state.value = "unavailable";
    }
  } finally {
    if (id === revision)
      timer = window.setTimeout(poll, state.value === "online" ? 200 : 700);
  }
}
async function submit(stop: boolean) {
  if (busy.value) return;
  endpoint.value = "";
  busy.value = true;
  error.value = "";
  const id = ++revision;
  window.clearTimeout(timer);
  clear();
  try {
    const r = await fetch("/api/camera", {
      method: stop ? "DELETE" : "POST",
      headers: { "Content-Type": "application/json", "X-Lab-Vision": "camera" },
      body: stop
        ? undefined
        : JSON.stringify({
            ip: ip.value.trim(),
            port: port.value,
            username: username.value,
            password: password.value,
            channel: channel.value,
          }),
      signal: AbortSignal.timeout(3000),
    });
    if (!r.ok) {
      error.value =
        "请检查 IPv4 地址、端口和通道。账号及密码各限 15 个 UTF-8 字节。";
      return;
    }
    lastIssue.value = "";
    password.value = "";
    state.value = stop ? "stopping" : "connecting";
  } catch {
    error.value = "无法提交，请检查业务服务。";
  } finally {
    busy.value = false;
    if (id === revision) timer = window.setTimeout(poll, 150);
  }
}
onMounted(poll);
onUnmounted(() => {
  revision++;
  window.clearTimeout(timer);
  clear();
});
</script>
<template>
  <div v-if="page === 'camera'" class="indicators">
    <div>
      设备状态<b>{{ online ? "在线" : active ? "连接中" : "未连接" }}</b
      ><button v-if="!online" class="settings" @click="$emit('device')">
        前往设备管理
      </button>
    </div>
    <div>
      当前人数<b>{{
        online && analysis.state === "running" ? analysis.count + " 人" : "—"
      }}</b>
    </div>
    <div>
      AI 分析<b>{{
        report.continuous
          ? "抽帧间隔 " + report.interval_seconds + " 秒"
          : report.busy
            ? "识别中"
            : "未开启持续分析"
      }}</b>
    </div>
    <div>
      预警状态<b :class="{ red: report.alert?.active }">{{
        report.alert?.active
          ? "预警中"
          : !report.alert?.policy.enabled
            ? "未开启"
            : !report.continuous
              ? "已暂停"
              : issue ||
                (report.alert.pending
                  ? "确认中"
                  : report.alert.state === "review"
                    ? "待复核"
                    : "监测中")
      }}</b>
    </div>
  </div>
  <div
    v-show="page === 'camera' || page === 'device'"
    class="layout"
    :class="{ monitor: page === 'camera' }"
  >
    <form v-show="page === 'device'" @submit.prevent="submit(false)">
      <h2>临时连接</h2>
      <fieldset :disabled="active || busy">
        <div class="fields">
          <label
            >设备 IPv4 地址<input
              v-model="ip"
              required
              placeholder="192.168.1.100"
          /></label>
          <div class="pair">
            <label
              >SDK 端口<input
                v-model.number="port"
                type="number"
                min="1"
                max="65535"
                required
            /></label>
            <label
              >通道号<input
                v-model.number="channel"
                type="number"
                min="1"
                max="255"
                required
            /></label>
          </div>
          <label
            >用户名<input
              v-model="username"
              required
              autocomplete="off"
              maxlength="15"
          /></label>
          <label
            >密码<input
              v-model="password"
              type="password"
              required
              autocomplete="new-password"
              maxlength="15"
          /></label>
        </div>
      </fieldset>
      <div v-if="error" role="alert">{{ error }}</div>
      <ElButton
        v-if="active"
        :loading="busy"
        native-type="button"
        @click="submit(true)"
        >断开连接</ElButton
      >
      <ElButton
        v-else
        :loading="busy"
        :disabled="state === 'loading'"
        color="#235cc7"
        native-type="submit"
        >连接摄像头</ElButton
      >
      <small>连接信息仅在服务运行期间保留。关闭页面不会断开设备。</small>
    </form>
    <div class="preview">
      <section>
        <div class="switch">
          <button
            :aria-pressed="!exact && !hands"
            :disabled="editing"
            @click="selectView('live')"
          >
            实时预览
          </button>
          <button
            :aria-pressed="exact && !gloveView"
            :disabled="!online || !enabled || editing"
            @click="selectView('detect')"
          >
            检测画面
          </button>
          <button
            v-if="page === 'camera'"
            :aria-pressed="hands && !compare"
            :disabled="!online || !enabled"
            @click="selectView('hands')"
          >
            手部定位
          </button>
          <button
            v-if="page === 'camera'"
            :aria-pressed="hands && compare"
            :disabled="!online || !enabled"
            @click="selectView('yoloe')"
          >
            YOLOE 手套
          </button>
          <button
            :aria-pressed="gloveView && exact"
            :disabled="!online || !result || editing"
            @click="selectView('gloves')"
          >
            云端手套
          </button>
        </div>
        <button class="settings" @click="fullscreen">全屏</button>
        <select v-model="mode" aria-label="预览模式">
          <option value="auto">自动 · WebRTC 优先</option>
          <option value="jpeg">JPEG 兼容模式</option>
        </select>
        <span :class="{ live: state === 'online' }">{{
          live || frame ? "在线" : active ? "连接中" : "未连接"
        }}</span>
      </section>
      <div ref="screen" class="screen">
        <video
          @resize="draw"
          v-show="live"
          ref="video"
          muted
          autoplay
          playsinline
        ></video>
        <img
          ref="photo"
          @load="draw"
          v-if="!live && frame"
          :src="frame"
          alt="摄像头实时画面"
        />
        <template v-else-if="!live"
          ><VideoCamera />
          <div role="status">{{ messages[state] }}</div></template
        >
        <canvas
          ref="canvas"
          :class="{ editing }"
          aria-label="检测区域与人员标注"
          @pointerdown="down"
          @pointermove="move"
          @pointerup="up"
          @pointercancel="cancel"
        ></canvas>
        <PoseView
          v-if="hands && online && analysis.state === 'running'"
          :key="String(compare) + analysis.roi?.join(',')"
          :compare="compare"
        />
        <div v-else-if="hands && online" class="waiting-pose">
          等待本地检测就绪
        </div>
      </div>
      <div class="tools" v-if="online && page === 'device'">
        <template v-if="editing">
          <button
            :disabled="!valid || changing"
            @click="draft && saveRegion(draft)"
          >
            确认区域
          </button>
          <button :disabled="changing" @click="cancel">取消</button>
          <small>在画面内拖动框选，宽高至少各占 2%</small>
        </template>
        <template v-else>
          <button :disabled="changing" @click="editing = true">
            设置检测区域
          </button>
          <button :disabled="!cropped || changing" @click="saveRegion(full)">
            恢复全画面
          </button>
          <label><input type="checkbox" v-model="boxes" />显示人员框</label>
        </template>
      </div>
      <small v-if="hands && online"
        >青色为左手，橙色为右手 · 冻结仅影响本视图</small
      >
      <small v-else-if="exact && online">{{
        shown?.frame_id
          ? (gloveView ? "送检帧 #" : "检测帧 #") +
            shown.frame_id +
            " · 标注与画面同步"
          : "等待检测帧…"
      }}</small>
      <small v-else-if="lastIssue"
        >自动重连中 ·
        {{
          lastIssue === messages[state]
            ? "可断开连接修改参数"
            : "上次异常：" + lastIssue
        }}</small
      >
      <small v-else-if="state === 'online'"
        >{{ details || "JPEG" }}{{ !live && meta ? " · " + meta : "" }}</small
      >
      <small v-else>{{ meta || "主码流 · TCP · 单路预览" }}</small>
      <AlertPanel
        v-if="page === 'camera'"
        :alert="report.alert"
        :continuous="report.continuous"
        :issue="issue"
      />
      <div class="talk detection">
        <section>
          <h2>本地人员检测</h2>
          <ElButton
            :loading="changing"
            :disabled="busy || (!enabled && state !== 'online')"
            color="#235cc7"
            @click="toggleAnalysis"
            >{{ enabled ? "停止检测" : "开启检测" }}</ElButton
          >
        </section>
        <p v-if="online && shown?.state === 'running'" class="metrics">
          <strong>{{
            shown.count ? "检测到 " + shown.count + " 人" : "未检测到人"
          }}</strong>
          <span v-if="page === 'device'"
            >模型推理 {{ shown.inference_ms }} ms</span
          >
          <span v-if="page === 'device'">总耗时 {{ shown.total_ms }} ms</span>
          <span v-if="page === 'device'">帧 #{{ shown.frame_id }}</span>
        </p>
        <p v-else>
          {{
            state === "unavailable"
              ? "服务连接中断"
              : detectionLabels[analysis.state]
          }}{{
            enabled &&
            !["loading", "waiting", "running", "failed"].includes(
              analysis.state,
            )
              ? " · 自动重试中"
              : ""
          }}
        </p>
        <small v-if="page === 'device'"
          >YOLO11n · CPU · 人员阈值 {{ report.threshold }}% ·
          {{ cropped ? "指定区域" : "全画面" }} · 每秒最多 2 次</small
        >
        <small v-if="analysisError" role="alert">{{ analysisError }}</small>
      </div>
      <div class="talk" v-if="page === 'device'">
        <h2>语音试播</h2>
        <p>“请注意，请佩戴好手套后再进行实验操作。”</p>
        <div class="actions">
          <select aria-label="对讲目标" v-model="target" :disabled="sending">
            <option value="device">设备对讲</option>
            <option value="channel">当前视频通道</option>
          </select>
          <ElButton
            color="#235cc7"
            :icon="Microphone"
            :loading="sending"
            :disabled="state !== 'online' || busy || sending"
            @click="play"
            >向现场试播</ElButton
          >
        </div>
        <small
          aria-live="polite"
          :class="{
            problem:
              talkError ||
              talk.endsWith('_failed') ||
              ['unsupported', 'invalid_audio'].includes(talk),
          }"
          >{{
            state === "online"
              ? talkError || talkMessage[talk]
              : "请先连接摄像头。"
          }}</small
        >
      </div>
    </div>
    <div id="hand-panel" class="talk gloves" v-if="hands && page === 'camera'">
      <p v-if="!online || analysis.state !== 'running'">
        等待设备和人员检测就绪
      </p>
    </div>
    <div class="talk gloves" v-else-if="page === 'camera'">
      <section>
        <h2>AI 分析结果</h2>
        <button class="settings" @click="$emit('settings')">分析设置</button>
        <ElButton
          :loading="switching"
          :disabled="
            !report.continuous &&
            (!online ||
              !enabled ||
              !report.enabled ||
              editing ||
              submitting ||
              report.busy)
          "
          :color="report.continuous ? '#ac402b' : '#235cc7'"
          @click="toggleContinuous"
          >{{ report.continuous ? "停止持续分析" : "开启持续分析" }}</ElButton
        >
        <ElButton
          v-if="!report.continuous"
          color="#235cc7"
          :loading="submitting || report.busy"
          :disabled="
            !online ||
            !report.enabled ||
            !analysis.count ||
            editing ||
            changing ||
            busy
          "
          @click="recognize"
          >{{ report.busy ? "识别中" : "立即识别" }}</ElButton
        >
      </section>
      <div
        v-if="report.continuous"
        class="ongoing"
        :class="{ interrupted: issue }"
      >
        <strong>{{ progress }}</strong
        ><small
          >持续分析中 · {{ cropped ? "选定区域" : "全画面" }} ·
          关闭网页后仍运行</small
        >
      </div>
      <small v-else-if="!report.enabled"
        >请先在系统设置中配置模型并授权发送检测区域。</small
      >
      <small v-else>{{
        !online || !enabled
          ? "请连接摄像头并开启本地人员检测。"
          : !analysis.count
            ? "等待检测到人员，不会自动发送图片。"
            : cropped
              ? "点击后发送最新人员检测帧的选区，非当前历史画面。"
              : "当前未设置区域，点击后发送最新人员检测帧的全画面。"
      }}</small>
      <small v-if="report.enabled && !report.continuous"
        >开启持续分析后，抽帧间隔为
        {{ report.interval_seconds }}
        秒，无人时不送检。关闭页面后仍可能计费。修改区域会停止持续分析。</small
      >
      <p v-if="requestError || report.error" role="alert">
        {{ requestError || report.error }}
      </p>

      <template v-if="result && online">
        <Inspection
          :key="result.id"
          :id="result.id"
          :frame="result.frame"
          :people="result.people"
        />
        <small v-if="!report.continuous">单次识别仅供核对，不触发预警</small>
        <details>
          <summary>分析详情</summary>
          <p>
            {{ result.model }} · 提示词 v{{ result.prompt_version }} ·
            {{ result.elapsed_ms }} ms
          </p>
          <small
            >输入 {{ result.usage.input ?? "—" }} / 输出
            {{ result.usage.output ?? "—" }} Token</small
          >
        </details>
      </template>
      <div v-else class="placeholder">等待有效送检画面</div>
    </div>
  </div>
  <div class="runtime" v-if="page === 'health'">
    <h2>设备与 AI 运行状态</h2>
    <p>
      摄像头 · {{ online ? "在线" : messages[state] }}　 本地检测 ·
      {{
        analysis.state === "running"
          ? "运行中"
          : detectionLabels[analysis.state]
      }}　 推理 {{ analysis.inference_ms ?? "—" }} ms
    </p>
    <p>
      YOLO11n · CPU · 人员阈值 {{ report.threshold }}% ·
      {{ report.continuous ? progress : "未开启持续分析" }}
    </p>
    <div v-if="stats && (stats.calls || report.continuous)" class="summary">
      <b>本次服务运行统计</b>
      <div>
        请求 {{ stats.calls }} · 成功 {{ stats.success }} · 失败
        {{ stats.failed }} · 已丢弃 {{ stats.discarded }}
      </div>
      <div>最近 {{ stats.last_ms }} ms · 平均 {{ stats.average_ms }} ms</div>
      <div>
        累计 Token · 输入量 {{ stats.input_tokens }} / 输出量
        {{ stats.output_tokens }} · {{ stats.usage_samples }} 次返回用量
      </div>
      <div v-if="stats.priced_samples">
        估算费用 ¥{{ stats.estimated_yuan.toFixed(5) }}（已计价
        {{ stats.priced_samples }} 次）
      </div>
    </div>
  </div>
</template>
<style scoped>
.metrics {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 18px;
  align-items: baseline;
  font-variant-numeric: tabular-nums;
}
.metrics strong {
  color: #235cc7;
  font-size: 18px;
}
.gloves .el-button,
.detection .el-button {
  width: auto;
}
.ongoing,
.summary {
  border-radius: 10px;
  margin-top: 12px;
  padding: 12px 14px;
  line-height: 1.75;
  font-size: 13px;
}
.ongoing {
  padding: 6px 10px;
  margin-bottom: 10px;
  color: #115d52;
  background: #e5f6ef;
}
.ongoing.interrupted {
  color: #895511;
  background: #fff3da;
}
.ongoing small {
  margin-top: 2px;
}
.summary {
  background: #f4f7f8;
  color: #44606c;
  font-variant-numeric: tabular-nums;
}
.settings {
  margin-left: auto;
  border: 0;
  background: none;
  color: #235cc7;
  cursor: pointer;
}
.gloves p {
  overflow-wrap: anywhere;
}
.bare b {
  color: #b32628;
}
.worn b {
  color: #087956;
}
.unknown b,
.review b {
  color: #92510d;
}
.talk {
  border-top: 1px solid #e0e8ea;
  margin-top: 18px;
  padding-top: 18px;
}
.talk p {
  font-size: 14px;
  line-height: 1.6;
}
.actions {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
}
section {
  flex-wrap: wrap;
  gap: 8px;
}
select {
  border: 1px solid #cfdcdc;
  padding: 8px;
  border-radius: 7px;
  background: white;
  color: #162e36;
  font-size: 14px;
}
.actions .el-button {
  width: auto;
}
.talk .problem {
  color: #ac402b;
}

.layout {
  display: grid;
  grid-template-columns: 300px minmax(0, 1fr);
  gap: 18px;
  align-items: start;
}
form,
.preview {
  background: white;
  border: 1px solid #dfe7e9;
  padding: 22px;
  border-radius: 16px;
}
fieldset {
  border: none;
  padding: 0;
  margin: 20px 0;
  min-width: 0;
}
.fields {
  display: grid;
  gap: 15px;
}
label,
small {
  display: block;
  font-size: 13px;
}
input {
  margin-top: 6px;
  width: 100%;
  font: inherit;
  font-size: 15px;
  padding: 10px;
  border: 1px solid #cfdcdc;
  color: #142d34;
  border-radius: 7px;
  outline-color: #235cc7;
}
.pair {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}
.el-button {
  width: 100%;
  height: 40px;
}
small {
  margin-top: 15px;
  line-height: 1.65;
}
span {
  background: #edf2f4;
  color: #546670;
  font-size: 13px;
  padding: 4px 10px;
  border-radius: 20px;
}
.live {
  color: #235cc7;
  background: #dcf7ed;
}
.tools,
.switch {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.tools {
  margin-top: 12px;
}
.tools small {
  margin: 0;
}
.tools label {
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  margin-left: auto;
}
.tools input {
  width: 16px;
  height: 16px;
  accent-color: #235cc7;
}
.switch {
  background: #edf3f3;
  border-radius: 8px;
  padding: 3px;
  gap: 2px;
}
.tools button,
.switch button {
  cursor: pointer;
  border: 1px solid #d5e2df;
  border-radius: 6px;
  padding: 7px 10px;
  background: white;
  color: #175b51;
  font: inherit;
  font-size: 13px;
}
.switch button {
  background: transparent;
  border: 0;
}
.switch button[aria-pressed="true"] {
  background: #235cc7;
  color: white;
}
button:disabled {
  opacity: 0.5;
  cursor: default;
}
.screen canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
}
.screen canvas.editing {
  pointer-events: auto;
  touch-action: none;
  cursor: crosshair;
}
.screen {
  position: relative;
  margin-top: 18px;
  aspect-ratio: 16/9;
  background: #13282e;
  color: #b9d0d2;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-direction: column;
  gap: 14px;
  border-radius: 10px;
  text-align: center;
  overflow: hidden;
}
.screen svg {
  width: 44px;
  color: #7caaaa;
}
.screen video,
.screen img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  min-height: 0;
}
[role="alert"] {
  font-size: 13px;
  color: #ac402b;
  margin-bottom: 12px;
}
@media (max-width: 780px) {
  .layout {
    grid-template-columns: 1fr;
  }
  .preview {
    grid-row: 1;
  }
  .screen {
    font-size: 13px;
  }
}

.indicators {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 14px;
}
.indicators > div,
.runtime,
.gloves {
  background: white;
  border: 1px solid #dde5ef;
  border-radius: 12px;
  padding: 15px;
}
.indicators > div {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  color: #61718a;
  font-size: 13px;
}
.indicators b {
  color: #18314b;
  font-size: 16px;
}
.indicators b.red {
  color: #bf3030;
}
.runtime {
  margin-bottom: 18px;
}
.monitor {
  grid-template-columns: minmax(0, 1fr) minmax(335px, 30%);
  gap: 14px;
}
.monitor .preview > small {
  display: block;
  margin-top: 5px;
  font-size: 12px;
}
.monitor .preview {
  padding: 14px;
  border-radius: 12px;
}
.monitor .screen {
  margin-top: 10px;
  max-height: calc(100vh - 435px);
  min-height: 200px;
  width: 100%;
}
.monitor .screen:fullscreen,
.screen:fullscreen {
  max-height: none;
  width: 100vw;
  height: 100vh;
}
.gloves {
  margin: 0;
  max-height: calc(100vh - 210px);
  overflow: auto;
  min-width: 0;
}
.gloves section h2 {
  margin: 0;
  flex: 1 1 45%;
}
.gloves .el-button {
  margin: 0;
}
.gloves small {
  display: block;
  margin: 6px 0;
}
.gloves summary {
  cursor: pointer;
}
.placeholder {
  display: grid;
  place-items: center;
  color: #697b91;
  background: #f3f6fa;
  aspect-ratio: 16/9;
  border-radius: 8px;
  margin-top: 16px;
}
.monitor .detection {
  margin-top: 10px;
  padding-top: 8px;
  display: flex;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
}
.monitor .detection h2,
.monitor .detection p {
  margin: 0;
  font-size: 14px;
}
@media (max-width: 1100px) {
  .monitor {
    grid-template-columns: minmax(0, 1fr);
  }
  .gloves {
    max-height: none;
  }
  .indicators {
    grid-template-columns: 1fr 1fr;
  }
  .preview {
    grid-row: auto;
  }
}
.waiting-pose {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  background: #122638;
}
.monitor .switch {
  flex-wrap: wrap;
}
.monitor .switch button {
  padding: 7px 8px;
}
</style>
