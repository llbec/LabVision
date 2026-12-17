<script setup lang="ts">
import { ref } from "vue";
import type { Finding, Analysis } from "./overlay";
defineProps<{
  id: number;
  frame: Analysis;
  people: Finding[];
  raw?: boolean;
}>();
const failed = ref(false);
</script>
<template>
  <div class="image">
    <img
      :src="'/api/analysis/gloves/frame/' + id"
      alt="最近送检画面"
      @error="failed = true"
    />
    <span v-if="failed">画面已过期</span>
    <svg
      v-else-if="!raw"
      :viewBox="'0 0 ' + frame.image_width + ' ' + frame.image_height"
    >
      <g v-for="person in people" :key="person.id" :class="person.decision">
        <rect
          v-for="(box, i) in person.hand_boxes"
          :key="i"
          :x="box[0]"
          :y="box[1]"
          :width="box[2] - box[0]"
          :height="box[3] - box[1]"
        />
      </g>
    </svg>
  </div>
</template>
<style scoped>
.image {
  position: relative;
  background: #12273b;
  color: white;
}
img,
svg {
  width: 100%;
  display: block;
}
img {
  object-fit: contain;
  aspect-ratio: 16/9;
}
svg {
  position: absolute;
  inset: 0;
  height: 100%;
}
rect {
  fill: none;
  stroke: currentColor;
  stroke-width: 3;
  vector-effect: non-scaling-stroke;
}
.violation {
  color: #ff4848;
}
.exempt {
  color: #479bff;
}
.review {
  color: #ffd05e;
}
</style>
