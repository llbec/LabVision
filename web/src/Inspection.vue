<script setup lang="ts">
import { ref } from "vue";
import { labelsByStatus, type Finding, type Analysis } from "./overlay";
defineProps<{ id: number; frame: Analysis; people: Finding[] }>();
const activities: Record<string, string> = {
  computer: "仅操作电脑",
  experiment: "实验操作",
  mixed: "电脑与实验操作",
  other: "其他活动",
  unknown: "活动不明",
};
const decisions = {
  safe: "合规",
  exempt: "豁免",
  violation: "违规",
  review: "待复核",
};
import FrameImage from "./FrameImage.vue";
function expand() {
  expanded.value = true;
  dialog.value?.showModal();
}
const raw = ref(false);
const expanded = ref(false);
const dialog = ref<HTMLDialogElement>();
</script>
<template>
  <button class="shot" @click="expand" aria-label="放大送检画面">
    <FrameImage :id="id" :frame="frame" :people="people" />
  </button>
  <dialog ref="dialog" @close="expanded = false">
    <div class="toolbar">
      <button @click="raw = !raw">{{ raw ? "显示标注" : "查看原图" }}</button
      ><button @click="dialog?.close()">关闭</button>
    </div>
    <FrameImage
      v-if="expanded"
      :id="id"
      :frame="frame"
      :people="people"
      :raw="raw"
    />
  </dialog>
  <small
    >送检帧 #{{ frame.frame_id }} ·
    {{ new Date(frame.received_ms!).toLocaleTimeString("zh-CN") }} ·
    {{ people.length }} 人</small
  >
  <details v-for="person in people" :key="person.id">
    <summary>
      <b>人员 {{ person.id }} · {{ labelsByStatus[person.status] }}</b>
      <strong :class="person.decision">{{
        decisions[person.decision ?? "review"]
      }}</strong>
      <div>{{ activities[person.activity ?? "unknown"] }}</div>
    </summary>
    <p>{{ person.reason }}</p>
    <p v-if="person.activity_reason">{{ person.activity_reason }}</p>
  </details>
</template>
<style scoped>
.shot {
  position: relative;
  display: block;
  background: #12273b;
  padding: 0;
  width: 100%;
  border: none;
  cursor: zoom-in;
  border-radius: 8px;
  overflow: hidden;
  color: white;
}
details {
  padding: 8px 0;
  border-top: 1px solid #e5ebf0;
  font-size: 14px;
}
summary {
  cursor: pointer;
  color: #19334b;
}
summary div,
p,
small {
  color: #536981;
  line-height: 1.55;
}
small {
  display: block;
  padding: 8px 0;
}
strong {
  float: right;
}
.safe {
  color: #087956;
}
.violation {
  color: #df3333;
}
.exempt {
  color: #2371de;
}
.review {
  color: #a16105;
}
dialog {
  width: min(90vw, 140vh);
  border: none;
  border-radius: 12px;
}
dialog::backdrop {
  background: #0f2234aa;
}
.toolbar {
  display: flex;
  justify-content: space-between;
  margin-bottom: 10px;
}
.toolbar button {
  padding: 6px 14px;
  cursor: pointer;
}
</style>
