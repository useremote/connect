import {
  CloudIcon,
  CpuIcon,
  DesktopIcon,
  DeviceMobileIcon,
  DeviceTabletIcon,
  GameControllerIcon,
  HardDrivesIcon,
  LaptopIcon,
  MonitorIcon,
  TelevisionSimpleIcon,
  type Icon,
} from "@phosphor-icons/react";
import type { DeviceType } from "./types";

/** The fixed icon set a device can use. No emoji or uploads. */
export const deviceIcons: { type: DeviceType; label: string; icon: Icon }[] = [
  { type: "desktop", label: "Desktop", icon: DesktopIcon },
  { type: "laptop", label: "Laptop", icon: LaptopIcon },
  { type: "server", label: "Server", icon: HardDrivesIcon },
  { type: "mini-pc", label: "Mini PC", icon: CpuIcon },
  { type: "monitor", label: "Monitor", icon: MonitorIcon },
  { type: "tv", label: "TV", icon: TelevisionSimpleIcon },
  { type: "console", label: "Console", icon: GameControllerIcon },
  { type: "tablet", label: "Tablet", icon: DeviceTabletIcon },
  { type: "phone", label: "Phone", icon: DeviceMobileIcon },
  { type: "vm", label: "VM", icon: CloudIcon },
];

export function deviceIcon(type: DeviceType): Icon {
  return deviceIcons.find((d) => d.type === type)?.icon ?? DesktopIcon;
}
