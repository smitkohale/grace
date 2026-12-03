import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, errorMessage } from "../lib/api";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

/** Every change Grace made to the user's files, each with Undo (DESIGN §3, Connections). */
export function Connections() {
  usePageTitle(t.connections.pageTitle);
  const queryClient = useQueryClient();
  const changes = useQuery({ queryKey: ["changes"], queryFn: api.changes });
  const undo = useMutation({
    mutationFn: (id: number) => api.undoChange(id),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["changes"] });
      await queryClient.invalidateQueries({ queryKey: ["project"] });
    },
  });

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.connections.title}</h1>
      <p className="mt-1 text-muted">{t.connections.subtitle}</p>
      {undo.isError && (
        <p role="alert" className="mt-4 text-coral">
          {errorMessage(undo.error, t.connections.undoError)}
        </p>
      )}
      <section className="mt-6" aria-label={t.connections.title}>
        {changes.isPending && <Skeleton className="h-20" />}
        {changes.data && changes.data.length === 0 && (
          <p className="text-muted">{t.connections.empty}</p>
        )}
        {changes.data && changes.data.length > 0 && (
          <ul className="space-y-2">
            {changes.data.map((change) => (
              <li key={change.id}>
                <Card className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
                  <div className="min-w-0 flex-1">
                    <p className="font-medium break-words">{change.summary}</p>
                    <p className="font-mono text-xs break-all text-muted">
                      {change.path} · {relativeTime(change.made_at)}
                    </p>
                  </div>
                  {change.undone_at ? (
                    <span className="text-muted">{t.connections.undone}</span>
                  ) : (
                    <Button
                      variant="secondary"
                      onClick={() => undo.mutate(change.id)}
                      disabled={undo.isPending}
                      aria-label={t.connections.undoLabel(change.summary)}
                    >
                      {t.connections.undo}
                    </Button>
                  )}
                </Card>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
