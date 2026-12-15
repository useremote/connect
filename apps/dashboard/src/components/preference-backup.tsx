import { useRef, useState } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { exportPreferences, importPreferences } from "../lib/preferences";
import { actions, sessionSettingsFor } from "../lib/store";

export function PreferenceBackup({ deviceId }: { deviceId: string }) {
  const input = useRef<HTMLInputElement>(null);
  const [message, setMessage] = useState("");
  const download = () => {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([exportPreferences(sessionSettingsFor(deviceId))], { type: "application/json" }));
    link.download = "remote-viewer.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  };
  return <div className="mt-5 grid gap-2 text-base">
    <h3 className="font-medium">Viewer settings backup</h3>
    <p className="text-kumo-subtle">Save picture and mouse preferences for this browser. Account and host settings stay private.</p>
    <div className="flex flex-wrap gap-2">
      <Button onClick={download}>Export settings</Button>
      <Button onClick={() => input.current?.click()}>Import settings</Button>
      <input hidden ref={input} type="file" accept=".json" onChange={async e => {
        const file = e.currentTarget.files?.[0];
        e.currentTarget.value = "";
        if (!file) return;
        try {
          if (file.size > 16384) throw new Error("Choose a backup smaller than 16 KB.");
          const raw = await file.text();
          if (!input.current?.isConnected || !input.current.closest('[role="dialog"]')?.getClientRects().length) return;
          actions.restoreSessionSettings(deviceId, importPreferences(raw, sessionSettingsFor(deviceId)));
          setMessage("Preferences imported. Choose Done to keep them or Cancel to undo.");
        } catch (error) { setMessage(error instanceof Error ? error.message : "Could not read this backup."); }
      }} />
    </div>
    <span role="status">{message}</span>
  </div>;
}
