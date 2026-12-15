import { useId } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { ButtonGroup } from "@cloudflare/kumo/components/button-group";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { CaretDownIcon, PowerIcon } from "@phosphor-icons/react";
import { accessAtMost, accessLabel, accessModes, defaultConnectAccess } from "../lib/access";
import type { Device } from "../lib/types";
import { connectModeUnavailable, connectUnavailable, startConnect } from "../pages/connect";

export function ConnectButton({ device }: { device: Device }) {
  const hintId = useId();
  const unavailable = connectUnavailable(device);
  const accessHint = device.access === "full" ? undefined : connectModeUnavailable(device, "full");
  const variant = unavailable ? "secondary" : "primary";
  return (
    <ButtonGroup aria-label={`Connect to ${device.name}`}>
      <Button
        variant={variant}
        icon={<PowerIcon />}
        disabled={!!unavailable}
        title={unavailable ?? "Connect in View Only mode"}
        aria-label={`Connect to ${device.name} in View Only mode`}
        aria-describedby={unavailable || accessHint ? hintId : undefined}
        onClick={() => startConnect(device.id, defaultConnectAccess)}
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
                  onClick={() => startConnect(device.id, access)}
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
  );
}
