import { Fragment, useEffect, useState } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button, LinkButton } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { ArrowCircleUpIcon, DownloadSimpleIcon, WarningCircleIcon } from "@phosphor-icons/react";
import { parseNotes, type Inline } from "../../../shared/releases";
import { actions, useStore } from "../lib/store";
import type { Release } from "../lib/types";
import { ConfirmDialog } from "./common";

const CHECK_EVERY_MS = 30 * 60 * 1000;
const dateFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });

/** Asks the server for new releases while someone is signed in. Renders nothing. */
export function UpdateWatcher() {
  const checkUpdates = useStore((s) => s.server.checkUpdates);
  useEffect(() => {
    void actions.checkForUpdates();
    const timer = setInterval(() => void actions.checkForUpdates(), CHECK_EVERY_MS);
    return () => clearInterval(timer);
  }, [checkUpdates]);
  return null;
}

function Text({ parts }: { parts: Inline[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.code ? (
          <code key={i} className="rounded bg-kumo-tint px-1 py-px font-mono text-[0.9em]">
            {p.text}
          </code>
        ) : (
          <Fragment key={i}>{p.text}</Fragment>
        ),
      )}
    </>
  );
}

function Notes({ markdown }: { markdown: string }) {
  const blocks = parseNotes(markdown);
  if (!blocks.length) return <p className="m-0 text-base text-kumo-subtle">No notes for this release.</p>;
  return (
    <div className="grid gap-2 text-base text-kumo-default">
      {blocks.map((b, i) =>
        b.kind === "heading" ? (
          <h4 key={i} className="m-0 pt-1 text-base font-semibold">
            <Text parts={b.text} />
          </h4>
        ) : b.kind === "list" ? (
          <ul key={i} className="m-0 grid list-disc gap-1 pl-5 marker:text-kumo-subtle">
            {b.items.map((item, j) => (
              <li key={j}>
                <Text parts={item} />
              </li>
            ))}
          </ul>
        ) : (
          <p key={i} className="m-0">
            <Text parts={b.text} />
          </p>
        ),
      )}
    </div>
  );
}

/** Every release since this version, newest first, as T3 Code shows its changelog. */
export function ReleaseLog({ releases }: { releases: Release[] }) {
  return (
    <div className="max-h-[min(50vh,380px)] overflow-y-auto rounded-lg bg-kumo-recessed ring ring-kumo-line">
      {releases.map((r, i) => (
        <section key={r.version} className="grid gap-2 border-t border-kumo-hairline px-4 py-3 first:border-t-0">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="m-0 text-base font-semibold text-kumo-default">{r.name}</h3>
            {i === 0 && <Badge variant="info">Latest</Badge>}
            <span className="flex-1" />
            {r.publishedAt && <span className="text-sm text-kumo-subtle">{dateFormat.format(new Date(r.publishedAt))}</span>}
          </div>
          <Notes markdown={r.notes} />
        </section>
      ))}
    </div>
  );
}

/** Sits beside Settings in the sidebar footer while a newer release exists, or while the check is failing. */
export function UpdateButton() {
  const check = useStore((s) => s.releases);
  const [logOpen, setLogOpen] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [errorOpen, setErrorOpen] = useState(false);
  const releases = check?.releases ?? [];
  const error = releases.length ? "" : (check?.error ?? "");
  const [shownError, setShownError] = useState(error);
  useEffect(() => {
    if (error) setShownError(error);
  }, [error]);
  // Keep the last release while the dialogs animate closed, even if a later check clears the list.
  const [shown, setShown] = useState<Release[]>(releases);
  useEffect(() => {
    if (releases.length) setShown(releases);
  }, [check]);
  const latest = shown[0];
  return (
    <>
      {releases.length > 0 ? (
        <Tooltip
          content={`Update to ${releases[0]!.version}`}
          render={<Button variant="ghost" shape="square" aria-label={`Update available: ${releases[0]!.version}`} icon={<ArrowCircleUpIcon className="text-kumo-brand" />} onClick={() => setLogOpen(true)} />}
        />
      ) : (
        error && (
          <Tooltip
            content="Couldn't check for updates"
            render={<Button variant="ghost" shape="square" aria-label="Couldn't check for updates" icon={<WarningCircleIcon className="text-kumo-warning" />} onClick={() => setErrorOpen(true)} />}
          />
        )
      )}
      <Dialog.Root open={errorOpen} onOpenChange={setErrorOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Couldn't check for updates</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">{shownError}</Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setErrorOpen(false)}>Close</Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={logOpen} onOpenChange={setLogOpen}>
        <Dialog size="lg" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Update available</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {latest ? `Remote ${latest.version} is out. You're on ${check?.current ?? "an older version"}.` : ""}
            </Dialog.Description>
          </div>
          <ReleaseLog releases={shown} />
          <div className="flex flex-wrap items-center gap-2">
            {latest && (
              <LinkButton variant="ghost" href={latest.url} external>
                View on GitHub
              </LinkButton>
            )}
            <span className="flex-1" />
            <Button onClick={() => setLogOpen(false)}>Cancel</Button>
            <Button
              variant="primary"
              icon={<DownloadSimpleIcon />}
              onClick={() => {
                setLogOpen(false);
                setConfirmOpen(true);
              }}
            >
              Update
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <ConfirmDialog
        open={confirmOpen}
        onOpenChange={setConfirmOpen}
        title={`Update to ${latest?.version ?? "the latest version"}?`}
        description="The dashboard will reset while Remote updates."
        confirm="Update"
        tone="primary"
        onConfirm={() => latest && void actions.installUpdate(latest.version)}
      />
    </>
  );
}
