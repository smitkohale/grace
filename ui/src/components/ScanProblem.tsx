import { RefreshCw, TriangleAlert } from "lucide-react";
import { useState } from "react";
import type { useScan } from "../lib/useScan";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";

/**
 * After a failed scan: what went wrong, and a way to try again, so that an old
 * page doesn't pass for a new one (DESIGN §3). Shows nothing otherwise.
 */
export function ScanProblem({ scan }: { scan: ReturnType<typeof useScan> }) {
  // Screen readers read an alert when it's added, so each try adds it anew.
  const [tries, setTries] = useState(0);
  if (!scan.failed) return null;
  return (
    <Card className="mt-6 flex flex-wrap items-start gap-x-3 gap-y-2 px-4 py-3">
      <TriangleAlert className="mt-0.5 size-4 shrink-0 text-amber-strong" aria-hidden="true" />
      <div className="min-w-0 flex-1 basis-56">
        <p key={tries} role="alert">
          {scan.failed.text}
        </p>
        {scan.failed.why && (
          <details className="mt-1">
            <summary className="cursor-pointer text-teal-strong">{t.scan.details}</summary>
            <p className="mt-1 font-mono text-xs break-all whitespace-pre-wrap text-muted">
              {scan.failed.why}
            </p>
          </details>
        )}
      </div>
      {/* Not disabled while it works: that would drop the keyboard's focus. */}
      <Button
        variant="secondary"
        size="sm"
        aria-busy={scan.scanning}
        onClick={() => void scan.rescan().then(() => setTries((n) => n + 1))}
      >
        <RefreshCw className={scan.scanning ? "animate-spin" : undefined} aria-hidden="true" />
        {t.scan.retry}
      </Button>
    </Card>
  );
}
