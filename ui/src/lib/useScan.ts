import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../strings/en";
import { api, type ScanJob } from "./api";

const POLL_MS = 400;

/** What stopped the last scan, in Grace's words, and why when she knows. */
export interface ScanFailure {
  text: string;
  why: string | null;
}

function failure(status: ScanJob | null): ScanFailure | null {
  if (status?.error) return { text: t.scan.unfinished, why: status.error };
  const unread = status?.last?.unread ?? [];
  if (unread.length === 0) return null;
  return {
    text: t.scan.unread([...new Set(unread.map(({ tool }) => t.toolNames[tool]))]),
    why: unread.map(({ why }) => why).join("; "),
  };
}

/**
 * Reads new session data now and whenever the window comes back into view,
 * then refreshes the sessions, projects and problems lists. Scans are incremental, so this is
 * cheap. After one that failed, a page shows `ScanProblem`, and an empty list
 * doesn't mean there's nothing.
 */
export function useScan() {
  const queryClient = useQueryClient();
  const [status, setStatus] = useState<ScanJob | null>(null);
  const [unreachable, setUnreachable] = useState(false);
  const [scanning, setScanning] = useState(false);
  const busy = useRef(false);

  const rescan = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setScanning(true);
    try {
      await api.startScan();
      for (;;) {
        const next = await api.scanStatus();
        setStatus(next);
        if (!next.running) break;
        await new Promise((resolve) => setTimeout(resolve, POLL_MS));
      }
      setUnreachable(false);
      await queryClient.invalidateQueries({ queryKey: ["sessions"] });
      await queryClient.invalidateQueries({ queryKey: ["projects"] });
      // Each scan also looks for broken rules (M2).
      await queryClient.invalidateQueries({ queryKey: ["incidents"] });
      // Where you left off, and project timelines and tasks (M3).
      await queryClient.invalidateQueries({ queryKey: ["home"] });
      await queryClient.invalidateQueries({ queryKey: ["project"] });
    } catch {
      setUnreachable(true);
    } finally {
      busy.current = false;
      setScanning(false);
    }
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
