<script setup lang="ts">
import { computed } from "vue";
export type AlertState = {
  policy: {
    enabled: boolean;
    trigger: number;
    recovery: number;
    absence_seconds: number;
  };
  active: boolean;
  state: string;
  pending: number;
  restoring: number;
  hits: number;
  duration: number;
  id: number;
  started_ms: number;
  last_violation_ms: number;
  closed?: string;
};
const props = defineProps<{
  alert?: AlertState;
  continuous?: boolean;
  issue: string;
}>();
const label = computed(() => {
  const a = props.alert;
  if (!a?.policy.enabled) return "自动预警未开启";
  if (!props.continuous) return "等待开启持续分析";
  if (props.issue) return props.issue;
  if (a.restoring)
    return "恢复确认中 " + a.restoring + " / " + a.policy.recovery;
  if (a.pending) return "违规确认中 " + a.pending + " / " + a.policy.trigger;
  if (a.state === "review") return "待复核";
  if (a.state === "empty")
    return a.active
      ? "无人确认中 · 连续 " + a.policy.absence_seconds + " 秒后解除"
      : "等待人员进入";
  if (a.state === "safe") return "正常监测";
  if (a.state === "violation" && a.active) return "持续违规";
  return "等待有效分析结果";
});
const time = (ms: number) =>
  new Date(ms).toLocaleTimeString("zh-CN", { hour12: false });
const duration = (s: number) =>
  [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60]
    .map((v) => String(v).padStart(2, "0"))
    .join(":");
</script>
<template>
  <div
    class="banner"
    :class="{
      danger: alert?.active,
      warn: issue || alert?.pending || alert?.state === 'review',
      ok:
        !issue && continuous && alert?.policy.enabled && alert.state === 'safe',
    }"
  >
    <strong aria-live="polite"
      >{{ alert?.active ? "未佩戴手套预警 #" + alert.id + " · " : ""
      }}{{ label }}</strong
    >
    <span v-if="alert?.active"
      >触发 {{ time(alert.started_ms) }}　最近违规
      {{ time(alert.last_violation_ms) }}　持续
      {{ duration(alert.duration) }}　违规 {{ alert.hits }} 帧</span
    >
    <span v-else-if="alert?.closed"
      >上次预警 #{{ alert.id }} 已结束 · {{ alert.closed }}</span
    >
    <span v-else>仅持续分析参与预警</span>
  </div>
</template>
<style scoped>
.banner {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: space-between;
  border-left: 4px solid currentColor;
  background: #e8eff9;
  color: #455c7c;
  border-radius: 7px;
  padding: 13px 16px;
  margin-top: 12px;
  font-size: 14px;
}
span {
  font-variant-numeric: tabular-nums;
  font-size: 13px;
}
.ok {
  background: #e4f7ef;
  color: #087553;
}
.warn {
  background: #fff3d8;
  color: #92510d;
}
.danger {
  background: #ffebeb;
  color: #ab252d;
}
</style>
