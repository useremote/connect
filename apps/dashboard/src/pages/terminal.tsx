// The owner's terminal on a paired computer (server/terminal.ts, apps/desktop/src/terminal.rs). Owner only: the
// server refuses anyone else, and the computer must allow it in Remote there. Leaving the page ends the terminal.
import { memo, useCallback, useEffect, useRef, useState, type ClipboardEvent, type CompositionEvent, type FormEvent, type KeyboardEvent } from "react";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Empty } from "@cloudflare/kumo/components/empty";
import { FingerprintIcon, IdentificationCardIcon, StopIcon, TerminalWindowIcon } from "@phosphor-icons/react";
import {
  Bucket, INPUT_BURST_BYTES, INPUT_BYTES_PER_SECOND, INPUT_MAX_BYTES, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, PASTE_MAX_BYTES, utf8Bytes,
} from "@remote/shared/terminal";
import { authenticatePasskey, call, ReverificationRequired } from "../lib/remote-backend";
import type { AuthSettings } from "../lib/types";
import { AuthenticatorCode, CurrentPassword } from "./sign-in";
import { navigate } from "../lib/router";
import { toasts, useStore } from "../lib/store";
import { chunks, keyInput, LEAVE_KEY, leavesTerminal, PALETTE, Screen, type Cell, type Style } from "../lib/vt";
import { LocalTimestamp, PageHeader } from "../components/common";
import { AppShell } from "../components/shell";

type Active = { id: string; device: string; user: string; client: string; since: string; state: "open" | "opening"; idleEndsAt: string; endsAt: string };
type Availability = { available: boolean; reason?: string; limits: { idleMinutes: number; hours: number }; active?: Active };
type Phase = "checking" | "idle" | "opening" | "open" | "ended";
type Methods = AuthSettings & { passkeys: unknown[] };

