import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId } from "react";
import { AboutYou } from "../components/AboutYou";
import { AiProviders } from "../components/AiProviders";
import { BrowserPairing } from "../components/BrowserPairing";
import { OllamaProxy } from "../components/OllamaProxy";
import { PreviewSwitch } from "../components/PreviewSwitch";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { Switch } from "../components/ui/switch";
import { api, type Change, type ChangeGroup, errorMessage, type Reader } from "../lib/api";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders, useReading } from "../lib/useReaders";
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

/** Whose sessions Grace reads, and every change she made to files (DESIGN §3). */
export function Connections() {
  usePageTitle(t.connections.pageTitle);
  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.connections.title}</h1>
      <Readers />
      <Askers />
      <AiProviders />
      <AboutYou />
      <OllamaProxy />
      <BrowserPairing />
      <Changes />
    </div>
  );
}

/** A switch for each AI whose sessions Grace can read, with the folder they're in. */
function Readers() {
  const headingId = useId();
  const { readers } = useReaders();
  const reading = useReading(api.startScan);
  const on = (reader: Reader) =>
    reading.isPending && reading.variables.tool === reader.tool ? reading.variables.on : reader.on;
  return (
    <section className="mt-6" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.readers.heading}
      </h2>
      <p className="text-muted">{t.readers.help}</p>
      {reading.isError && (
        <p role="alert" className="mt-2 text-coral">
          {t.readers.error}
        </p>
      )}
      <ul className="mt-3 grid gap-3 md:grid-cols-2">
        {readers.map((reader) => (
          <li key={reader.tool}>
            <Card className="flex h-full items-start justify-between gap-4 px-4 py-3">
              <div className="min-w-0">
                <h3 className="font-medium">{reader.name}</h3>
                {reader.found && (
                  <p className="font-mono text-xs break-all text-muted">{reader.folder}</p>
                )}
                {reader.compressed > 0 && (
                  <p className="mt-1 text-sm text-muted">
                    {t.readers.compressed(reader.compressed)}
                  </p>
                )}
              </div>
              {reader.found ? (
                <Switch
                  checked={on(reader)}
                  onCheckedChange={(next) => reading.mutate({ tool: reader.tool, on: next })}
                  aria-label={t.tools.toggle(reader.name)}
                />
              ) : (
                <span className="shrink-0 text-muted">{t.tools.notFound}</span>
              )}
            </Card>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** A switch for each AI that could ask Grace, with the change it makes shown first. */
function Askers() {
  const headingId = useId();
  const queryClient = useQueryClient();
  const askers = useQuery({ queryKey: ["askers"], queryFn: api.askers });
  if (askers.data?.length === 0) return null;
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.asking.heading}
      </h2>
      <p className="text-muted">{t.asking.help}</p>
      {askers.isPending && <Skeleton className="mt-3 h-20" />}
      {askers.isError && (
        <p role="alert" className="mt-2 text-coral">
          {t.asking.error}
        </p>
      )}
      <ul className="mt-3 grid gap-3 md:grid-cols-2">
        {askers.data?.map(({ tool, name, on }) => (
          <li key={tool} className="min-w-0">
            <Card className="h-full px-4 py-3">
              <PreviewSwitch
                on={on}
                label={t.asking.label(name)}
                help={t.asking.from}
                previewKey={["ask-preview", tool]}
                preview={(next) => api.askPreview(tool, next)}
                apply={(next) => api.setAsk(tool, next)}
                done={(next) => (next ? t.asking.on(name) : t.asking.off(name))}
                onChanged={() => queryClient.invalidateQueries({ queryKey: ["askers"] })}
              />
            </Card>
          </li>
        ))}
      </ul>
    </section>
  );
}

/**
 * Every change, each with Undo. A fix changes several files at once, so it
 * shows as one entry with one Undo.
 */
function Changes() {
  const headingId = useId();
  const queryClient = useQueryClient();
  const changes = useQuery({ queryKey: ["changes"], queryFn: api.changes });
  const groups = useQuery({ queryKey: ["change-groups"], queryFn: api.changeGroups });
  const refresh = async () => {
    for (const queryKey of [
      ["changes"],
      ["change-groups"],
      ["project"],
      ["askers"],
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
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.connections.changes}
      </h2>
      <p className="text-muted">{t.connections.subtitle}</p>
      {undo.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(undo.error, t.connections.undoError)}
        </p>
      )}
      <div className="mt-3">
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
      </div>
    </section>
  );
}
