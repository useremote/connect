import { deviceById, getState, sessionSettingsFor, setState } from "./store";
import type { StreamStats } from "./types";

export interface ViewerStats extends StreamStats {
  phase: "Connecting" | "Connected" | "Reconnecting" | "Disconnected";
  displayId?: number;
  access?: string;
  audioAvailable?: boolean;
  endedReason?: string;
}

function publish(id: string, stats: ViewerStats) {
  setState(s => ({ streamStats: { ...s.streamStats, [id]: stats } }));
}

interface Player {
  canvas: HTMLCanvasElement;
  close(): void;
  sound(on: boolean): void;
  send(line: string): void;
  access: string;
  /** Set by mountStream: called when a running stream drops for a reason worth reconnecting after. */
  onDrop?: () => void;
}

// Server close codes (apps/dashboard/server/devices.ts). Host offline and network drops are retried.
const retryable = (code: number) => code === 4012 || code === 1006 || code === 1001;
function closeReason(code: number) {
  switch (code) {
    case 4003: return "You don't have access to this device.";
    case 4009: return "Someone else is streaming this device.";
    case 4012: return "The device is offline.";
    case 1006: case 1001: return "The connection to the dashboard was lost.";
    default: return "The session ended or access is no longer available.";
  }
}
const players = new Map<string, Player>();

export function closeStream(id: string) {
  players.get(id)?.close();
}

export function monitorOptions(id: string) {
  const displays = deviceById(id)?.displays?.filter(d => /^(0|[1-9]\d?)$/.test(d.id)) ?? [];
  return displays.length > 1 ? [{ id: "-1", label: "Primary monitor" }, ...displays] : displays;
}

export function selectDisplay(id: string, display: string) {
  if (!monitorOptions(id).some(d => d.id === display)) return;
  players.get(id)?.send("display " + display);
}

export function playSound(id: string, on: boolean) {
  players.get(id)?.sound(on);
}

export function sendKeys(id: string, combo: string) {
  const p = players.get(id);
  if (!p || p.access !== "full") throw new Error("Full Access is required.");
  if (combo === "Ctrl+Alt+Del") return p.send("attention");
  const keys: Record<string, number[]> = { "Ctrl+Shift+Esc": [17, 16, 27], "Alt+Tab": [18, 9], "Win+L": [91, 76], PrtSc: [44] };
  const codes = keys[combo];
  if (!codes) throw new Error("Unknown shortcut.");
  for (const code of codes) p.send("down " + code);
  for (const code of codes.reverse()) p.send("up " + code);
}

function input(id: string, player: Player) {
  const { canvas, send } = player;
  const prefs = () => sessionSettingsFor(id);
  const held = new Set<number>();
  const buttons = new Set<number>();
  const key = (e: KeyboardEvent) => {
    if (e.keyCode < 8 || e.keyCode > 254 || e.repeat || e.isComposing) return;
    e.preventDefault();
    const vk = prefs().cmd_ctrl_swap ? ({ 17: 91, 91: 17, 93: 17 } as Record<number, number>)[e.keyCode] ?? e.keyCode : e.keyCode;
    if (e.type === "keydown") held.add(vk);
    else held.delete(vk);
    send((e.type === "keydown" ? "down " : "up ") + vk);
  };
  canvas.onkeydown = canvas.onkeyup = key;
  canvas.onblur = () => {
    for (const vk of held) send("up " + vk);
    for (const b of buttons) send("release " + b);
    held.clear();
    buttons.clear();
  };
  canvas.oncontextmenu = e => e.preventDefault();
  let x = 0, y = 0;
  const move = (e: PointerEvent) => {
    const s = prefs();
    const touch = e.pointerType === "touch";
    if (document.pointerLockElement || (touch && !s.touch_screen)) {
      const scale = touch ? s.touch_sensitivity : s.mouse_sensitivity;
      const dx = touch ? e.clientX - x : e.movementX;
      const dy = touch ? e.clientY - y : e.movementY;
      send("relative " + Math.round(dx * scale) + " " + Math.round(dy * scale));
    } else {
      const rect = canvas.getBoundingClientRect();
      const scale = Math.min(rect.width / canvas.width, rect.height / canvas.height);
      const coordinate = (p: number, size: number, pixels: number) =>
        Math.round(10000 * Math.min(1, Math.max(0, .5 + (p - size / 2) / (pixels * scale))));
      send("move " + coordinate(e.clientX - rect.left, rect.width, canvas.width) + " " + coordinate(e.clientY - rect.top, rect.height, canvas.height));
    }
    x = e.clientX;
    y = e.clientY;
  };
  canvas.onpointermove = move;
  canvas.onpointerdown = e => {
    canvas.focus();
    canvas.setPointerCapture(e.pointerId);
    x = e.clientX;
    y = e.clientY;
    move(e);
    if (e.button >= 0 && e.button <= 4) {
      buttons.add(e.button + 1);
      send("press " + (e.button + 1));
    }
  };
  canvas.onpointerup = e => {
    if (buttons.delete(e.button + 1)) send("release " + (e.button + 1));
  };
  canvas.onpointercancel = () => canvas.blur();
  canvas.onwheel = e => {
    e.preventDefault();
    send("wheel " + Math.sign(e.deltaY) * (prefs().invert_wheel ? 120 : -120));
  };
}

