import { FileText } from "lucide-react";
import type { PlannedChange } from "../lib/api";
import { t } from "../strings/en";
import { Card } from "./ui/card";

/** The optional changes still ticked: what the API takes as `files`. */
export function chosenOptional(changes: PlannedChange[], skipped: string[]): string[] {
  return changes
    .filter((change) => change.optional && !skipped.includes(change.file))
    .map((change) => change.file);
}

function ChangeText({ change }: { change: PlannedChange }) {
  return (
    <span className="min-w-0">
      <span className="block font-medium break-words">{change.summary}</span>
      <span className="block font-mono text-xs break-all text-muted">
        {change.path}
        {change.before === null && ` · ${t.connect.newFile}`}
      </span>
    </span>
  );
}

/**
 * Every file a change would touch, in plain words, with the exact text on
 * request (R12). A change that can be left out has a checkbox, ticked to
 * start with. Nothing is written until the person says yes.
 */
export function ChangesPreview({
  changes,
  skipped,
  onSkippedChange,
}: {
  changes: PlannedChange[];
  /** Optional changes the person unticked, by file name. */
  skipped: string[];
  onSkippedChange: (skipped: string[]) => void;
}) {
  return (
    <ul className="space-y-3">
      {changes.map((change) => (
        <li key={`${change.file} ${change.path}`}>
          <Card className="px-4 py-3">
            {change.optional ? (
              <label className="flex cursor-pointer items-start gap-3">
                <input
                  type="checkbox"
                  checked={!skipped.includes(change.file)}
                  onChange={(event) =>
                    onSkippedChange(
                      event.target.checked
                        ? skipped.filter((file) => file !== change.file)
                        : [...skipped, change.file],
                    )
                  }
                  aria-label={t.connect.applyFile(change.file)}
                  className="mt-1 size-4 shrink-0 accent-teal-strong"
                />
                <ChangeText change={change} />
              </label>
            ) : (
              <div className="flex items-start gap-3">
                <FileText className="mt-1 size-4 shrink-0 text-muted" aria-hidden="true" />
                <ChangeText change={change} />
              </div>
            )}
            <details className="mt-2 ml-7">
              <summary className="cursor-pointer text-teal-strong">{t.connect.showChanges}</summary>
              <pre className="mt-2 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs whitespace-pre-wrap break-words">
                {change.after}
              </pre>
            </details>
          </Card>
        </li>
      ))}
    </ul>
  );
}
