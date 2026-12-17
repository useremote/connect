// The device's Files tab: a file manager for the computer's own folders, without a stream (lib/files.ts,
// server/files.ts, apps/desktop/src/files.rs). Leaving the page closes it.
import { useCallback, useEffect, useRef, useState, type DragEvent, type FormEvent, type MouseEvent } from "react";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Empty } from "@cloudflare/kumo/components/empty";
import { Input } from "@cloudflare/kumo/components/input";
import { Loader } from "@cloudflare/kumo/components/loader";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Table } from "@cloudflare/kumo/components/table";
import { Text } from "@cloudflare/kumo/components/text";
import {
  ArrowClockwiseIcon, CaretRightIcon, DotsThreeIcon, DownloadSimpleIcon, FileIcon, FolderIcon, FolderPlusIcon, PencilSimpleIcon, UploadSimpleIcon,
} from "@phosphor-icons/react";
import { reasonText } from "@remote/shared/files";
import { call, checkAllowed } from "../lib/remote-backend";
import { FileConnection, uploadName, validSegment, type Conflict, type Entry, type Outcome, type Root, type Transfer, type Where } from "../lib/files";
import { formatBytes } from "../lib/transfer";
import { toasts } from "../lib/store";
import { Card, LocalTimestamp } from "../components/common";

type Availability = { available: boolean; reason?: string; read: boolean; write: boolean; maxBytes: number };
type Phase = "checking" | "unavailable" | "opening" | "ready" | "closed";
type Menu = { entry: Entry; anchor: Element | { getBoundingClientRect: () => DOMRect }; from?: HTMLElement };
type Ask =
  | { kind: "mkdir" }
  | { kind: "rename"; entry: Entry }
  | { kind: "conflict"; name: string; answer: (choice: Conflict | "skip") => void };

const same = (a: Where | null, b: Where | null) => !!a && !!b && a.root === b.root && a.path.join("/") === b.path.join("/");

