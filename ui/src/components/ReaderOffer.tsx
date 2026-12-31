import type { Reader } from "../lib/api";
import { useReading } from "../lib/useReaders";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Card } from "./ui/card";

/**
 * Asks to read another AI's sessions, naming the folder: it's a new one for
 * Grace, so she waits for a yes. Gone once it's answered.
 */
export function ReaderOffer({
  reader,
  needed = false,
  rescan,
}: {
  reader: Reader;
  /** She can't check a hand-off without it. */
  needed?: boolean;
  rescan: () => Promise<void>;
}) {
  const reading = useReading(rescan);
  const answer = (on: boolean) => {
    if (!reading.isPending) reading.mutate({ tool: reader.tool, on });
  };
  const doing = reading.isPending ? reading.variables.on : null;
  if (reading.isSuccess) return null;
  return (
    <Card className="flex flex-wrap items-center gap-x-4 gap-y-3 px-5 py-4">
      <div className="min-w-0 flex-1 basis-64">
        <p>{needed ? t.readers.needed(reader.name) : t.readers.offer(reader.name)}</p>
        <p className="mt-1 text-sm text-muted">
          {t.readers.promise} <span className="font-mono text-xs break-all">{reader.folder}</span>
        </p>
        {reading.isError && (
          <p role="alert" className="mt-2 text-coral">
            {t.readers.error}
          </p>
        )}
      </div>
      <div className="flex flex-wrap gap-2">
        <BusyButton variant="secondary" busy={doing === true} onClick={() => answer(true)}>
          {t.readers.yes}
        </BusyButton>
        <BusyButton variant="ghost" busy={doing === false} onClick={() => answer(false)}>
          {t.readers.notNow}
        </BusyButton>
      </div>
    </Card>
  );
}
