import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, type Change, type ChangeGroup, errorMessage } from "../lib/api";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

type Entry = { kind: "change"; change: Change } | { kind: "group"; group: ChangeGroup };

/** Changes made on their own, and groups such as one Fix it, newest first. */
function entries(changes: Change[], groups: ChangeGroup[]): Entry[] {
  const all: Entry[] = [
    ...groups
      .filter((group) => group.changes.length > 0)
      .map((group): Entry => ({ kind: "group", group })),
    ...changes
      .filter((change) => change.group_id === null || change.group_id === undefined)
      .map((change): Entry => ({ kind: "change", change })),
  ];
  const madeAt = (entry: Entry) =>
    Date.parse(entry.kind === "group" ? entry.group.made_at : entry.change.made_at) || 0;
  return all.sort((a, b) => madeAt(b) - madeAt(a));
}

/**
 * Every change Grace made to the user's files, each with Undo (DESIGN §3,
 * Connections). A fix changes several files at once, so it shows as one entry
 * with one Undo.
 */
export function Connections() {
  usePageTitle(t.connections.pageTitle);
  const queryClient = useQueryClient();
  const changes = useQuery({ queryKey: ["changes"], queryFn: api.changes });
  const groups = useQuery({ queryKey: ["change-groups"], queryFn: api.changeGroups });
  const refresh = async () => {
    for (const queryKey of [
      ["changes"],
      ["change-groups"],
      ["project"],
      ["incidents"],
      ["incident"],
    ]) {
      await queryClient.invalidateQueries({ queryKey });
    }
  };
  const undo = useMutation({
    mutationFn: async (entry: Entry) => {
      if (entry.kind === "group") await api.undoGroup(entry.group.id);
      else await api.undoChange(entry.change.id);
    },
    onSuccess: refresh,
  });
  const list = changes.data && groups.data ? entries(changes.data, groups.data) : null;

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
        {!list && <Skeleton className="h-20" />}
        {list && list.length === 0 && <p className="text-muted">{t.connections.empty}</p>}
        {list && list.length > 0 && (
          <ul className="space-y-2">
            {list.map((entry) => {
              const summary = entry.kind === "group" ? entry.group.summary : entry.change.summary;
              const undoneAt =
                entry.kind === "group" ? entry.group.undone_at : entry.change.undone_at;
              return (
                <li key={entry.kind === "group" ? `group ${entry.group.id}` : entry.change.id}>
                  <Card className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
                    <div className="min-w-0 flex-1">
                      <p className="font-medium break-words">{summary}</p>
                      {entry.kind === "group" ? (
                        <details className="mt-1">
                          <summary className="cursor-pointer text-sm text-muted">
                            <span>{t.connections.files(entry.group.changes.length)}</span>
                            {` · ${relativeTime(entry.group.made_at)}`}
                          </summary>
                          <ul className="mt-1 space-y-1">
                            {entry.group.changes.map((change) => (
                              <li key={change.id}>
                                <span className="block break-words">{change.summary}</span>
                                <span className="block font-mono text-xs break-all text-muted">
                                  {change.path}
                                </span>
                              </li>
                            ))}
                          </ul>
                        </details>
                      ) : (
                        <p className="font-mono text-xs break-all text-muted">
                          {entry.change.path} · {relativeTime(entry.change.made_at)}
                        </p>
                      )}
                    </div>
                    {undoneAt ? (
                      <span className="text-muted">{t.connections.undone}</span>
                    ) : (
                      <Button
                        variant="secondary"
                        onClick={() => undo.mutate(entry)}
                        disabled={undo.isPending}
                        aria-label={t.connections.undoLabel(summary)}
                      >
                        {t.connections.undo}
                      </Button>
                    )}
                  </Card>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </div>
  );
}
