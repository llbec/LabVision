<script setup lang="ts">
import { ref, shallowRef, computed, onMounted, onUnmounted } from "vue";
import type { Analysis, Rect } from "./overlay";

type Point = [number, number, number];
type Arm = {
  elbow: Point | null;
  wrist: Point | null;
  crop: Rect | null;
  reason: string | null;
};
type Body = { bbox: Rect; person: number | null; arms: [Arm, Arm] };
type Sample = {
  frame: Required<
    Pick<
      Analysis,
      | "image_width"
      | "image_height"
      | "persons"
      | "frame_id"
      | "received_ms"
      | "inference_ms"
    >
  >;
  pose: { inference_ms: number; bodies: Body[] };
  jpeg: string;
};
const sample = shallowRef<Sample>();
const message = ref("正在加载 YOLO11n-Pose…");
const paused = ref(false);
let timer: number;
const cancel = new AbortController();
const colors = ["#38e7db", "#ffb44a"];
const sides = ["左手", "右手"];
const rows = computed(() => {
  const data = sample.value;
  if (!data) return [];
  const people = data.frame.persons.map((p) => ({
    title: "人员 " + p.id,
    box: p.bbox,
    body: data.pose.bodies.find((b) => b.person === p.id),
  }));
  for (const b of data.pose.bodies)
    if (b.person === null)
      people.push({ title: "未匹配", box: b.bbox, body: b });
  const visible = (b?: Body) => b?.arms.filter((a) => a.crop).length ?? 0;
  return people.sort((a, b) => visible(b.body) - visible(a.body));
});
async function update() {
  if (cancel.signal.aborted) return;
  if (paused.value) {
    timer = window.setTimeout(update, 200);
    return;
  }
  const start = performance.now();
  let delay = 500;
  try {
    const r = await fetch("/api/analysis/pose", {
      method: "POST",
      headers: { "X-Lab-Vision": "camera" },
      signal: AbortSignal.any([cancel.signal, AbortSignal.timeout(22000)]),
      cache: "no-store",
    });
    if (!r.ok) {
      delay = r.status === 409 || r.status === 429 ? 550 : 5000;
      throw new Error(
        (
          {
            404: "缺少 ai/yolo11n-pose.onnx，请检查运行包",
            409: "等待最新检测帧…",
            429: "姿态检测忙，稍后重试",
            503: "姿态模型加载失败，请检查运行包和服务日志",
          } as Record<number, string>
        )[r.status] ?? "姿态推理失败，正在重试",
      );
    }
    const data: Sample = await r.json();
    data.jpeg = "data:image/jpeg;base64," + data.jpeg;
    const image = new Image();
    image.src = data.jpeg;
    await image.decode();
    if (!paused.value && !cancel.signal.aborted) {
      sample.value = data;
      message.value = "";
    }
  } catch (e) {
    if (!paused.value && !cancel.signal.aborted) {
      sample.value = undefined;
      message.value =
        e instanceof Error && e.name === "Error"
          ? e.message
          : "画面读取失败，正在重试";
    }
  } finally {
    if (!cancel.signal.aborted)
      timer = window.setTimeout(
        update,
        Math.max(50, delay - (performance.now() - start)),
      );
  }
}
function freeze() {
  paused.value = !paused.value;
  if (!paused.value) {
    sample.value = undefined;
    message.value = "等待最新检测帧…";
  }
}
onMounted(update);
onUnmounted(() => {
  cancel.abort();
  clearTimeout(timer);
});
</script>
<template>
  <div class="pose-layer">
    <svg
      v-if="sample"
      :viewBox="
        [0, 0, sample.frame.image_width, sample.frame.image_height].join(' ')
      "
      aria-label="同帧手部定位"
    >
      <image
        :href="sample.jpeg"
        :width="sample.frame.image_width"
        :height="sample.frame.image_height"
      />
      <g v-for="(row, i) in rows" :key="i">
        <rect
          :x="row.box[0]"
          :y="row.box[1]"
          :width="row.box[2] - row.box[0]"
          :height="row.box[3] - row.box[1]"
          stroke="#eeffff99"
          fill="none"
          vector-effect="non-scaling-stroke"
        />
        <text
          :x="row.box[0] + 3"
          :y="Math.max(row.box[1] - 6, sample.frame.image_height / 24)"
          :font-size="sample.frame.image_height / 28"
        >
          {{ row.title }}
        </text>
        <g
          v-for="(a, k) in row.body?.arms"
          :key="k"
          :stroke="colors[k]"
          :fill="colors[k]"
        >
          <line
            v-if="a.elbow && a.wrist"
            :x1="a.elbow[0]"
            :y1="a.elbow[1]"
            :x2="a.wrist[0]"
            :y2="a.wrist[1]"
          />
          <circle
            v-if="a.elbow"
            :cx="a.elbow[0]"
            :cy="a.elbow[1]"
            :r="sample.frame.image_height / 160"
          />
          <circle
            v-if="a.wrist"
            :cx="a.wrist[0]"
            :cy="a.wrist[1]"
            :r="sample.frame.image_height / 125"
          />
          <rect
            v-if="a.crop"
            :x="a.crop[0]"
            :y="a.crop[1]"
            :width="a.crop[2] - a.crop[0]"
            :height="a.crop[3] - a.crop[1]"
            fill="none"
          />
        </g>
      </g>
    </svg>
    <div v-else>{{ message }}</div>
    <b v-if="paused">已冻结 · #{{ sample?.frame.frame_id }}</b>
  </div>
  <Teleport defer to="#hand-panel">
    <section>
      <h2>手部定位</h2>
      <button :disabled="!sample && !paused" @click="freeze">
        {{ paused ? "继续刷新" : "冻结画面" }}
      </button>
    </section>
    <p>按人员自身区分左右。方框是估算区域，暂不判断手套。</p>
    <template v-if="sample">
      <div class="timing">
        帧 #{{ sample.frame.frame_id }} ·
        {{ new Date(sample.frame.received_ms).toLocaleTimeString("zh-CN")
        }}<br />
        人员检测 {{ sample.frame.persons.length }} 人 ·
        {{ sample.frame.inference_ms }} ms<br />
        姿态检测 {{ sample.pose.bodies.length }} 人 ·
        {{ sample.pose.inference_ms }} ms
      </div>
      <p v-if="!rows.length">未检测到人</p>
      <div v-for="(row, i) in rows" :key="i" class="row">
        <strong>{{ row.title }}</strong>
        <div v-if="row.body" class="hands">
          <div v-for="(arm, k) in row.body.arms" :key="k">
            <label
              ><i :style="{ background: colors[k] }"></i>{{ sides[k] }}
              <small v-if="arm.wrist"
                >腕 {{ Math.round(arm.wrist[2] * 100) }}%</small
              ></label
            >
            <template v-if="arm.crop">
              <svg
                class="crop"
                :aria-label="row.title + sides[k]"
                :viewBox="
                  [
                    arm.crop[0],
                    arm.crop[1],
                    arm.crop[2] - arm.crop[0],
                    arm.crop[3] - arm.crop[1],
                  ].join(' ')
                "
                preserveAspectRatio="xMidYMid slice"
              >
                <image
                  :href="sample.jpeg"
                  :width="sample.frame.image_width"
                  :height="sample.frame.image_height"
                />
              </svg>
              <small
                >{{ arm.crop[2] - arm.crop[0] }} ×
                {{ arm.crop[3] - arm.crop[1] }} px</small
              >
            </template>
            <div class="unknown" v-else>{{ arm.reason }}</div>
          </div>
        </div>
        <p v-else>未匹配到可靠姿态</p>
      </div>
    </template>
    <p v-else>{{ message }}</p>
  </Teleport>