export function FileManager({ id, name }: { id: string; name: string }) {
  const [phase, setPhase] = useState<Phase>("checking");
  const [info, setInfo] = useState<Availability>();
  const [closed, setClosed] = useState("");
  const [roots, setRoots] = useState<Root[]>([]);
  const [can, setCan] = useState({ read: false, write: false });
  const [at, setAt] = useState<Where | null>(null);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [truncated, setTruncated] = useState(false);
  const [problem, setProblem] = useState("");
  const [transfer, setTransfer] = useState<Transfer>();
  const [waiting, setWaiting] = useState(0);
  const [menu, setMenu] = useState<Menu>();
  const [ask, setAsk] = useState<Ask>();
  const [dragging, setDragging] = useState(false);
  const connection = useRef<FileConnection | null>(null);
  const attempt = useRef(0);
  const queue = useRef<{ at: Where; file: File }[]>([]);
  const uploading = useRef(false);
  const where = useRef<Where | null>(null);
  where.current = at;
  const picker = useRef<HTMLInputElement>(null);

  const check = useCallback(async () => {
    try {
      const next = await call<Availability>("GET", `/api/devices/${id}/files`);
      setInfo(next);
      return next;
    } catch (e) {
      setInfo({ available: false, reason: e instanceof Error ? e.message : "Couldn't check this computer.", read: false, write: false, maxBytes: 0 });
    }
  }, [id]);

  const open = useCallback(async () => {
    const mine = ++attempt.current;
    setPhase("opening");
    setClosed("");
    let ticket: string;
    if (!(await checkAllowed(id, "files"))) {
      if (attempt.current !== mine) return;
      setClosed("Your account can't use file transfers on this computer any more.");
      setPhase("closed");
      void check();
      return;
    }
    try {
      ({ ticket } = await call<{ ticket: string }>("POST", `/api/devices/${id}/files`));
    } catch (e) {
      if (attempt.current !== mine) return;
      setClosed(e instanceof Error ? e.message : "Couldn't open the file manager.");
      setPhase("closed");
      void check();
      return;
    }
    if (attempt.current !== mine) return;
    connection.current = new FileConnection(id, ticket, {
      ready: (offered, read, write) => {
        setRoots(offered);
        setCan({ read, write });
        setPhase("ready");
      },
      closed: reason => {
        if (attempt.current !== mine) return;
        connection.current = null;
        queue.current = [];
        setWaiting(0);
        setClosed(reason);
        setPhase("closed");
        void check();
      },
      transfer: setTransfer,
    });
  }, [id, check]);

  // Check, then open when the computer allows it. While it doesn't, keep the reason current.
  useEffect(() => {
    void check().then(next => setPhase(next?.available ? "opening" : "unavailable"));
  }, [check]);
  useEffect(() => {
    if (phase === "opening" && !connection.current) void open();
  }, [phase, open]);
  useEffect(() => {
    if (phase !== "unavailable") return;
    const timer = setInterval(() => void check().then(next => next?.available && setPhase("opening")), 5000);
    return () => clearInterval(timer);
  }, [phase, check]);
  useEffect(() => () => {
    attempt.current++;
    connection.current?.close();
  }, []);

  const load = useCallback(async (target: Where | null) => {
    setProblem("");
    if (!target) return setEntries(null);
    const c = connection.current;
    if (!c) return;
    setEntries(null);
    const result = await c.list(target);
    if (!same(where.current, target)) return;
    if (typeof result === "string") {
      setProblem(reasonText(result));
      setEntries([]);
    } else {
      setEntries(result.entries);
      setTruncated(result.truncated);
    }
  }, []);

  useEffect(() => {
    if (phase === "ready") void load(at);
  }, [phase, at, load]);

  const notify = (done: string, failed: string, outcome: Outcome) => {
    if (outcome.ok) toasts.add({ title: done, timeout: 5000 });
    else if (outcome.reason !== "cancelled") toasts.add({ title: failed, description: reasonText(outcome.reason), variant: "error", timeout: 8000 });
  };

  /** Uploads one at a time. A taken name asks what to do; nothing is replaced without that choice. */
  const drain = async () => {
    if (uploading.current) return;
    uploading.current = true;
    try {
      for (let item = queue.current.shift(); item; item = queue.current.shift()) {
        setWaiting(queue.current.length);
        const c = connection.current;
        if (!c) break;
        // Ask first; the server checks again on the transfer itself.
        if (!(await checkAllowed(id, "files"))) { toasts.add({ title: "Your account can't use file transfers on this computer any more", timeout: 6000 }); queue.current.length = 0; setWaiting(0); break; }
        let outcome = await c.upload(item.at, item.file);
        if (!outcome.ok && outcome.reason === "exists") {
          const file = item.file;
          const choice = await new Promise<Conflict | "skip">(answer => setAsk({ kind: "conflict", name: uploadName(file.name), answer }));
          setAsk(undefined);
          if (choice === "skip") continue;
          outcome = await (connection.current?.upload(item.at, item.file, choice) ?? Promise.resolve<Outcome>({ ok: false, reason: "unavailable" }));
        }
        notify(outcome.ok ? `Uploaded ${outcome.name}` : "", `Couldn't upload ${item.file.name}`, outcome);
        if (same(where.current, item.at)) void load(item.at);
      }
    } finally {
      uploading.current = false;
      setWaiting(0);
    }
  };

  const add = (files: FileList | File[] | null | undefined) => {
    const target = where.current;
    if (!files?.length || !target || !can.write) return;
    for (const file of Array.from(files)) {
      if (file.size > (info?.maxBytes || 256 * 1024 * 1024)) toasts.add({ title: `${file.name} is too large`, description: reasonText("too-large"), variant: "error", timeout: 8000 });
      else queue.current.push({ at: target, file });
    }
    setWaiting(queue.current.length);
    void drain();
  };

  const download = async (entry: Entry) => {
    const c = connection.current;
    if (!c || !at) return;
    if (transfer) return toasts.add({ title: reasonText("busy"), timeout: 5000 });
    if (!(await checkAllowed(id, "files"))) return toasts.add({ title: "Your account can't use file transfers on this computer any more", timeout: 6000 });
    notify(`Downloaded ${entry.name}`, `Couldn't download ${entry.name}`, await c.download(at, entry.name));
  };

  const openMenu = (entry: Entry, anchor: Menu["anchor"], from?: HTMLElement) => setMenu({ entry, anchor, from });
  const onContext = (entry: Entry) => (e: MouseEvent) => {
    e.preventDefault();
    const { clientX: x, clientY: y } = e;
    openMenu(entry, { getBoundingClientRect: () => new DOMRect(x, y, 0, 0) }, e.currentTarget.querySelector<HTMLElement>("button[aria-haspopup]") ?? undefined);
  };

  const onDrop = (e: DragEvent) => {
    e.preventDefault();
    setDragging(false);
    add(e.dataTransfer?.files);
  };
  const droppable = phase === "ready" && !!at && can.write;
  const dragProps = droppable ? {
    onDragOver: (e: DragEvent) => { if (e.dataTransfer?.types.includes("Files")) { e.preventDefault(); setDragging(true); } },
    onDragLeave: (e: DragEvent) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setDragging(false); },
    onDrop,
  } : {};

  const rootName = (rid: string) => roots.find(r => r.id === rid)?.name ?? rid;
  const placeName = at ? [rootName(at.root), ...at.path].join("\\") : name;

  if (phase === "checking") return <Card className="grid place-items-center px-5 py-12"><Loader /></Card>;
  if (phase === "unavailable" || (phase === "closed" && !info?.available))
    return <Banner variant="alert" title="Files aren't available" description={info?.reason ?? closed} />;

  return (
    <>
      <div className="flex flex-wrap items-end justify-between gap-x-4 gap-y-3">
        <div className="grid min-w-0 max-w-2xl gap-0.5">
          <Text as="h2" variant="heading">Files</Text>
          <Text variant="secondary">
            Desktop, Documents, Downloads and the other folders of the account Remote runs as on {name}. Drop files on the list to upload them, or right-click a file to download it.
          </Text>
        </div>
        {phase === "ready" && at && can.write && (
          <div className="flex gap-2">
            <Button icon={<FolderPlusIcon />} onClick={() => setAsk({ kind: "mkdir" })}>New folder</Button>
            <Button variant="primary" icon={<UploadSimpleIcon />} onClick={() => picker.current?.click()}>Upload</Button>
          </div>
        )}
      </div>
      <input ref={picker} type="file" multiple className="hidden" tabIndex={-1} aria-hidden onChange={e => {
        const files = Array.from(e.currentTarget.files ?? []);
        e.currentTarget.value = "";
        add(files);
      }} />
      {phase === "closed" && (
        <Banner variant="secondary" title="The file manager closed" description={closed}
          action={<Banner.Action variant="secondary" icon={<ArrowClockwiseIcon />} onClick={() => void open()}>Reopen</Banner.Action>} />
      )}
      {phase === "ready" && !can.write && <Banner variant="secondary" title="Read only" description="The computer allows browsing and downloads, not changes. Someone there can allow changes in Remote, under Clipboard and files." />}
      {transfer && (
        <div className="grid gap-3 rounded-lg px-4 py-3 ring ring-kumo-line" role="status">
          <div className="flex items-start gap-3">
            <div className="grid min-w-0 flex-1 gap-0.5">
              <span className="truncate text-base font-medium">{transfer.name}</span>
              <span className="text-sm text-kumo-subtle">
                {transfer.phase === "waiting" ? (transfer.up ? "Waiting for the computer" : "Asking the computer")
                  : transfer.phase === "finishing" ? (transfer.up ? "Saving on the computer" : "Checking and saving")
                  : `${formatBytes(transfer.bytes)} of ${formatBytes(transfer.size)}`}
                {waiting > 0 && `, ${waiting} more waiting`}
              </span>
            </div>
            <Button size="sm" onClick={() => { queue.current = []; setWaiting(0); connection.current?.cancel(); }}>Cancel</Button>
          </div>
          <Meter label={transfer.up ? `Uploading to ${name}` : `Downloading from ${name}`} value={transfer.size ? Math.round(transfer.bytes / transfer.size * 100) : 0} />
        </div>
      )}
      <div className="flex items-center justify-between gap-2">
        <nav aria-label="Folder" className="min-w-0">
          <ol className="flex min-w-0 flex-wrap items-center gap-1 text-base">
            {[name, ...(at ? [rootName(at.root), ...at.path] : [])].map((label, i, all) => {
              const last = i === all.length - 1;
              return (
                <li key={i} className="flex min-w-0 items-center gap-1">
                  {i > 0 && <CaretRightIcon size={14} className="shrink-0 text-kumo-subtle" aria-hidden />}
                  {last ? <span aria-current="location" className="truncate font-medium text-kumo-default">{label}</span> : (
                    <button type="button" className="truncate rounded text-kumo-subtle hover:text-kumo-default hover:underline"
                      onClick={() => setAt(i === 0 || !at ? null : { root: at.root, path: at.path.slice(0, i - 1) })}>{label}</button>
                  )}
                </li>
              );
            })}
          </ol>
        </nav>
        {phase === "ready" && at && <Button variant="ghost" shape="square" aria-label="Refresh folder" icon={<ArrowClockwiseIcon />} onClick={() => void load(at)} />}
      </div>
      {problem && <Banner variant="error" title="Couldn't open this folder" description={problem} />}
      <div
        {...dragProps}
        aria-label={`Contents of ${placeName}`}
        className={dragging ? "rounded-xl ring-2 ring-kumo-brand" : "rounded-xl"}
      >
        <Card>
          {phase !== "ready" ? (
            <div className="grid place-items-center px-5 py-12"><Loader /></div>
          ) : !at ? (
            <FolderTable entries={roots.map(r => ({ name: r.name, dir: true, size: 0, modified: 0 }))} roots
              onOpen={entry => setAt({ root: roots.find(r => r.name === entry.name)!.id, path: [] })} />
          ) : entries === null ? (
            <div className="grid place-items-center px-5 py-12"><Loader /></div>
          ) : entries.length === 0 ? (
            <Empty size="sm" icon={<FolderIcon size={32} className="text-kumo-inactive" />} title="This folder is empty"
              description={can.write ? "Drop files here or use Upload." : undefined} className="py-12" />
          ) : (
            <FolderTable entries={entries} onOpen={entry => setAt({ root: at.root, path: [...at.path, entry.name] })}
              onMenu={openMenu} onContext={onContext} onDownload={entry => void download(entry)} />
          )}
        </Card>
      </div>
      {truncated && entries && <p className="text-sm text-kumo-subtle">Showing the first {entries.length} items in this folder.</p>}
      <p className="text-sm text-kumo-subtle">
        Up to {Math.round((info?.maxBytes || 256 * 1024 * 1024) / 1024 / 1024)} MB per file. Every upload, download and change is in the security history.
      </p>

      <DropdownMenu open={!!menu} onOpenChange={o => { if (!o) { menu?.from?.focus(); setMenu(undefined); } }}>
        <DropdownMenu.Content anchor={menu?.anchor} align="start" className="w-56">
          {menu && !menu.entry.dir && (
            <DropdownMenu.Item icon={<DownloadSimpleIcon />} disabled={!can.read || !!transfer} onClick={() => void download(menu.entry)}>
              Download to this device
            </DropdownMenu.Item>
          )}
          {menu?.entry.dir && <DropdownMenu.Item icon={<FolderIcon />} onClick={() => at && setAt({ root: at.root, path: [...at.path, menu.entry.name] })}>Open</DropdownMenu.Item>}
          {can.write && menu && <>
            <DropdownMenu.Item icon={<PencilSimpleIcon />} onClick={() => setAsk({ kind: "rename", entry: menu.entry })}>Rename</DropdownMenu.Item>
          </>}
        </DropdownMenu.Content>
      </DropdownMenu>

      <NameDialog ask={ask} placeName={placeName} close={() => setAsk(undefined)} run={async (kind, entry, value) => {
        const c = connection.current;
        if (!c || !at) return reasonText("unavailable");
        const failed = kind === "mkdir" ? await c.mkdir(at, value) : await c.rename(at, entry!.name, value);
        if (failed) return reasonText(failed);
        toasts.add({ title: kind === "mkdir" ? `Made ${value}` : `Renamed to ${value}`, timeout: 5000 });
        void load(at);
      }} />
      <ConflictDialog ask={ask} placeName={placeName} />
    </>
  );
}