function ConfirmIdentity({ methods, name, cancel, retry }: { methods?: Methods; name: string; cancel: () => void; retry: () => void }) {
  const [busy, setBusy] = useState<"passkey" | "password" | "sso" | null>(null);
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [error, setError] = useState("");
  const close = () => {
    setPassword("");
    setCode("");
    setError("");
    cancel();
  };
  const confirm = async (method: NonNullable<typeof busy>) => {
    if (busy) return;
    setBusy(method);
    setError("");
    try {
      if (method === "sso") {
        const { url } = await call<{ url: string }>("POST", "/api/auth/reverify/sso", { next: location.pathname });
        location.assign(url);
        return;
      }
      if (method === "passkey") await authenticatePasskey("reverify");
      else await call("POST", "/api/auth/reverify/password", { password, code });
      close();
      retry();
    } catch (e) {
      setCode("");
      setError(e instanceof Error ? e.message : "Couldn't confirm your identity. Try again.");
    } finally {
      setBusy(null);
    }
  };
  return (
    <Dialog.Root open={!!methods} onOpenChange={open => { if (!open && !busy) close(); }}>
      <Dialog size="base" className="grid gap-5 p-6">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Confirm it's you</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">Verify your identity to open a terminal on {name}.</Dialog.Description>
        </div>
        {methods?.password && (
          <form className="grid gap-4" onSubmit={e => { e.preventDefault(); void confirm("password"); }}>
            <CurrentPassword value={password} onChange={setPassword} />
            {methods.totp && <AuthenticatorCode value={code} onChange={setCode} />}
            <Button className="w-full justify-center" variant="primary" type="submit" disabled={!!busy} loading={busy === "password"}>Confirm</Button>
          </form>
        )}
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        <div className="grid gap-2">
          {!!methods?.passkeys.length && (
            <Button className="w-full justify-center" variant={methods.password ? "secondary" : "primary"} icon={<FingerprintIcon />} disabled={!!busy} loading={busy === "passkey"} onClick={() => void confirm("passkey")}>
              Continue with passkey
            </Button>
          )}
          {methods?.sso?.linked && (
            <Button className="w-full justify-center" icon={<IdentificationCardIcon />} disabled={!!busy} loading={busy === "sso"} onClick={() => void confirm("sso")}>Single sign-on</Button>
          )}
          <Button className="w-full justify-center" variant="ghost" disabled={!!busy} onClick={close}>Cancel</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

const FG = PALETTE[7];
const BG = "#0d1117";

function css(style: Style): Record<string, string> | undefined {
  if (style.fg === undefined && style.bg === undefined && !style.inverse) return;
  const fg = style.fg ?? FG;
  const bg = style.bg ?? BG;
  return style.inverse ? { color: bg, backgroundColor: fg } : { color: fg, ...(style.bg ? { backgroundColor: bg } : {}) };
}

const classes = (s: Style) =>
  [s.bold && "font-semibold", s.dim && "opacity-60", s.italic && "italic", s.underline && "underline", s.strike && "line-through", s.hidden && "invisible"]
    .filter(Boolean).join(" ") || undefined;

/** One row. Scrollback rows never change, so they are drawn once. Styles are set through the DOM, as the page's policy needs. */
const Line = memo(function Line({ cells }: { cells: Cell[]; version?: number }) {
  return (
    <div className="h-[1lh] whitespace-pre">
      {Screen.runs(cells).map((run, i) => <span key={i} className={classes(run.style)} style={css(run.style)}>{run.text}</span>)}
    </div>
  );
}, (a, b) => a.cells === b.cells && a.version === b.version);

/** Moves focus to what follows the terminal's input on the page, as Tab would anywhere else. */
function leave(from: HTMLElement) {
  const all = [...document.querySelectorAll<HTMLElement>("a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])")]
    .filter(el => el === from || (el.tabIndex >= 0 && el.getClientRects().length > 0));
  const at = all.indexOf(from);
  (all[at + 1] ?? all.find(el => el !== from))?.focus();
}

export function TerminalPage({ id }: { id: string }) {
  const device = useStore(s => s.devices.find(d => d.id === id));
  const owner = useStore(s => s.me?.role === "Admin");
  const crumbs = [{ label: "Devices", href: "/devices" }, { label: device?.name ?? "Device", href: `/devices/${id}` }, { label: "Terminal" }];
  if (!device)
    return (
      <AppShell crumbs={crumbs}>
        <Empty title="This device isn't on the server" description="It may have been removed." contents={<Button onClick={() => navigate("/devices")}>Back to devices</Button>} />
      </AppShell>
    );
  if (!owner)
    return (
      <AppShell crumbs={crumbs}>
        <Empty title="Only the owner can use the terminal" contents={<Button onClick={() => navigate(`/devices/${id}`)}>Back to device</Button>} />
      </AppShell>
    );
  return (
    <AppShell crumbs={crumbs}>
      <TerminalView id={id} name={device.name} />
    </AppShell>
  );
}

function TerminalView({ id, name }: { id: string; name: string }) {
  const [phase, setPhase] = useState<Phase>("checking");
  const [info, setInfo] = useState<Availability>();
  const [methods, setMethods] = useState<Methods>();
  const [problem, setProblem] = useState("");
  const [ended, setEnded] = useState("");
  const [, draw] = useState(0);
  const [focused, setFocused] = useState(false);
  const socket = useRef<WebSocket | null>(null);
  const screen = useRef<Screen | null>(null);
  const area = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const probe = useRef<HTMLSpanElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const cell = useRef({ width: 8, height: 18 });
  const bucket = useRef(new Bucket(INPUT_BYTES_PER_SECOND, INPUT_BURST_BYTES));
  const frame = useRef(0);
  /** Bumped by each open and by ending or leaving, so an open still waiting on the network stops when it resumes. */
  const attempt = useRef(0);
  /** Whether the computer confirmed the terminal, and the size it has: resizes before that are applied on confirmation. */
  const hostOpen = useRef(false);
  const hostSize = useRef({ cols: 0, rows: 0 });

  const refresh = useCallback(async () => {
    try {
      const next = await call<Availability>("GET", `/api/devices/${id}/terminal`);
      setInfo(next);
      setProblem("");
      return next;
    } catch (e) {
      setProblem(e instanceof Error ? e.message : "Couldn't check this computer.");
    }
  }, [id]);

  useEffect(() => {
    void refresh().then(() => setPhase(p => (p === "checking" ? "idle" : p)));
  }, [refresh]);

  // While no terminal runs here, keep what the computer allows current.
  useEffect(() => {
    if (phase !== "idle" && phase !== "ended") return;
    const timer = setInterval(() => void refresh(), 5000);
    return () => clearInterval(timer);
  }, [phase, refresh]);

  // The input field is enabled once the terminal opens, and only then takes focus.
  useEffect(() => {
    if (phase === "open") input.current?.focus();
  }, [phase]);

  // Leaving the page ends the terminal, and stops one still opening.
  useEffect(() => () => {
    attempt.current++;
    socket.current?.close(1000, "Left the page");
  }, []);

  const schedule = () => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const el = scroller.current;
      const atBottom = !el || el.scrollHeight - el.scrollTop - el.clientHeight < cell.current.height * 2;
      draw(n => n + 1);
      if (atBottom) requestAnimationFrame(() => el && (el.scrollTop = el.scrollHeight));
    });
  };
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  /** The size that fits the terminal area, within the limits the server and computer accept. */
  const measure = () => {
    const p = probe.current;
    if (p) {
      const r = p.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) cell.current = { width: r.width / 10, height: r.height };
    }
    const el = area.current;
    const width = el ? el.clientWidth - 16 : 800;
    const height = el ? el.clientHeight - 16 : 400;
    const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
    return { cols: clamp(Math.floor(width / cell.current.width), MIN_COLS, MAX_COLS), rows: clamp(Math.floor(height / cell.current.height), MIN_ROWS, MAX_ROWS) };
  };

  const sendRaw = (msg: object) => {
    const ws = socket.current;
    if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(msg));
  };

  /** Fits the screen to the page, and tells the computer once it has confirmed the terminal. */
  const fit = () => {
    const s = screen.current;
    if (!s || !socket.current) return;
    const size = measure();
    if (size.cols !== s.cols || size.rows !== s.rows) {
      s.resize(size.cols, size.rows);
      schedule();
    }
    if (hostOpen.current && (size.cols !== hostSize.current.cols || size.rows !== hostSize.current.rows)) {
      hostSize.current = size;
      sendRaw({ t: "resize", ...size });
    }
  };

  /**
   * Sends input in pieces the server accepts, refusing what would go past the input limit and end the terminal.
   * `auto` marks the screen's own answers to the shell's queries, which don't count as activity.
   */
  const send = (data: string, paste = false, auto = false) => {
    if (!data || socket.current?.readyState !== WebSocket.OPEN) return;
    const bytes = utf8Bytes(data);
    if (paste && bytes > PASTE_MAX_BYTES) {
      toasts.add({ title: "Paste is too long", description: `Paste at most ${PASTE_MAX_BYTES / 1024} KB at a time.`, variant: "error", timeout: 6000 });
      return;
    }
    if (!bucket.current.take(bytes)) {
      toasts.add({ title: "Slow down", description: "That's more input than the terminal accepts at once. Wait a moment and try again.", variant: "error", timeout: 6000 });
      return;
    }
    for (const piece of chunks(data, INPUT_MAX_BYTES)) sendRaw(auto ? { t: "input", data: piece, auto: true } : { t: "input", data: piece });
  };

  const open = async () => {
    if (!area.current) return;
    const mine = ++attempt.current;
    const current = () => attempt.current === mine;
    setEnded("");
    setPhase("opening");
    // The last terminal's screen goes, so nothing from it is mistaken for the new one.
    screen.current = null;
    let ticket: string;
    try {
      ({ ticket } = await call<{ ticket: string }>("POST", `/api/devices/${id}/terminal`));
    } catch (e) {
      if (!current()) return;
      if (e instanceof ReverificationRequired) {
        try {
          const found = await call<Methods>("GET", "/api/auth/settings");
          if (!current()) return;
          setMethods(found);
          setPhase("idle");
          return;
        } catch (failure) {
          if (!current()) return;
          e = failure;
        }
      }
      setEnded(e instanceof Error ? e.message : "Couldn't open the terminal.");
      setPhase("ended");
      void refresh();
      return;
    }
    // Ended, or the page left, while the ticket was on its way: nothing more happens.
    if (!current() || !area.current) return;
    const size = measure();
    screen.current = new Screen(size.cols, size.rows, answer => send(answer, false, true));
    hostOpen.current = false;
    hostSize.current = size;
    bucket.current = new Bucket(INPUT_BYTES_PER_SECOND, INPUT_BURST_BYTES);
    draw(n => n + 1);
    const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/terminal/${id}`);
    ws.binaryType = "arraybuffer";
    socket.current = ws;
    ws.onopen = () => ws.send(JSON.stringify({ t: "open", ticket, ...size }));
    ws.onmessage = e => {
      if (typeof e.data === "string") {
        try {
          const m = JSON.parse(e.data);
          if (m?.t === "status" && m.state === "open" && socket.current === ws) {
            // The page may have changed size while the computer was starting the shell.
            hostOpen.current = true;
            fit();
            setPhase("open");
            void refresh();
          }
        } catch { /* only status messages are text */ }
        return;
      }
      screen.current?.write(new Uint8Array(e.data as ArrayBuffer));
      schedule();
    };
    ws.onclose = e => {
      if (socket.current !== ws) return;
      socket.current = null;
      const reason = e.reason ? e.reason[0].toUpperCase() + e.reason.slice(1) : e.code === 1006 ? "The connection to the dashboard was lost." : "The terminal ended.";
      setEnded(/[.!?]$/.test(reason) ? reason : reason + ".");
      setPhase("ended");
      void refresh();
    };
  };

  // A return URL alone is never enough to start a terminal. Consume the provider proof first.
  useEffect(() => {
    const result = new URLSearchParams(location.search).get("reverify");
    if (!result) return;
    history.replaceState(history.state, "", location.pathname);
    const failed = () => toasts.add({ title: "Couldn't confirm your identity with single sign-on. Try again.", variant: "error", timeout: 6000 });
    if (result !== "sso") { failed(); return; }
    setPhase("opening");
    const mine = attempt.current;
    void call("POST", "/api/auth/reverify/sso/finish", { next: location.pathname }).then(() => {
      if (attempt.current === mine) void open();
    }, () => {
      if (attempt.current !== mine) return;
      setPhase("idle");
      failed();
    });
  }, []);

  /** Ends the terminal, or stops it opening: a ticket request still on its way is dropped and a socket still connecting closed. */
  const end = () => {
    const ws = socket.current;
    if (ws?.readyState === WebSocket.OPEN) {
      // The server ends it, opening or open, and closes the socket with the reason.
      sendRaw({ t: "end" });
      return;
    }
    attempt.current++;
    if (ws) {
      socket.current = null;
      ws.onopen = null;
      ws.close(1000, "Ended by the owner");
    }
    screen.current = null;
    hostOpen.current = false;
    setEnded("Ended by the owner before it opened.");
    setPhase("ended");
    void refresh();
  };

  const endOther = async (terminal: Active) => {
    try {
      await call("DELETE", `/api/terminals/${terminal.id}`);
      toasts.add({ title: "Terminal ended", timeout: 5000 });
    } catch (e) {
      toasts.add({ title: "Couldn't end the terminal", description: e instanceof Error ? e.message : undefined, variant: "error", timeout: 0 });
    }
    void refresh();
  };

  // Follow the page's size.
  useEffect(() => {
    const el = area.current;
    if (!el) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      clearTimeout(timer);
      timer = window.setTimeout(fit, 150);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      clearTimeout(timer);
    };
  }, []);

  const live = phase === "open";
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (leavesTerminal(e)) {
      e.preventDefault();
      leave(e.currentTarget);
      return;
    }
    if (!live || e.nativeEvent.isComposing) return;
    // Ctrl+C with a selection copies it instead of interrupting.
    if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "c" && document.getSelection()?.toString()) return;
    const data = keyInput(e, screen.current?.appCursor ?? false);
    if (data === undefined) return;
    e.preventDefault();
    send(data);
  };
  const onInput = (e: FormEvent<HTMLTextAreaElement>) => {
    const el = e.currentTarget;
    if ((e.nativeEvent as InputEvent).isComposing) return;
    if (live && el.value) send(el.value.replace(/\n/g, "\r"));
    el.value = "";
  };
  const onComposed = (e: CompositionEvent<HTMLTextAreaElement>) => {
    if (live && e.data) send(e.data);
    e.currentTarget.value = "";
  };
  const onPaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    e.preventDefault();
    const text = e.clipboardData?.getData("text/plain").replace(/\r?\n/g, "\r") ?? "";
    if (!live || !text) return;
    send(screen.current?.bracketedPaste ? `\u001b[200~${text}\u001b[201~` : text, true);
  };

  const s = screen.current;
  const limits = info?.limits ?? { idleMinutes: 15, hours: 4 };
  const other = info?.active && phase !== "opening" && phase !== "open" ? info.active : undefined;
  const canOpen = phase === "idle" || phase === "ended";

  return (
    <>
      <PageHeader
        title="Terminal"
        description={`PowerShell on ${name}, as the Windows account Remote runs as there, started without administrator rights. It ends after ${limits.idleMinutes} minutes without input, after ${limits.hours} hours, and when you leave this page.`}
        actions={
          phase === "open" || phase === "opening" ? (
            <Button variant="destructive" icon={<StopIcon />} onClick={end}>End terminal</Button>
          ) : (
            <Button variant="primary" icon={<TerminalWindowIcon />} disabled={!canOpen || !info?.available || !!other} onClick={() => void open()}>
              Open terminal
            </Button>
          )
        }
      />
      <ConfirmIdentity methods={methods} name={name} cancel={() => setMethods(undefined)} retry={() => void open()} />
      {problem && <Banner variant="error" title="Couldn't check this computer" description={problem} />}
      {other && (
        <Banner
          variant="alert"
          title="A terminal is already open on this computer"
          description={`${other.user}, ${other.client || "another browser"}${other.state === "opening" ? ", opening" : ""}. End it to open a new one.`}
          action={<Banner.Action variant="secondary" icon={<StopIcon />} onClick={() => void endOther(other)}>End terminal</Banner.Action>}
        />
      )}
      {!other && info && !info.available && canOpen && <Banner variant="alert" title="The terminal is unavailable" description={info.reason} />}
      {phase === "ended" && ended && <Banner variant="secondary" title="Terminal ended" description={ended} />}
      <div
        ref={area}
        className="relative h-[max(20rem,calc(100svh-22rem))] overflow-hidden rounded-lg border border-kumo-line bg-[#0d1117] terminal-screen text-sm leading-[1.25] text-[#d0d7de]"
        onMouseUp={() => { if (!document.getSelection()?.toString()) input.current?.focus(); }}
      >
        <span ref={probe} aria-hidden className="invisible absolute top-0 left-0 whitespace-pre">WWWWWWWWWW</span>
        {/* Typing, paste and input methods go through this field. Its text is never kept. */}
        <textarea
          ref={input}
          aria-label={`Terminal input for ${name}`}
          aria-describedby="terminal-help"
          className="absolute top-0 left-0 size-px resize-none overflow-hidden opacity-0"
          autoCapitalize="off" autoComplete="off" autoCorrect="off" spellCheck={false}
          disabled={!live}
          onKeyDown={onKeyDown} onInput={onInput} onCompositionEnd={onComposed} onPaste={onPaste}
          onFocus={() => setFocused(true)} onBlur={() => setFocused(false)}
        />
        {s ? (
          <div ref={scroller} role="log" aria-live="off" aria-label={`Terminal on ${name}`} className="absolute inset-0 overflow-y-auto p-2 [&_*]:transition-none">
            {s.scrollback.map((cells, i) => <Line key={"h" + i} cells={cells} />)}
            <div className="relative">
              {s.lines.map((cells, i) => <Line key={"s" + i} cells={cells} version={s.version} />)}
              {live && s.cursorVisible && (
                <span
                  aria-hidden
                  className={focused ? "absolute bg-[#d0d7de]/70" : "absolute outline outline-1 outline-[#d0d7de]/70"}
                  style={{ left: `${s.x * cell.current.width}px`, top: `${s.y * cell.current.height}px`, width: `${cell.current.width}px`, height: `${cell.current.height}px` }}
                />
              )}
            </div>
          </div>
        ) : (
          <div className="absolute inset-0 grid place-items-center p-6 text-center font-sans text-base text-kumo-subtle">
            {phase === "checking" ? "Checking this computer…" : phase === "opening" ? "Opening a terminal…" : "Open a terminal to start PowerShell on this computer."}
          </div>
        )}
      </div>
      <p id="terminal-help" className="text-sm text-kumo-subtle">
        Ctrl+C interrupts, or copies when text is selected. Ctrl+V pastes from this browser. Tab completes in the shell; {LEAVE_KEY} moves
        focus out of the terminal. What you type and see is never recorded; opening and closing are in the security history.
        {info?.active && phase === "open" && <> Ends at the latest <LocalTimestamp timestamp={info.active.endsAt} />.</>}
      </p>
    </>
  );
}