</template>
<style scoped>
.pose-layer {
  position: absolute;
  inset: 0;
  background: #122638;
  display: grid;
  place-items: center;
}
.pose-layer svg {
  position: absolute;
  width: 100%;
  height: 100%;
  inset: 0;
}
.pose-layer b {
  position: absolute;
  top: 10px;
  left: 10px;
  background: #142736db;
  color: white;
  padding: 5px 10px;
  border-radius: 6px;
}
text {
  fill: white;
  paint-order: stroke;
  stroke: #122638;
  stroke-width: 4px;
  font-weight: 600;
}
g g > * {
  stroke-width: 2;
  vector-effect: non-scaling-stroke;
}
button {
  background: #235cc7;
  color: white;
  border: 0;
  border-radius: 6px;
  padding: 8px 12px;
  cursor: pointer;
}
button:disabled {
  opacity: 0.5;
}
p,
small,
.timing {
  font-size: 13px;
  line-height: 1.6;
  color: #576a80;
}
.timing {
  padding: 9px 12px;
  background: #edf4fc;
  border-radius: 8px;
}
.row {
  padding: 12px 0;
  border-bottom: 1px solid #dee6ed;
}
.hands {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
label {
  padding: 7px 0;
  gap: 5px;
  font-size: 13px;
}
i {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  flex: none;
}
.crop,
.unknown {
  width: 100%;
  aspect-ratio: 1;
  display: grid;
  place-items: center;
  border-radius: 6px;
  background: #eef2f7;
  color: #60748b;
  font-size: 13px;
  overflow: hidden;
}
</style>
