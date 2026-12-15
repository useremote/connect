// The viewer's side of clipboard text and file transfer. stream.ts hands over every `{"transfer":...}` frame and
// every file frame; this module answers on the same socket. Nothing happens without a click here: the person
// types or pastes the text to send, picks the file in the browser, and accepts each file the computer offers.
// Received files download as plain data and are never opened. See packages/shared/transfer.ts.
import { useSyncExternalStore } from "react";
import {
  CHUNK_BYTES, FILE_MAX_BYTES, FRAME_DOWN, FRAME_UP, WINDOW_BYTES, newXid, parseMessage, reasonText, safeName, validClip, xidBytes, xidHex,
  type Abilities, type Message,
} from "@remote/shared/transfer";
import { toasts } from "./store";

export type TransferJob = {
  xid: string;
  /** True when this browser sends the file. */
  up: boolean;
  name: string;
  size: number;
  /** Bytes the receiver has confirmed (sending) or received (receiving). */
  bytes: number;
  /** waiting: for the computer to accept. asking: for you to accept. */
  phase: "waiting" | "asking" | "running" | "finishing";
};
export type TransferView = {
  abilities: Abilities;
  clip?: "sending" | "reading";
  /** Text read from the computer, waiting for you to copy it. */
  copied?: string;
  job?: TransferJob;
};

type Session = {
  id: string;
  socket: WebSocket;
  view: TransferView;
  file?: File;
  sent: number;
  pumping: boolean;
  parts: Uint8Array[];
  acknowledged: number;
};

const NONE: Abilities = { clipboardIn: false, clipboardOut: false, filesIn: false, filesOut: false };
const EMPTY: TransferView = { abilities: NONE };
/** Receivers acknowledge at least this often. */
const ACK_EVERY = 256 * 1024;
/** Browser-side queue past which the sender waits, so input and pings never sit behind file bytes. */
const SOCKET_HIGH = 128 * 1024;

const sessions = new Map<string, Session>();
const listeners = new Set<() => void>();
const emit = () => listeners.forEach(l => l());
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));

export function useTransfer(id: string): TransferView {
  return useSyncExternalStore(subscribe, () => sessions.get(id)?.view ?? EMPTY);
}

function change(s: Session, next: Partial<TransferView>) {
  s.view = { ...s.view, ...next };
  emit();
}

function notify(title: string, error = false) {
  toasts.add({ title, timeout: error ? 8000 : 5000 });
}

function send(s: Session, msg: Message) {
  if (s.socket.readyState === WebSocket.OPEN) s.socket.send(JSON.stringify({ transfer: msg }));
}

/** The session for this socket. A new socket (a reconnect) starts over: a transfer never spans two streams. */
function bind(id: string, socket: WebSocket): Session {
  const current = sessions.get(id);
  if (current?.socket === socket) return current;
  const s: Session = { id, socket, view: EMPTY, sent: 0, pumping: false, parts: [], acknowledged: 0 };
  sessions.set(id, s);
  socket.addEventListener("close", () => {
    if (sessions.get(id) !== s) return;
    sessions.delete(id);
    if (s.view.job) notify(`${s.view.job.name} was not transferred because the session ended.`, true);
    emit();
  });
  emit();
  return s;
}

function endJob(s: Session, notice?: string, error = false) {
  s.file = undefined;
  s.parts = [];
  s.sent = s.acknowledged = 0;
  change(s, { job: undefined });
  if (notice) notify(notice, error);
}

