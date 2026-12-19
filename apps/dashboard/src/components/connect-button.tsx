import { useId, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { ButtonGroup } from "@cloudflare/kumo/components/button-group";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { CaretDownIcon, PowerIcon } from "@phosphor-icons/react";
import { accessLabel, accessModes, connectAccessFor, defaultConnectionAccess, isAdmin } from "../lib/access";
import type { Access, Device } from "../lib/types";
import { connectModeUnavailable, connectUnavailable, startConnect } from "../pages/connect";

import { useStore } from "../lib/store";
import { ConfirmDialog } from "./common";

export function ConnectButton({ device, allowTakeover = false }: { device: Device; allowTakeover?: boolean }) {
  const hintId = useId();
  // The session in control of the device: an administrator who asks for more than View only may take it over. Anyone
  // else, or View only, joins the running stream as a viewer.
  const session = useStore(s => allowTakeover && isAdmin(s.me) && s.sessions.find(v => v.deviceId === device.id && v.seat === "control") || undefined);
  const [takeover, setTakeover] = useState<{ sessionId: string; access: Access }>();
  const unavailable = connectUnavailable(device, !!session);
  const connect = (access: Access) => {
    if (device.status === "connected" && session && access !== "view") setTakeover({ sessionId: session.id, access });
    else startConnect(device.id, access);
  };
  const preferred = useStore(s => defaultConnectionAccess(s.personal));
  const mainAccess = connectAccessFor(preferred, device.access);
  const variant = unavailable ? "secondary" : "primary";
  return (
    <>
      <ButtonGroup aria-label={`Connect to ${device.name}`}>
        <Button
          variant={variant}
          icon={<PowerIcon className="hidden sm:block" />}
          disabled={!!unavailable}
          title={unavailable ?? `Connect in ${accessLabel[mainAccess]} mode`}
          aria-label={`Connect to ${device.name} in ${accessLabel[mainAccess]} mode`}
          aria-describedby={unavailable ? hintId : undefined}
          onClick={() => connect(mainAccess)}
        >
          Connect ({accessLabel[mainAccess]})
          <span id={hintId} className="sr-only">
            {unavailable}
          </span>
        </Button>
        <DropdownMenu>
          <DropdownMenu.Trigger
            render={<Button variant={variant} shape="square" icon={<CaretDownIcon />} aria-label={`Choose access for ${device.name}`} aria-describedby={unavailable ? hintId : undefined} />}
          />
          <DropdownMenu.Content align="end" className="w-64">
            <DropdownMenu.Group>
              <DropdownMenu.Label>Connect ({accessLabel[mainAccess]} by default)</DropdownMenu.Label>
              {unavailable && <p className="px-2 py-1 text-base text-kumo-subtle">{unavailable}</p>}
              {accessModes.map(access => {
                const reason = connectModeUnavailable(device, access, !!session);
                return (
                  <DropdownMenu.Item
                    key={access}
                    aria-label={accessLabel[access]}
                    aria-describedby={reason && !unavailable ? `${hintId}-${access}` : unavailable ? hintId : undefined}
                    className={reason && !unavailable ? "data-disabled:!opacity-100" : undefined}
                    disabled={!!reason}
                    onClick={() => connect(access)}
                  >
                    <span className="grid gap-0.5 whitespace-normal">
                      <span className={reason && !unavailable ? "text-kumo-subtle" : undefined}>{accessLabel[access]}</span>
                      {reason && !unavailable && <span id={`${hintId}-${access}`} className="text-base text-kumo-subtle">{reason}</span>}
                    </span>
                  </DropdownMenu.Item>
                );
              })}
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
