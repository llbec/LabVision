import {
  computed,
  ref,
  shallowRef,
  watch,
  onMounted,
  onUnmounted,
  type Ref,
} from "vue";
export type Rect = [number, number, number, number];
export const full: Rect = [0, 0, 10000, 10000];
export type Finding = {
  id: number;
  status: "worn" | "bare" | "unknown" | "review";
  decision?: "violation" | "safe" | "exempt" | "review";
  activity?: string;
  activity_reason?: string;
  reason: string;
  hand_boxes: Rect[];
};
export const labelsByStatus = {
  worn: "已佩戴",
  bare: "未佩戴",
  unknown: "无法判断",
  review: "待复核",
};
export interface Analysis {
  glovesId?: number;
  received_ms?: number;
  findings?: Finding[];
  state: string;
  count?: number;
  inference_ms?: number;
  total_ms?: number;
  frame_id?: number;
  image_width?: number;
  image_height?: number;
  roi?: Rect;
  persons?: { id: number; confidence: number; bbox: Rect }[];
}
export function useOverlay(
  analysis: Ref<Analysis>,
  online: Ref<boolean>,
  video: Ref<HTMLVideoElement | undefined>,
  live: Ref<boolean>,
) {
  const canvas = ref<HTMLCanvasElement>(),
    photo = ref<HTMLImageElement>();
  const exact = ref(false),
    boxes = ref(true),
    editing = ref(false),
    draft = ref<Rect>(),
    dragging = ref(false);
  const region = computed(() => analysis.value.roi ?? full);
  const cropped = computed(() => region.value.some((v, i) => v !== full[i]));
  const pair = shallowRef<{ image: HTMLImageElement; info: Analysis }>();
  const shown = computed(() =>
    exact.value ? pair.value?.info : analysis.value,
  );
  const valid = computed(
    () =>
      !dragging.value &&
      draft.value &&
      draft.value[2] - draft.value[0] >= 200 &&
      draft.value[3] - draft.value[1] >= 200,
  );
  let rect = { x: 0, y: 0, w: 0, h: 0 };
  let pointer: number | undefined,
    anchor = [0, 0];
  function cancel() {
    editing.value = false;
    draft.value = undefined;
    pointer = undefined;
    dragging.value = false;
  }
  watch(online, (available) => {
    if (!available) {
      cancel();
      exact.value = false;
    }
  });
  watch(
    () => analysis.value.state,
    (state) => {
      if (state === "off") exact.value = false;
    },
  );
  // Publish a decoded image and its own predictions together. The server only
  // holds the newest frame, so a missed ID is retried with the next result.
  watch(
    [
      exact,
      online,
      () => analysis.value.frame_id,
      () => analysis.value.glovesId,
    ],
    (_, __, cleanup) => {
      const info = analysis.value;
      if (!exact.value || !online.value || !info.frame_id) {
        pair.value = undefined;
        return;
      }
      let obsolete = false;
      cleanup(() => {
        obsolete = true;
      });
      const image = new Image();
      if (pair.value?.info.glovesId !== info.glovesId) pair.value = undefined;
      image.src = info.glovesId
        ? "/api/analysis/gloves/frame/" + info.glovesId
        : "/api/analysis/frame/" + info.frame_id;
      image
        .decode()
        .then(() => {
          if (!obsolete) pair.value = { image, info };
        })
        .catch(() => {
          if (!obsolete) pair.value = undefined;
        });
    },
    { flush: "sync" },
  );
  function draw() {
    const layer = canvas.value;
    if (!layer) return;
    const width = layer.clientWidth,
      height = layer.clientHeight,
      dpr = window.devicePixelRatio || 1;
    if (!width || !height) return;
    layer.width = Math.round(width * dpr);
    layer.height = Math.round(height * dpr);
    const ctx = layer.getContext("2d")!;
    ctx.scale(dpr, dpr);
    rect = { x: 0, y: 0, w: 0, h: 0 };
    if (!online.value) return;
    const image = exact.value ? pair.value?.image : photo.value;
    const iw =
      exact.value || !live.value
        ? image?.naturalWidth
        : video.value?.videoWidth;
    const ih =
      exact.value || !live.value
        ? image?.naturalHeight
        : video.value?.videoHeight;
    if (exact.value) {
      ctx.fillStyle = "#13282e";
      ctx.fillRect(0, 0, width, height);
      if (!iw || !ih) {
        ctx.fillStyle = "white";
        ctx.textAlign = "center";
        ctx.font = "14px sans-serif";
        ctx.fillText("等待检测帧…", width / 2, height / 2);
        return;
      }
    }
    if (!iw || !ih) return;
    const scale = Math.min(width / iw, height / ih),
      w = iw * scale,
      h = ih * scale,
      x = (width - w) / 2,
      y = (height - h) / 2;
    rect = { x, y, w, h };
    ctx.translate(x, y);
    ctx.beginPath();
    ctx.rect(0, 0, w, h);
    ctx.clip();
    if (exact.value && image) ctx.drawImage(image, 0, 0, w, h);
    const roi = draft.value ?? region.value;
    if (cropped.value || draft.value) {
      const [l, t, r, b] = roi.map((v, i) => (v * (i % 2 ? h : w)) / 10000);
      ctx.beginPath();
      ctx.rect(0, 0, w, h);
      ctx.rect(l, t, r - l, b - t);
      ctx.fillStyle = "rgba(4,18,27,.46)";
      ctx.fill("evenodd");
      ctx.strokeStyle = "#ffd05e";
      ctx.lineWidth = 2;
      ctx.setLineDash([8, 4]);
      ctx.strokeRect(l, t, r - l, b - t);
      ctx.setLineDash([]);
    }
    const info = shown.value;
    if (
      editing.value ||
      !boxes.value ||
      !info?.image_width ||
      !info.image_height
    )
      return;
    const sx = w / info.image_width,
      sy = h / info.image_height;
    ctx.font = "600 12px sans-serif";
    ctx.lineWidth = 2;
    const labels: {
      left: number;
      top: number;
      tw: number;
      label: string;
      color: string;
    }[] = [];
    for (const person of info.persons ?? []) {
      const [l, t, r, b] = person.bbox.map((v, i) => v * (i % 2 ? sy : sx));
      const finding = info.findings?.find((a) => a.id === person.id);
      const color = !finding
        ? "#054b42"
        : finding.decision === "exempt"
          ? "#2976dd"
          : finding.status === "bare"
            ? "#b32628"
            : finding.status === "worn"
              ? "#087956"
              : "#92510d";
      ctx.strokeStyle = !finding
        ? "#54f4ce"
        : finding.decision === "exempt"
          ? "#2976dd"
          : finding.status === "bare"
            ? "#ff554e"
            : finding.status === "worn"
              ? "#54f4ce"
              : "#ffd05e";
      ctx.strokeRect(l, t, r - l, b - t);
      for (const box of finding?.hand_boxes ?? []) {
        const [x1, y1, x2, y2] = box.map((v, i) => v * (i % 2 ? sy : sx));
        ctx.strokeStyle = "#ff3838";
        ctx.strokeRect(x1, y1, x2 - x1, y2 - y1);
        ctx.fillStyle = "rgba(245,32,32,.22)";
        ctx.fillRect(x1, y1, x2 - x1, y2 - y1);
        ctx.fillStyle = "#b32628";
        ctx.fillRect(x1, Math.max(y1 - 18, 0), 35, 18);
        ctx.fillStyle = "white";
        ctx.fillText("裸手", x1 + 5, Math.max(y1 - 18, 0) + 13);
      }
      const label =
        "人员 " +
        person.id +
        " · " +
        (finding
          ? labelsByStatus[finding.status]
          : Math.round(person.confidence * 100) + "%");
      const tw = ctx.measureText(label).width + 12;
      const left = Math.max(0, Math.min(l, w - tw));
      const candidates = [t - 20, t - 42, b, b - 20, t, t - 64, t + 22];
      const top =
        candidates.find(
          (y) =>
            y >= 0 &&
            y + 20 <= h &&
            !labels.some(
              (other) =>
                left < other.left + other.tw + 2 &&
                left + tw + 2 > other.left &&
                Math.abs(y - other.top) < 22,
            ),
        ) ?? Math.max(0, Math.min(h - 20, t - 20));
      labels.push({ left, top, tw, label, color });
    }
    for (const { left, top, tw, label, color } of labels) {
      ctx.fillStyle = color;
      ctx.fillRect(left, top, tw, 20);
      ctx.fillStyle = "#fff";
      ctx.fillText(label, left + 6, top + 14);
    }
  }
  function point(e: PointerEvent) {
    const bounds = canvas.value!.getBoundingClientRect();
    return [
      (e.clientX - bounds.left - rect.x) / rect.w,
      (e.clientY - bounds.top - rect.y) / rect.h,
    ].map((v) => Math.round(v * 10000));
  }
  function down(e: PointerEvent) {
    if (!editing.value || !rect.w || pointer !== undefined || e.button !== 0)
      return;
    anchor = point(e);
    if (anchor.some((v) => v < 0 || v > 10000)) return;
    pointer = e.pointerId;
    canvas.value!.setPointerCapture(pointer);
    dragging.value = true;
    move(e);
  }
  function move(e: PointerEvent) {
    if (pointer !== e.pointerId || !rect.w) return;
    const [x, y] = point(e).map((v) => Math.max(0, Math.min(10000, v)));
    draft.value = [
      Math.min(anchor[0], x),
      Math.min(anchor[1], y),
      Math.max(anchor[0], x),
      Math.max(anchor[1], y),
    ];
  }
  function up(e: PointerEvent) {
    if (pointer !== e.pointerId) return;
    move(e);
    pointer = undefined;
    dragging.value = false;
  }
  const observer = new ResizeObserver(draw);
  onMounted(() => {
    observer.observe(canvas.value!);
    draw();
  });
  onUnmounted(() => observer.disconnect());
  watch(
    [shown, region, draft, boxes, editing, live, online, exact, pair],
    draw,
    { flush: "post" },
  );
  return {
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
  };
}
