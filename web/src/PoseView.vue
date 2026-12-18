<script setup lang="ts">
import { ref, shallowRef, computed, onMounted, onUnmounted } from "vue";
import type { Analysis, Rect } from "./overlay";

const props = defineProps<{ compare: boolean }>();
type Score = {
  status: "bare" | "worn" | "unknown";
  worn: number;
  bare: number;
};
type Match = { text: Score; visual: Score | null; embedding: string };
const labels = { bare: "裸手", worn: "已佩戴", unknown: "无法判断" };
const classes = ["已佩戴", "裸手"];
type Reference = { embedding: string; id: number; thumbnail: string };
const references = ref<(Reference | null)[]>([null, null]);
const revision = ref(0);
const ready = computed(() => references.value.every(Boolean));
const percent = (x: number) => (x * 100).toFixed(1) + "%";
function selectReference(arm: Arm, k: number) {
  const frame = sample.value;
  if (!frame?.decoded || !paused.value || !arm.match || !arm.crop) return;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 80;
  const [x, y, r, b] = arm.crop;
  canvas
    .getContext("2d")!
    .drawImage(frame.decoded, x, y, r - x, b - y, 0, 0, 80, 80);
  references.value[k] = {
    id: frame.frame.frame_id,
    embedding: arm.match.embedding,
    thumbnail: canvas.toDataURL(),
  };
  revision.value++;
}
function clearRefs() {
  references.value = [null, null];
  revision.value++;
}
type Point = [number, number, number];
type Arm = {
  elbow: Point | null;
  wrist: Point | null;
  crop: Rect | null;
  reason: string | null;
  match?: Match;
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
  decoded?: HTMLImageElement;
  revision?: number;
  local?: { results: Match[]; version: string; elapsed_ms: number } | null;
};
const sample = shallowRef<Sample>();
const message = ref(
  props.compare ? "正在加载 YOLOE 和姿态模型…" : "正在加载 YOLO11n-Pose…",
);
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
  let delay = props.compare ? 1000 : 500;
  const requestedRevision = revision.value;
  const visual = ready.value ? references.value.map((r) => r!.embedding) : null;
  try {
    const r = await fetch(
      props.compare ? "/api/analysis/yoloe" : "/api/analysis/pose",
      {
        method: "POST",
        headers: {
          "X-Lab-Vision": "camera",
          "Content-Type": "application/json",
        },
        body: props.compare ? JSON.stringify({ visual }) : undefined,
        signal: AbortSignal.any([cancel.signal, AbortSignal.timeout(22000)]),
        cache: "no-store",
      },
    );
    if (!r.ok) {
      delay = r.status === 409 || r.status === 429 ? 550 : 5000;
      throw new Error(
        (
          {
            404: "缺少 ai/yolo11n-pose.onnx，请检查运行包",
            409: "等待最新检测帧…",
            400: "参考特征无效，请清空后重新选择",
            424: "缺少 ai/yoloe-hands-v1.onnx，请检查运行包",
            429: "姿态检测忙，稍后重试",
            503: "本地模型加载失败，请检查运行包和服务日志",
          } as Record<number, string>
        )[r.status] ?? "本地推理失败，正在重试",
      );
    }
    const data: Sample = await r.json();
    data.jpeg = "data:image/jpeg;base64," + data.jpeg;
    const image = new Image();
    image.src = data.jpeg;
    await image.decode();
    data.decoded = image;
    if (visual && references.value.some((r) => r?.id === data.frame.frame_id))
      return;
    data.revision = requestedRevision;
    let next = 0;
    for (const body of data.pose.bodies)
      for (const arm of body.arms)
        if (arm.crop) arm.match = data.local?.results[next++];
    if (requestedRevision !== revision.value) return;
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
      <h2>{{ compare ? "YOLOE 手套" : "手部定位" }}</h2>
      <button :disabled="!sample && !paused" @click="freeze">
        {{ paused ? "继续刷新" : "冻结画面" }}
      </button>
    </section>
    <template v-if="compare">
      <p class="intro">
        本地验证 ·
        不参与预警。冻结后在手部图下各选一例，继续刷新对比视觉提示。离开视图后清空。
      </p>
      <div class="refs">
        <div v-for="(item, i) in references" :key="i">
          <img v-if="item" :src="item.thumbnail" alt="" />{{ classes[i] }}
          {{ item ? "#" + item.id : "待选" }}
        </div>
        <button
          class="link"
          :disabled="!references.some(Boolean)"
          @click="clearRefs"
        >
          清空
        </button>
      </div>
      <p class="note" v-if="ready">
        视觉提示 v{{ revision }} ·
        {{
          sample?.revision === revision
            ? "已应用"
            : paused
              ? "继续刷新后应用"
              : "等待新帧"
        }}
      </p>
    </template>
    <p v-else>按人员自身区分左右。方框是估算区域，暂不判断手套。</p>
    <template v-if="sample">
      <div class="timing">
        帧 #{{ sample.frame.frame_id }} ·
        {{ new Date(sample.frame.received_ms).toLocaleTimeString("zh-CN")
        }}<br />
        <template v-if="!compare"
          >人员检测 {{ sample.frame.persons.length }} 人 ·
          {{ sample.frame.inference_ms }} ms<br />
          姿态检测 {{ sample.pose.bodies.length }} 人 ·
          {{ sample.pose.inference_ms }} ms</template
        >
        <div v-if="compare">
          YOLOE ·
          {{
            sample.local
              ? sample.local.version + " · " + sample.local.elapsed_ms + " ms"
              : "等待可定位的手部"
          }}
        </div>
      </div>
      <p v-if="!rows.length">未检测到人</p>
      <div v-for="(row, i) in rows" :key="i" class="row">
        <strong>{{ row.title }}</strong>
        <div v-if="row.body" class="hands" :class="{ comparing: compare }">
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
              <template v-if="compare && arm.match">
                <div class="score" :class="arm.match.text.status">
                  文本 · {{ labels[arm.match.text.status] }}
                  <small
                    >戴 {{ percent(arm.match.text.worn) }} / 裸
                    {{ percent(arm.match.text.bare) }}</small
                  >
                </div>
                <div
                  v-if="arm.match.visual && sample.revision === revision"
                  class="score visual"
                  :class="arm.match.visual.status"
                >
                  视觉 · {{ labels[arm.match.visual.status] }}
                  <small
                    >戴 {{ percent(arm.match.visual.worn) }} / 裸
                    {{ percent(arm.match.visual.bare) }}</small
                  >
                </div>
                <div class="actions" v-if="paused">
                  <button
                    v-for="(name, j) in classes"
                    :key="j"
                    :disabled="
                      references.some(
                        (r) => r?.embedding === arm.match?.embedding,
                      )
                    "
                    @click="selectReference(arm, j)"
                  >
                    设为{{ name }}
                  </button>
                </div>
              </template>
              <small v-else-if="compare">本帧超过 12 只手，未分析</small>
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
.comparing .crop,
.comparing .unknown:not(.score) {
  width: min(90px, 100%);
  margin: auto;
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

.refs,
.refs div,
.actions {
  display: flex;
  gap: 5px;
  align-items: center;
  flex-wrap: wrap;
}
.refs {
  justify-content: space-between;
  font-size: 12px;
  color: #3e536a;
  margin: 8px 0;
}
.refs div {
  border: 1px dashed #bccde2;
  padding: 5px;
  border-radius: 6px;
}
.refs img {
  width: 25px;
  height: 25px;
  border-radius: 4px;
}
.actions button,
.link {
  background: #ecf3ff;
  color: #194fa9;
  font-size: 12px;
  padding: 6px 5px;
}
.actions button:hover:not(:disabled) {
  background: #d9eaff;
}
.score {
  font-size: 13px;
  font-weight: 600;
  padding: 4px 0;
}
.score small {
  display: block;
  font-size: 11px;
  font-weight: 400;
}
.worn {
  color: #087956;
}
.bare {
  color: #be3a27;
}
.unknown.score {
  color: #8b5810;
  background: none;
  aspect-ratio: auto;
  display: block;
}
.intro,
.note {
  margin: 6px 0;
}
.note {
  color: #235cc7;
}
</style>
