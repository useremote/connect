import { useId, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { ButtonGroup } from "@cloudflare/kumo/components/button-group";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { CaretDownIcon, PlugsConnectedIcon } from "@phosphor-icons/react";
import { accessAtMost, accessLabel, accessModes, connectAccessFor, defaultConnectionAccess, isAdmin } from "../lib/access";
import type { Access, Device } from "../lib/types";
import { connectModeUnavailable, connectUnavailable, startConnect } from "../pages/connect";

import { useStore } from "../lib/store";
import { ConfirmDialog } from "./common";

export function ConnectButton({ device, allowTakeover = false }: { device: Device; allowTakeover?: boolean }) {
  const hintId = useId();
  const session = useStore(s => allowTakeover && isAdmin(s.me) && s.sessions.find(v => v.deviceId === device.id) || undefined);
  const [takeover, setTakeover] = useState<{ sessionId: string; access: Access }>();
  const unavailable = connectUnavailable(device, !!session);
  const connect = (access: Access) => {
    if (device.status === "connected" && session) setTakeover({ sessionId: session.id, access });
    else startConnect(device.id, access);
  };
  const preferred = useStore(s => defaultConnectionAccess(s.personal));
  const mainAccess = connectAccessFor(preferred, device.access);
  const accessHint = device.access === "full" ? undefined : connectModeUnavailable(device, "full");
  const variant = unavailable ? "secondary" : "primary";
  return (
    <>
    <ButtonGroup aria-label={`Connect to ${device.name}`}>
      <Button
        variant={variant}
        icon={<PlugsConnectedIcon />}
        disabled={!!unavailable}
        title={unavailable ?? `Connect in ${accessLabel[mainAccess]} mode`}
        aria-label={`Connect to ${device.name} in ${accessLabel[mainAccess]} mode`}
        aria-describedby={unavailable || accessHint ? hintId : undefined}
        onClick={() => connect(mainAccess)}
      >
        Connect
        <span id={hintId} className="sr-only">
          {[unavailable, accessHint].filter(Boolean).join(" ")}
        </span>
      </Button>
      <DropdownMenu>
        <DropdownMenu.Trigger
          render={<Button variant={variant} shape="square" icon={<CaretDownIcon />} aria-label={`Choose access for ${device.name}`} aria-describedby={unavailable || accessHint ? hintId : undefined} />}
        />
        <DropdownMenu.Content align="end" className="w-56">
          <DropdownMenu.Group>
            <DropdownMenu.Label>Session access</DropdownMenu.Label>
            {unavailable && <p id={`${hintId}-availability`} className="px-2 py-1 text-sm text-kumo-subtle">{unavailable}</p>}
            {accessModes.map(access => {
              const restricted = !accessAtMost(access, device.access);
              return (
                <DropdownMenu.Item
                  key={access}
                  aria-describedby={restricted ? `${hintId}-access` : unavailable ? `${hintId}-availability` : undefined}
                  disabled={restricted || !!unavailable}
                  onClick={() => connect(access)}
                >
                  {accessLabel[access]}
                </DropdownMenu.Item>
              );
            })}
            {accessHint && <p id={`${hintId}-access`} className="px-2 py-1 text-sm text-kumo-subtle">{accessHint}</p>}
          </DropdownMenu.Group>
        </DropdownMenu.Content>
      </DropdownMenu>
    </ButtonGroup>
    <ConfirmDialog open={!!takeover} onOpenChange={open => !open && setTakeover(undefined)}
      title="Disconnect and connect?"
      description={`Someone is connected to ${device.name}. Their session will end when you connect.`}
      confirm="Disconnect and connect"
      onConfirm={() => takeover && startConnect(device.id, takeover.access, takeover.sessionId)} />
    </>
  );
}