/** A `transfer` text frame from the dashboard. */
export function transferMessage(id: string, socket: WebSocket, raw: unknown) {
  const s = bind(id, socket);
  const msg = parseMessage(raw);
  if (!msg) return;
  const job = s.view.job;
  const mine = job && "xid" in msg && msg.xid === job.xid ? job : undefined;
  switch (msg.t) {
    case "hello": {
      const abilities = { clipboardIn: msg.clipboardIn, clipboardOut: msg.clipboardOut, filesIn: msg.filesIn, filesOut: msg.filesOut };
      return change(s, { abilities, ...(abilities.clipboardOut ? {} : { copied: undefined }) });
    }
    case "clip-done":
      change(s, { clip: undefined });
      return notify("Text sent to the computer's clipboard");
    case "clip":
      return change(s, { clip: undefined, copied: s.view.clip === "reading" ? msg.text : s.view.copied });
    case "error":
      if (msg.xid && mine) endJob(s);
      else change(s, { clip: undefined });
      return notify(reasonText(msg.reason), true);
    case "accept":
      if (!mine?.up || mine.phase !== "waiting") return;
      change(s, { job: { ...mine, phase: "running" } });
      return void pump(s);
    case "reject":
      if (!mine?.up) return;
      return endJob(s, `${mine.name} was declined. ${reasonText(msg.reason)}`, true);
    case "ack":
      if (!mine?.up || mine.phase === "waiting" || msg.bytes < mine.bytes || msg.bytes > s.sent) return;
      change(s, { job: { ...mine, bytes: msg.bytes } });
      return void pump(s);
    case "complete":
      if (!mine?.up || mine.phase !== "finishing") return;
      return endJob(s, `${mine.name} was saved on the computer as ${msg.name}`);
    case "cancel":
      if (!mine) return;
      return endJob(s, `${mine.name} was not transferred. ${reasonText(msg.reason)}`, msg.reason !== "cancelled");
    case "offer":
      if (job || !s.view.abilities.filesOut) return send(s, { t: "reject", xid: msg.xid, reason: job ? "busy" : "denied" });
      return change(s, { job: { xid: msg.xid, up: false, name: msg.name, size: msg.size, bytes: 0, phase: "asking" } });
    case "done": {
      if (!mine || mine.up || mine.phase !== "running") return;
      if (mine.bytes !== mine.size) {
        send(s, { t: "cancel", xid: mine.xid, reason: "failed" });
        return endJob(s, `${mine.name} arrived incomplete.`, true);
      }
      save(mine.name, s.parts);
      send(s, { t: "complete", xid: mine.xid, name: mine.name });
      return endJob(s, `${mine.name} downloaded`);
    }
  }
}

/** A file frame from the dashboard: `[FRAME_DOWN][xid 8][data]`. */
export function transferFrame(id: string, socket: WebSocket, frame: Uint8Array) {
  const s = sessions.get(id);
  const job = s?.socket === socket ? s.view.job : undefined;
  if (!s || !job || job.up || job.phase !== "running" || frame[0] !== FRAME_DOWN || xidHex(frame.subarray(1, 9)) !== job.xid) return;
  const data = frame.slice(9);
  const bytes = job.bytes + data.byteLength;
  if (!data.byteLength || data.byteLength > CHUNK_BYTES || bytes > job.size) {
    send(s, { t: "cancel", xid: job.xid, reason: "failed" });
    return endJob(s, `${job.name} could not be received.`, true);
  }
  s.parts.push(data);
  change(s, { job: { ...job, bytes } });
  if (bytes - s.acknowledged >= ACK_EVERY || bytes === job.size) {
    s.acknowledged = bytes;
    send(s, { t: "ack", xid: job.xid, bytes });
  }
}

