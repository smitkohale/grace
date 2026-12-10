import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, errorMessage } from "../lib/api";
import { t } from "../strings/en";
import { ChangesPreview } from "./ChangesPreview";
import { Button } from "./ui/button";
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
      <ChangesPreview changes={changes} skipped={skipped} onSkippedChange={setSkipped} />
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