// Resolve Connect only after an actual decoded frame. No session credentials in URLs.
export async function connectStream(id: string, signal?: AbortSignal): Promise<void> {
  closeStream(id);
  if (!window.VideoDecoder) return Promise.reject(new Error("This browser needs WebCodecs to display the remote screen."));
  const prefs = sessionSettingsFor(id);
  const device = deviceById(id);
  const algorithm = () => {
    const settings = sessionSettingsFor(id);
    if (settings.power_save || settings.video_enhancement !== "on") return "off";
    return settings.video_enhancement_algo === "auto" ? "gl-fsr1" : settings.video_enhancement_algo;
  };
  let canvas = document.createElement("canvas");
  let renderer;
  if (algorithm() !== "off") {
    try {
      const { WebGlRenderer } = await import("../../../../engine/backend/headless/stream/renderers/WebGlRenderer.js");
      renderer = await WebGlRenderer.create(canvas, {
        algo: algorithm(), desynchronized: prefs.tearing_enabled,
        videoCodec: device?.settings.video_codec ?? "h264", yuv444: !!device?.settings.chroma_444_enabled,
      });
    } catch {
      // The browser can reject GPU contexts, including on battery-saving devices.
      canvas = document.createElement("canvas");
    }
  }
  const gpu = renderer;
  if (signal?.aborted) { gpu?.dispose(); throw new Error("Connection cancelled."); }
  return new Promise((resolve, reject) => {
    const socket = new WebSocket("/api/stream/" + id);
    socket.binaryType = "arraybuffer";
    canvas.className = "block size-full touch-none object-contain";
    canvas.setAttribute("aria-label", "Remote desktop");
    canvas.tabIndex = 0;
    const ctx = gpu ? null : canvas.getContext("2d", { alpha: false, desynchronized: prefs.tearing_enabled })!;
    let started = false, closed = false, enabled = true, nextAudio = 0;
    let frames = 0, bytesReceived = 0, dropped = 0, last = 0, drawing = false;
    let pingAt: number | undefined, latencyMs: number | undefined;
    let interval: ReturnType<typeof setInterval> | undefined;
    let displayId = device?.settings.displayId;
    let rates: StreamStats = {};
    function report() {
      if (!started || closed) return;
      publish(id, {
        phase: "Connected", connection: "WebSocket", codec, decoder: "WebCodecs",
        resolution: canvas.dataset.decodedSize?.replace("x", " x "), ...rates,
        droppedFrames: String(dropped), latencyMs, displayId, access: player.access, audioAvailable: !!audio,
      });
    }
    function sample() {
      const now = performance.now();
      const elapsed = now - last;
      rates = { fps: Math.round(frames * 1000 / elapsed), bitrate: (bytesReceived * 8 / elapsed / 1000).toFixed(2) + " Mbps" };
      frames = bytesReceived = 0;
      last = now;
      if (pingAt === undefined) {
        pingAt = now;
        player.send("ping");
      } else if (now - pingAt > 5000) latencyMs = undefined;
      report();
    }
    let audio: AudioDecoder | undefined, output: AudioContext | undefined;
    let codec = "";
    const timeout = setTimeout(() => finish("No video received from the host.", true), 20000);
    function finish(reason?: string, retry = false, code?: number) {
      if (closed) return;
      closed = true;
      clearInterval(interval);
      publish(id, { phase: "Disconnected", endedReason: started && !retry ? reason : undefined });
      clearTimeout(timeout);
      signal?.removeEventListener("abort", cancel);
      socket.close();
      if (decoder.state !== "closed") decoder.close();
      if (audio && audio.state !== "closed") audio.close();
      void output?.close();
      gpu?.dispose();
      players.delete(id);
      if (reason && canvas.parentElement) {
        const notice = document.createElement("p");
        notice.className = "grid h-full place-items-center text-sm text-white";
        notice.role = "alert";
        notice.textContent = reason;
        canvas.replaceWith(notice);
      } else canvas.remove();
      if (!started) reject(Object.assign(new Error(reason ?? "Connection cancelled."), { retry, code }));
    }
    const cancel = () => finish();
    const player: Player = {
      canvas, close: cancel, access: "view",
      sound(on) { enabled = on; if (on) void output?.resume(); },
      send(line) { if (socket.readyState === WebSocket.OPEN) socket.send(line); },
    };
    const decoder = new VideoDecoder({
      error: () => finish("This browser could not decode the stream."),
      output(frame) {
        // Avoid overlapping asynchronous GPU uploads. Keep decoding reference frames.
        if (closed || drawing) {
          dropped++;
          frame.close();
          return;
        }
        const width = frame.displayWidth, height = frame.displayHeight;
        if (gpu) {
          gpu.setAlgo(algorithm());
          gpu.setOutputSize(Math.round((canvas.clientWidth || innerWidth) * devicePixelRatio), Math.round((canvas.clientHeight || innerHeight) * devicePixelRatio));
          drawing = true;
          void gpu.draw(frame).catch(() => finish("Could not render the video frame.")).finally(() => { drawing = false; });
        } else {
          if (canvas.width !== width || canvas.height !== height) {
            canvas.width = width;
            canvas.height = height;
          }
          ctx!.drawImage(frame, 0, 0);
          frame.close();
        }
        canvas.dataset.decodedSize = width + "x" + height;
        if (started) frames++;
        else {
          started = true;
          last = performance.now();
          bytesReceived = 0;
          interval = setInterval(sample, 1000);
          report();
          clearTimeout(timeout);
          signal?.removeEventListener("abort", cancel);
          resolve();
        }
      },
    });
    players.set(id, player);
    signal?.addEventListener("abort", cancel, { once: true });
    socket.onopen = () => socket.send(JSON.stringify({ ...prefs, screenWidth: Math.round(innerWidth * devicePixelRatio), screenHeight: Math.round(innerHeight * devicePixelRatio), touch: navigator.maxTouchPoints > 0 }));
    socket.onclose = event => {
      const retry = retryable(event.code);
      if (retry && started && player.onDrop && !closed) {
        const drop = player.onDrop;
        finish();
        drop();
        return;
      }
      finish(closeReason(event.code), retry, event.code);
    };
    // An error is always followed by close, which carries the reason.
    socket.onerror = () => {};
    socket.onmessage = event => {
      if (closed) return;
      if (typeof event.data === "string") {
        let intro;
        try { intro = JSON.parse(event.data); } catch { return finish("Invalid stream response."); }
        if (!intro || typeof intro !== "object") return finish("Invalid stream response.");
        if (intro.pong === true) {
          if (pingAt !== undefined) {
            latencyMs = Math.round(performance.now() - pingAt);
            pingAt = undefined;
            report();
          }
          return;
        }
        if (Number.isInteger(intro.displayId)) displayId = intro.displayId;
        if (codec) return report();
        if (!["view", "user", "full"].includes(intro.access) || !["h264", "hevc", "av1"].includes(intro.codec))
          return finish("Invalid stream response.");
        player.access = intro.access;
        if (intro.access !== "view") input(id, player);
        codec = intro.codec;
        decoder.configure({ codec: codec === "hevc" ? "hev1.1.6.L153.B0" : codec === "av1" ? "av01.0.12M.08" : "avc1.640033", optimizeForLatency: !prefs.power_save });
        if (window.AudioDecoder) {
          output = new AudioContext({ latencyHint: "interactive" });
          canvas.addEventListener("pointerdown", () => void output?.resume());
          audio = new AudioDecoder({
            error: () => { audio = undefined; report(); },
            output(data) {
              try {
                if (!enabled || !output || output.state !== "running") return;
                const buffer = output.createBuffer(data.numberOfChannels, data.numberOfFrames, data.sampleRate);
                for (let i = 0; i < data.numberOfChannels; i++) data.copyTo(buffer.getChannelData(i), { planeIndex: i, format: "f32-planar" });
                const node = output.createBufferSource();
                node.buffer = buffer;
                node.connect(output.destination);
                nextAudio = Math.max(output.currentTime, nextAudio);
                if (nextAudio - output.currentTime < .2) { node.start(nextAudio); nextAudio += buffer.duration; }
              } finally { data.close(); }
            },
          });
          audio.configure({ codec: "opus", sampleRate: 48000, numberOfChannels: 2 });
        }
        return;
      }
      const bytes = new Uint8Array(event.data);
      const timestamp = Math.round(performance.now() * 1000);
      const data = bytes.subarray(1);
      if (bytes[0] === 3) audio?.decode(new EncodedAudioChunk({ type: "key", timestamp, data }));
      else {
        bytesReceived += data.byteLength;
        decoder.decode(new EncodedVideoChunk({ type: bytes[0] === 1 ? "key" : "delta", timestamp, data }));
      }
    };
  });
}