/** Downloads as opaque data under the checked name. The browser decides where it goes, and nothing opens it. */
function save(name: string, parts: Uint8Array[]) {
  const url = URL.createObjectURL(new Blob(parts as BlobPart[], { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.rel = "noopener";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

async function pump(s: Session) {
  if (s.pumping) return;
  s.pumping = true;
  try {
    for (;;) {
      const job = s.view.job;
      const file = s.file;
      if (!job?.up || job.phase !== "running" || !file || sessions.get(s.id) !== s) return;
      if (s.sent >= job.size) {
        change(s, { job: { ...job, phase: "finishing" } });
        return send(s, { t: "done", xid: job.xid });
      }
      const length = Math.min(CHUNK_BYTES, job.size - s.sent);
      if (s.sent + length - job.bytes > WINDOW_BYTES) return; // the next ack resumes
      if (s.socket.bufferedAmount > SOCKET_HIGH) {
        await new Promise(r => setTimeout(r, 25));
        continue;
      }
      const data = new Uint8Array(await file.slice(s.sent, s.sent + length).arrayBuffer());
      // The transfer may have ended while the file was read.
      if (s.view.job?.xid !== job.xid || s.socket.readyState !== WebSocket.OPEN) return;
      const frame = new Uint8Array(9 + data.byteLength);
      frame[0] = FRAME_UP;
      frame.set(xidBytes(job.xid), 1);
      frame.set(data, 9);
      s.socket.send(frame);
      s.sent += data.byteLength;
    }
  } catch {
    const job = s.view.job;
    if (job) {
      send(s, { t: "cancel", xid: job.xid, reason: "failed" });
      endJob(s, `${job.name} could not be read.`, true);
    }
  } finally {
    s.pumping = false;
  }
}

function active(id: string) {
  const s = sessions.get(id);
  return s && s.socket.readyState === WebSocket.OPEN ? s : undefined;
}

/** Sends text to the computer's clipboard. The text comes from what the person typed or pasted. */
export function sendText(id: string, text: string): string | undefined {
  const s = active(id);
  if (!s?.view.abilities.clipboardIn) return reasonText("unavailable");
  if (!text) return "Enter the text to send.";
  if (!validClip(text)) return "That text is too long to send. The limit is 64 KB.";
  if (s.view.clip) return reasonText("busy");
  change(s, { clip: "sending" });
  send(s, { t: "clip-put", text });
}

/** Asks for the computer's clipboard text. It arrives in `copied`, for the person to copy. */
export function readText(id: string) {
  const s = active(id);
  if (!s?.view.abilities.clipboardOut || s.view.clip) return;
  change(s, { clip: "reading", copied: undefined });
  send(s, { t: "clip-get" });
}

export function forgetCopied(id: string) {
  const s = sessions.get(id);
  if (s) change(s, { copied: undefined });
}

export function sendFile(id: string, file: File): string | undefined {
  const s = active(id);
  if (!s?.view.abilities.filesIn) return reasonText("unavailable");
  if (s.view.job) return reasonText("busy");
  if (file.size > FILE_MAX_BYTES) return "That file is too large. The limit is 256 MB.";
  const name = safeName(file.name) || "file";
  const xid = newXid();
  s.file = file;
  s.sent = 0;
  change(s, { job: { xid, up: true, name, size: file.size, bytes: 0, phase: "waiting" } });
  send(s, { t: "offer", xid, name, size: file.size });
}

/** Your answer to a file the computer offers. */
export function answerOffer(id: string, accept: boolean) {
  const s = sessions.get(id);
  const job = s?.view.job;
  if (!s || !job || job.up || job.phase !== "asking") return;
  if (!accept) {
    send(s, { t: "reject", xid: job.xid, reason: "cancelled" });
    return endJob(s);
  }
  s.parts = [];
  s.acknowledged = 0;
  change(s, { job: { ...job, phase: "running" } });
  send(s, { t: "accept", xid: job.xid });
}

export function cancelTransfer(id: string) {
  const s = sessions.get(id);
  const job = s?.view.job;
  if (!s || !job) return;
  send(s, { t: "cancel", xid: job.xid, reason: "cancelled" });
  endJob(s);
}

export function formatBytes(bytes: number) {
  if (bytes < 1024) return bytes + " bytes";
  if (bytes < 1024 * 1024) return Math.round(bytes / 1024) + " KB";
  return (bytes / 1024 / 1024).toFixed(1) + " MB";
}
