import { ref, computed, watch } from "vue";

export function usePreview() {
  const video = ref<HTMLVideoElement>(),
    endpoint = ref(""),
    mode = ref("auto"),
    live = ref(false),
    details = ref("");
  const url = computed(() => (mode.value === "auto" ? endpoint.value : ""));
  watch(
    url,
    (address, _, cleanup) => {
      live.value = false;
      details.value =
        mode.value === "jpeg" ? "JPEG 兼容模式" : "连续预览不可用 · JPEG";
      if (!address || !window.RTCPeerConnection) return;
      let stopped = false,
        retries = 0,
        timer = 0;
      let dispose = () => {};
      cleanup(() => {
        stopped = true;
        clearTimeout(timer);
        dispose();
        live.value = false;
      });
      async function connect() {
        details.value = "WebRTC 连接中 · JPEG";
        const abort = new AbortController();
        let peer: RTCPeerConnection | undefined,
          session = "",
          interval = 0;
        function close() {
          if (abort.signal.aborted) return;
          abort.abort();
          clearInterval(interval);
          clearTimeout(timer);
          peer?.close();
          if (video.value) video.value.srcObject = null;
          if (session)
            void fetch(session, { method: "DELETE", keepalive: true }).catch(
              () => {},
            );
        }
        dispose = close;
        function fail(reason: string) {
          if (stopped || abort.signal.aborted) return;
          close();
          live.value = false;
          const delay = Math.min(30, 2 ** Math.min(5, ++retries));
          details.value = reason + " · JPEG · " + delay + " 秒后重试";
          timer = window.setTimeout(connect, delay * 1000);
        }
        timer = window.setTimeout(() => fail("视频首帧超时"), 16000);
        try {
          const pc = (peer = new RTCPeerConnection({ iceServers: [] }));
          pc.addTransceiver("video", { direction: "recvonly" });
          pc.ontrack = ({ track }) => {
            if (!video.value || abort.signal.aborted) return;
            video.value.srcObject = new MediaStream([track]);
            void video.value.play().catch(() => fail("播放失败"));
          };
          pc.onconnectionstatechange = () => {
            if (pc.connectionState === "failed") fail("WebRTC 断开");
          };
          await pc.setLocalDescription(await pc.createOffer());
          if (pc.iceGatheringState !== "complete") {
            await new Promise<void>((resolve) => {
              const end = () => {
                clearTimeout(timeout);
                resolve();
              };
              const timeout = setTimeout(end, 1500);
              pc.onicegatheringstatechange = () => {
                if (pc.iceGatheringState === "complete") end();
              };
            });
          }
          if (abort.signal.aborted) return;
          const response = await fetch(address, {
            method: "POST",
            headers: { "Content-Type": "application/sdp" },
            body: pc.localDescription!.sdp,
            signal: abort.signal,
            redirect: "error",
          });
          if (!response.ok) return fail("WHEP " + response.status);
          const location = response.headers.get("Location");
          if (location) {
            const target = new URL(location, address);
            if (target.origin === new URL(address).origin)
              session = target.href;
          }
          await pc.setRemoteDescription({
            type: "answer",
            sdp: await response.text(),
          });
          if (abort.signal.aborted) return;
          let last = performance.now(),
            changed = last,
            frames = 0;
          interval = window.setInterval(async () => {
            if (abort.signal.aborted) return;
            try {
              const stats = await pc.getStats();
              if (abort.signal.aborted) return;
              const now = performance.now(),
                el = video.value;
              stats.forEach((row) => {
                if (
                  row.type !== "inbound-rtp" ||
                  row.kind !== "video" ||
                  !el ||
                  el.readyState < 2 ||
                  !row.framesDecoded
                )
                  return;
                if (row.framesDecoded > frames) {
                  changed = now;
                  if (!live.value) {
                    clearTimeout(timer);
                    live.value = true;
                    retries = 0;
                  }
                }
                const fps =
                  frames === 0
                    ? "…"
                    : Math.round(
                        ((row.framesDecoded - frames) * 1000) / (now - last),
                      );
                last = now;
                frames = row.framesDecoded;
                const codec =
                  stats.get(row.codecId)?.mimeType?.split("/")[1] || "视频";
                details.value =
                  "WebRTC · " +
                  codec +
                  " · " +
                  el.videoWidth +
                  "×" +
                  el.videoHeight +
                  " · " +
                  fps +
                  " fps";
              });
              if (live.value && now - changed > 3500) fail("视频停滞");
            } catch {
              fail("视频统计异常");
            }
          }, 1000);
        } catch {
          fail("WebRTC 协商失败");
        }
      }
      void connect();
    },
    { flush: "sync" },
  );
  return { video, endpoint, mode, live, details };
}
