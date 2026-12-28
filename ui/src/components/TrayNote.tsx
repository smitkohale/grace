import { useState } from "react";
import { t } from "../strings/en";
import { Button } from "./ui/button";

const KEY = "grace-tray-note-seen";

/** Where Grace's tray icon is. */
function where(): string {
  const agent = navigator.userAgent;
  if (agent.includes("Windows")) return t.trayNote.windows;
  if (agent.includes("Macintosh")) return t.trayNote.mac;
  return t.trayNote.linux;
}

/**
 * Once, in the desktop app: closing the window doesn't quit Grace, and where
 * to find her afterwards. Windows hides a new app's tray icon behind ^.
 */
export function TrayNote() {
  const [seen, setSeen] = useState(
    () => !("__TAURI_INTERNALS__" in window) || localStorage.getItem(KEY) !== null,
  );
  if (seen) return null;
  return (
    <div role="note" className="m-2 rounded-card border border-line bg-paper p-3 text-sm text-ink">
      <p>
        {t.trayNote.closing} {where()}
      </p>
      <Button
        variant="link"
        className="mt-1 h-auto p-0"
        onClick={() => {
          localStorage.setItem(KEY, "1");
          setSeen(true);
        }}
      >
        {t.trayNote.dismiss}
      </Button>
    </div>
  );
}
