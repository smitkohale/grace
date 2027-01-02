import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { api, type Change, errorMessage } from "../lib/api";
import { t } from "../strings/en";
import { ChangesPreview } from "./ChangesPreview";
import { Button } from "./ui/button";
import { Card } from "./ui/card";

const words = t.safeStop.agents;

/**
 * Going back can take the latest rules out of AGENTS.md, while Grace's own
 * list of them stays. This offers to write them again. Nothing when they're
 * all there.
 */
export function AgentsAgain({ projectId }: { projectId: number }) {
  const queryClient = useQueryClient();
  const headingId = useId();
  const [skipped, setSkipped] = useState<string[]>([]);
  const [written, setWritten] = useState<Change[] | null>(null);
  const plan = useQuery({
    queryKey: ["project", projectId, "connect"],
    queryFn: () => api.connectPreview(projectId),
    staleTime: 0,
  });
  const refresh = async () => {
    for (const queryKey of [["project", projectId], ["changes"], ["change-groups"]])
      await queryClient.invalidateQueries({ queryKey });
  };
  const changes = plan.data?.changes ?? [];
  const write = useMutation({
    mutationFn: () => {
      const files = changes.map((change) => change.file);
      return api.connect(
        projectId,
        files.filter((file) => !skipped.includes(file)),
      );
    },
    onSuccess: async (made) => {
      setWritten(made);
      await refresh();
    },
  });
  const undo = useMutation({
    mutationFn: async (made: Change[]) => {
      for (const change of [...made].reverse()) await api.undoChange(change.id);
    },
    onSuccess: async () => {
      setWritten(null);
      await refresh();
    },
  });
  const error = write.error ?? undo.error;
  if (!written && changes.length === 0) return null;
  return (
    <section aria-labelledby={headingId}>
      <Card className="space-y-3 px-4 py-4">
        {written ? (
          <div className="flex flex-wrap items-center gap-3">
            <h2 id={headingId} role="status" className="font-medium">
              {words.done}
            </h2>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => undo.mutate(written)}
              disabled={undo.isPending}
            >
              {t.changeSwitch.undo}
            </Button>
          </div>
        ) : (
          <>
            <h2 id={headingId} className="font-display text-base font-semibold">
              {words.title}
            </h2>
            <p>{words.body}</p>
            <ChangesPreview changes={changes} skipped={skipped} onSkippedChange={setSkipped} />
            <Button onClick={() => write.mutate()} disabled={write.isPending}>
              {words.write}
            </Button>
          </>
        )}
        {error && (
          <p role="alert" className="text-coral">
            {errorMessage(error, words.error)}
          </p>
        )}
      </Card>
    </section>
  );
}
