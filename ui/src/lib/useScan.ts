import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../strings/en";
import { api, type ScanJob } from "./api";

const POLL_MS = 400;
/** How often she starts over because somebody else's scan was running. */
const TRIES = 3;

/** What stopped the last scan, in Grace's words, and why when she knows. */
export interface ScanFailure {
  text: string;
  why: string | null;
}

function failure(status: ScanJob | null): ScanFailure | null {
  if (status?.error) return { text: t.scan.unfinished, why: status.error };
  const unread = status?.last?.unread ?? [];
  const unjudged = status?.found?.errors ?? [];
  if (unread.length === 0) {
    return unjudged.length > 0 ? { text: t.scan.unjudged, why: unjudged.join("; ") } : null;
  }
  return {
    text: t.scan.unread([...new Set(unread.map(({ tool }) => t.toolNames[tool]))]),
    why: [...unread.map(({ why }) => why), ...unjudged].join("; "),
  };
}

/** What a scan can change: sessions, problems (M2), where you left off (M3) and hand-offs (M4). */
const SCANNED = [["sessions"], ["projects"], ["incidents"], ["home"], ["project"], ["handoff"]];

/** Reads what's new. Somebody else's scan may have begun too early to see it. */
async function scan(onStatus: (status: ScanJob) => void): Promise<void> {
  for (let tries = 0; tries < TRIES; tries += 1) {
    const { started } = await api.startScan();
    for (;;) {
      const status = await api.scanStatus();
      onStatus(status);
      if (!status.running) break;
      await new Promise((resolve) => setTimeout(resolve, POLL_MS));
    }
    if (started) return;
  }
}

/**
 * Reads new session data now and whenever the window comes back into view,
 * then refreshes what a scan can change. Scans are incremental, so this is
 * cheap. After one that failed, a page shows `ScanProblem`, and an empty list
 * doesn't mean there's nothing.
 */
export function useScan() {
  const queryClient = useQueryClient();
  const [status, setStatus] = useState<ScanJob | null>(null);
  const [unreachable, setUnreachable] = useState(false);
  const [scanning, setScanning] = useState(false);
  const running = useRef<Promise<void> | null>(null);
  const again = useRef(false);

  /** Asked for during a scan, it reads again afterwards, and ends after that. */
  const rescan = useCallback((): Promise<void> => {
    again.current = true;
    running.current ??= (async () => {
      setScanning(true);
      while (again.current) {
        again.current = false;
        try {
          await scan(setStatus);
          setUnreachable(false);
          for (const queryKey of SCANNED) await queryClient.invalidateQueries({ queryKey });
        } catch {
          setUnreachable(true);
        }
      }
      running.current = null;
      setScanning(false);
    })();
    return running.current;
  }, [queryClient]);

  useEffect(() => {
    void rescan();
    const onVisible = () => {
      if (document.visibilityState === "visible") void rescan();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [rescan]);

  const failed = unreachable ? { text: t.start.unreachable, why: null } : failure(status);
  return { status, failed, scanning, rescan };
}