function FolderTable({ entries, roots, onOpen, onMenu, onContext, onDownload }: {
  entries: Entry[];
  roots?: boolean;
  onOpen: (entry: Entry) => void;
  onMenu?: (entry: Entry, anchor: Element, from: HTMLElement) => void;
  onContext?: (entry: Entry) => (e: MouseEvent) => void;
  onDownload?: (entry: Entry) => void;
}) {
  return (
    <div className="overflow-x-auto">
      <Table>
        <Table.Header>
          <Table.Row>
            <Table.Head>Name</Table.Head>
            {!roots && <Table.Head className="hidden w-28 text-right sm:table-cell">Size</Table.Head>}
            {!roots && <Table.Head className="hidden w-48 md:table-cell">Modified</Table.Head>}
            {onMenu && <Table.Head className="w-12"><span className="sr-only">Actions</span></Table.Head>}
          </Table.Row>
        </Table.Header>
        <Table.Body>
          {entries.map(entry => (
            <Table.Row key={entry.name} onContextMenu={onContext?.(entry)} onDoubleClick={() => (entry.dir ? onOpen(entry) : onDownload?.(entry))}>
              <Table.Cell>
                <div className="flex min-w-0 items-center gap-2">
                  {entry.dir ? <FolderIcon size={16} className="shrink-0 text-kumo-subtle" aria-hidden /> : <FileIcon size={16}className="shrink-0 text-kumo-subtle" aria-hidden />}
                  {entry.dir ? (
                    <button type="button" className="min-w-0 truncate text-left text-base text-kumo-default hover:underline focus-visible:underline" onClick={() => onOpen(entry)}>
                      {entry.name}
                    </button>
                  ) : (
                    <span className="min-w-0 truncate text-base">{entry.name}</span>
                  )}
                </div>
              </Table.Cell>
              {!roots && <Table.Cell className="hidden text-right text-base text-kumo-subtle tabular-nums sm:table-cell">{entry.dir ? "" : formatBytes(entry.size)}</Table.Cell>}
              {!roots && <Table.Cell className="hidden text-base text-kumo-subtle md:table-cell">{entry.modified ? <LocalTimestamp timestamp={new Date(entry.modified).toISOString()} /> : ""}</Table.Cell>}
              {onMenu && (
                <Table.Cell>
                  <Button variant="ghost" size="sm" shape="square" aria-haspopup="menu" aria-label={`Actions for ${entry.name}`} icon={<DotsThreeIcon />}
                    onClick={e => onMenu(entry, e.currentTarget, e.currentTarget)} />
                </Table.Cell>
              )}
            </Table.Row>
          ))}
        </Table.Body>
      </Table>
    </div>
  );
}