const MAX_RETRIES = 8; // about a minute with backoff

export function mountStream(id: string, el: HTMLElement) {
  const controller = new AbortController();
  let attached: Player | undefined;
  let alive = true, timer: ReturnType<typeof setTimeout> | undefined;
  const notice = (text: string) => {
    const p = document.createElement("p");
    p.className = "grid h-full place-items-center text-sm text-white";
    p.role = "status";
    p.textContent = text;
    el.replaceChildren(p);
  };
  const attach = () => {
    const player = players.get(id);
    if (!alive || !player) return;
    attached = player;
    player.onDrop = () => schedule(1);
    el.replaceChildren(player.canvas);
    player.canvas.focus();
  };
  const schedule = (attempt: number) => {
    if (!alive) return;
    publish(id, { phase: "Reconnecting" });
    notice("Connection lost. Reconnecting (" + attempt + " of " + MAX_RETRIES + ")");
    timer = setTimeout(() => run(attempt), Math.min(1000 * 2 ** (attempt - 1), 15000));
  };
  const run = (attempt: number) => {
    if (!alive) return;
    connectStream(id, controller.signal).then(attach, async (e: Error & { retry?: boolean; code?: number }) => {
      if (!alive) return;
      // Browsers expose an HTTP upgrade refusal as 1006, just like a network failure.
      if (e.retry && e.code === 1006) {
        try {
          const response = await fetch("/api/dashboard", { cache: "no-store", signal: AbortSignal.any([controller.signal, AbortSignal.timeout(5000)]) });
          if (response.status === 401 || response.status === 403 ||
              (response.ok && !(await response.json()).devices.some((d: { id: string }) => d.id === id))) {
            e = new Error(closeReason(4003));
          }
        } catch { /* The dashboard may still be offline. */ }
        if (!alive) return;
      }
      if (e.retry && attempt < MAX_RETRIES) schedule(attempt + 1);
      else {
        publish(id, { phase: "Disconnected" });
        notice(e.message);
      }
    });
  };
  // Connect resolves before the session page mounts. Preserve a terminal close in that gap.
  const previous = getState().streamStats[id] as ViewerStats | undefined;
  if (players.has(id)) attach();
  else if (previous?.endedReason) notice(previous.endedReason);
  else {
    publish(id, { phase: "Connecting" });
    notice("Connecting...");
    run(0);
  }
  return () => {
    alive = false;
    clearTimeout(timer);
    controller.abort();
    attached?.close();
  };
}
