import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, errorMessage } from "../lib/api";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/**
 * The changes Grace would make so Claude Code gets the rules (DESIGN §2,
 * step 4): each in plain words, with the exact text on request. Nothing is
 * written until "Connect", and each change can be undone from Connections.
 */
export function ConnectPanel({ projectId, onDone }: { projectId: number; onDone: () => void }) {
  const queryClient = useQueryClient();
  const preview = useQuery({
    queryKey: ["project", projectId, "connect"],
    queryFn: () => api.connectPreview(projectId),
  });
  const [skipped, setSkipped] = useState<string[]>([]);
  const changes = preview.data?.changes ?? [];
  const chosen = changes.map((change) => change.file).filter((file) => !skipped.includes(file));
  const apply = useMutation({
    mutationFn: () => api.connect(projectId, chosen),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["changes"] });
      await queryClient.invalidateQueries({ queryKey: ["project", projectId] });
      onDone();
    },
  });

  if (preview.isPending) return <Skeleton className="h-32" />;
  if (preview.isError) {
    return (
      <p role="alert" className="text-coral">
        {errorMessage(preview.error, t.project.loadError)}
      </p>
    );
  }
  if (changes.length === 0) {
    return (
      <div className="flex flex-wrap items-center gap-4">
        <p>{t.connect.upToDate}</p>
        <Button size="lg" onClick={onDone}>
          {t.connect.done}
        </Button>
      </div>
    );
  }
  return (
    <div className="space-y-4">
      <ul className="space-y-3">
        {changes.map((change) => (
          <li key={change.file}>
            <Card className="px-4 py-3">
              <label className="flex cursor-pointer items-start gap-3">
                <input
                  type="checkbox"
                  checked={!skipped.includes(change.file)}
                  onChange={(event) =>
                    setSkipped((all) =>
                      event.target.checked
                        ? all.filter((file) => file !== change.file)
                        : [...all, change.file],
                    )
                  }
                  aria-label={t.connect.applyFile(change.file)}
                  className="mt-1 size-4 shrink-0 accent-teal-strong"
                />
                <span className="min-w-0">
                  <span className="block font-medium">{change.summary}</span>
                  <span className="block font-mono text-xs break-all text-muted">
                    {change.path}
                    {change.before === null && ` · ${t.connect.newFile}`}
                  </span>
                </span>
              </label>
              <details className="mt-2 ml-7">
                <summary className="cursor-pointer text-teal-strong">
                  {t.connect.showChanges}
                </summary>
                <pre className="mt-2 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs whitespace-pre-wrap break-words">
                  {change.after}
                </pre>
              </details>
            </Card>
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap items-center gap-3">
        <Button
          size="lg"
          onClick={() => apply.mutate()}
          disabled={apply.isPending || chosen.length === 0}
        >
          {t.connect.connect}
        </Button>
        <Button variant="ghost" size="lg" onClick={onDone} disabled={apply.isPending}>
          {t.connect.notNow}
        </Button>
        {apply.isError && (
          <p role="alert" className="text-coral">
            {errorMessage(apply.error, t.connect.error)}
          </p>
        )}
      </div>
    </div>
  );
}