/** New folder and rename: one name, checked here as the computer will check it. */
function NameDialog({ ask, placeName, close, run }: {
  ask?: Ask; placeName: string; close: () => void;
  run: (kind: "mkdir" | "rename", entry: Entry | undefined, value: string) => Promise<string | undefined>;
}) {
  const shown = ask?.kind === "mkdir" || ask?.kind === "rename" ? ask : undefined;
  const [last, setLast] = useState(shown);
  if (shown && shown !== last) setLast(shown);
  const current = shown ?? last;
  const [value, setValue] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!shown) return;
    setValue(shown.kind === "rename" ? shown.entry.name : "");
    setError("");
  }, [shown]);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const next = value.trim();
    if (!validSegment(next)) return setError("Use a name Windows allows: no \\ / : * ? \" < > |, and not ending in a dot or space.");
    setBusy(true);
    const failed = await run(current!.kind, current?.kind === "rename" ? current.entry : undefined, next);
    setBusy(false);
    if (failed) setError(failed);
    else close();
  };
  const title = current?.kind === "rename" ? `Rename ${current.entry.name}` : "New folder";
  return (
    <Dialog.Root open={!!shown} onOpenChange={o => { if (!o) close(); }}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">{title}</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">In {placeName}. A name that is already taken is refused, never replaced.</Dialog.Description>
        </div>
        <form className="grid gap-6" onSubmit={submit}>
          <Input label="Name" value={value} onChange={e => { setValue(e.currentTarget.value); setError(""); }} maxLength={255} autoFocus error={error || undefined} />
          <div className="flex justify-end gap-2">
            <Button type="button" onClick={close}>Cancel</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={!value.trim()}>{current?.kind === "rename" ? "Rename" : "Create folder"}</Button>
          </div>
        </form>
      </Dialog>
    </Dialog.Root>
  );
}

/** A file being uploaded has a name that is taken: keep both, replace, or skip. Closing skips. */
function ConflictDialog({ ask, placeName }: { ask?: Ask; placeName: string }) {
  const shown = ask?.kind === "conflict" ? ask : undefined;
  const [last, setLast] = useState(shown);
  if (shown && shown !== last) setLast(shown);
  const current = shown ?? last;
  return (
    <Dialog.Root open={!!shown} onOpenChange={o => { if (!o) shown?.answer("skip"); }}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">{current?.name} is already in {placeName}</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">
            Keep both saves the upload under a new name. Replace overwrites the file on the computer.
          </Dialog.Description>
        </div>
        <div className="flex flex-wrap justify-end gap-2">
          <Button onClick={() => shown?.answer("skip")}>Skip</Button>
          <Button variant="secondary-destructive" onClick={() => shown?.answer("replace")}>Replace</Button>
          <Button variant="primary" onClick={() => shown?.answer("rename")}>Keep both</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}
