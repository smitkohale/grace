import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { api, type CheckKind, errorMessage, type Rule } from "../lib/api";
import { checkWords, patternToPlain, plainToPattern } from "../lib/checks";
import { t } from "../strings/en";
import { ChangesPreview, chosenOptional } from "./ChangesPreview";
import { Button } from "./ui/button";
import { Skeleton } from "./ui/skeleton";
import { Switch } from "./ui/switch";

type Kind = CheckKind["type"];
const KINDS: Kind[] = ["bash_forbid", "path_forbid", "text_forbid", "require_before"];

/**
 * A rule's automatic check, under "Advanced" on the Rules tab (DESIGN §3): in
 * plain words, with Grace's suggestion, and the Block switch, which shows its
 * changes and waits for a yes like a fix does.
 */
export function RuleAdvanced({
  projectId,
  rule,
  onChanged,
}: {
  projectId: number;
  rule: Rule;
  onChanged: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const check = rule.check ?? null;
  const suggestion = check ? null : (rule.suggested_check ?? null);
  const save = useMutation({
    mutationFn: (next: CheckKind | null) => api.setCheck(projectId, rule.id, next),
    onSuccess: () => {
      setEditing(false);
      onChanged();
    },
  });

  return (
    <details className="mt-2">
      <summary
        className="cursor-pointer text-teal-strong"
        aria-label={t.advanced.toggleLabel(rule.id)}
      >
        {t.advanced.toggle}
      </summary>
      <div className="mt-2 space-y-3 border-l-2 border-line pl-3">
        {editing ? (
          <CheckEditor
            initial={check}
            busy={save.isPending}
            onSave={(next) => save.mutate(next)}
            onCancel={() => setEditing(false)}
          />
        ) : check ? (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <span className="break-words">{checkWords(check)}</span>
            <Button variant="ghost" size="sm" onClick={() => setEditing(true)}>
              {t.advanced.changeCheck}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => save.mutate(null)}
              disabled={save.isPending}
            >
              {t.advanced.removeCheck}
            </Button>
          </div>
        ) : (
          <div className="space-y-2">
            <p className="text-muted">{t.advanced.noCheck}</p>
            {suggestion && (
              <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <span className="break-words">{t.advanced.suggestion(checkWords(suggestion))}</span>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => save.mutate(suggestion)}
                  disabled={save.isPending}
                >
                  {t.advanced.useThis}
                </Button>
              </div>
            )}
            <Button variant="ghost" size="sm" onClick={() => setEditing(true)}>
              {t.advanced.addCheck}
            </Button>
          </div>
        )}
        {save.isError && (
          <p role="alert" className="text-coral">
            {errorMessage(save.error, t.advanced.saveError)}
          </p>
        )}
        {(check || suggestion) && (
          <BlockSwitch
            projectId={projectId}
            ruleId={rule.id}
            on={check?.block ?? false}
            onChanged={onChanged}
          />
        )}
      </div>
    </details>
  );
}

/** What a check's text fields show: plain words where the pattern is only words. */
function fieldText(pattern: string): string {
  return patternToPlain(pattern) ?? pattern;
}

function CheckEditor({
  initial,
  busy,
  onSave,
  onCancel,
}: {
  initial: CheckKind | null;
  busy: boolean;
  onSave: (check: CheckKind) => void;
  onCancel: () => void;
}) {
  const kindId = useId();
  const wordsId = useId();
  const firstId = useId();
  const thenId = useId();
  // What the fields held to start with, and the patterns behind them: a field
  // left as it was keeps its pattern exactly, even one that isn't plain words.
  const start = {
    words:
      initial?.type === "path_forbid"
        ? initial.glob
        : initial?.type === "bash_forbid" || initial?.type === "text_forbid"
          ? fieldText(initial.pattern)
          : "",
    first: initial?.type === "require_before" ? fieldText(initial.first) : "",
    second: initial?.type === "require_before" ? fieldText(initial.then) : "",
  };
  const [kind, setKind] = useState<Kind>(initial?.type ?? "bash_forbid");
  const [words, setWords] = useState(start.words);
  const [first, setFirst] = useState(start.first);
  const [then, setThen] = useState(start.second);
  const pattern = (text: string, startText: string, startPattern: string | undefined) =>
    startPattern !== undefined && text === startText ? startPattern : plainToPattern(text);

  const build = (): CheckKind | null => {
    switch (kind) {
      case "bash_forbid":
      case "text_forbid": {
        if (words.trim() === "") return null;
        const original =
          initial?.type === "bash_forbid" || initial?.type === "text_forbid"
            ? initial.pattern
            : undefined;
        return { type: kind, pattern: pattern(words, start.words, original) };
      }
      case "path_forbid": {
        const glob = words.trim();
        if (glob === "") return null;
        // "migrations/" means everything inside it.
        return { type: kind, glob: glob.endsWith("/") ? `${glob}**` : glob };
      }
      case "require_before": {
        if (first.trim() === "" || then.trim() === "") return null;
        const order = initial?.type === "require_before" ? initial : undefined;
        return {
          type: kind,
          first: pattern(first, start.first, order?.first),
          // biome-ignore lint/suspicious/noThenProperty: the engine's name for the second command
          then: pattern(then, start.second, order?.then),
        };
      }
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const next = build();
    if (next) onSave(next);
  };
  const input = "mt-1 h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink";

  return (
    <form onSubmit={submit} className="space-y-3">
      <div>
        <label htmlFor={kindId} className="block text-sm text-muted">
          {t.advanced.kind}
        </label>
        <select
          id={kindId}
          value={kind}
          onChange={(event) => setKind(event.target.value as Kind)}
          className="mt-1 h-9 w-full rounded-control border border-muted bg-surface px-2 text-ink"
        >
          {KINDS.map((value) => (
            <option key={value} value={value}>
              {t.advanced.kinds[value]}
            </option>
          ))}
        </select>
      </div>
      {kind === "require_before" ? (
        <>
          <div>
            <label htmlFor={firstId} className="block text-sm text-muted">
              {t.advanced.firstField}
            </label>
            <input
              id={firstId}
              value={first}
              onChange={(event) => setFirst(event.target.value)}
              className={input}
            />
          </div>
          <div>
            <label htmlFor={thenId} className="block text-sm text-muted">
              {t.advanced.secondField}
            </label>
            <input
              id={thenId}
              value={then}
              onChange={(event) => setThen(event.target.value)}
              className={input}
            />
          </div>
        </>
      ) : (
        <div>
          <label htmlFor={wordsId} className="block text-sm text-muted">
            {kind === "path_forbid" ? t.advanced.folder : t.advanced.words}
          </label>
          <input
            id={wordsId}
            value={words}
            onChange={(event) => setWords(event.target.value)}
            className={input}
          />
        </div>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" variant="secondary" disabled={busy || build() === null}>
          {t.advanced.save}
        </Button>
        <Button type="button" variant="ghost" onClick={onCancel}>
          {t.advanced.cancel}
        </Button>
      </div>
    </form>
  );
}

function BlockSwitch({
  projectId,
  ruleId,
  on,
  onChanged,
}: {
  projectId: number;
  ruleId: string;
  on: boolean;
  onChanged: () => void;
}) {
  const queryClient = useQueryClient();
  // The state asked for, while its changes are shown.
  const [want, setWant] = useState<boolean | null>(null);
  const [skipped, setSkipped] = useState<string[]>([]);
  const [done, setDone] = useState<{ on: boolean; group: number | null } | null>(null);
  const [undone, setUndone] = useState(false);
  const preview = useQuery({
    queryKey: ["block-preview", projectId, ruleId, want],
    queryFn: () => api.blockPreview(projectId, ruleId, want ?? true),
    enabled: want !== null,
    gcTime: 0,
  });
  const refresh = async () => {
    await queryClient.invalidateQueries({ queryKey: ["changes"] });
    await queryClient.invalidateQueries({ queryKey: ["change-groups"] });
    onChanged();
  };
  const apply = useMutation({
    mutationFn: (next: boolean) =>
      api.setBlock(projectId, ruleId, next, chosenOptional(preview.data?.changes ?? [], skipped)),
    onSuccess: async (result, next) => {
      setWant(null);
      setSkipped([]);
      setDone({ on: next, group: result.group_id });
      await refresh();
    },
  });
  const undo = useMutation({
    mutationFn: (group: number) => api.undoGroup(group),
    onSuccess: async () => {
      setDone(null);
      setUndone(true);
      await refresh();
    },
  });

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3">
        <Switch
          checked={want ?? on}
          onCheckedChange={(next) => {
            setWant(next);
            setDone(null);
            setUndone(false);
          }}
          disabled={want !== null || apply.isPending}
          aria-label={t.advanced.blockLabel(ruleId)}
        />
        <span aria-hidden="true">{t.advanced.block}</span>
      </div>
      <p className="text-sm text-muted">{t.advanced.blockHelp}</p>
      {want !== null && (
        <div className="space-y-3 rounded-control border border-line p-3">
          {preview.isPending && <Skeleton className="h-16" />}
          {preview.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(preview.error, t.advanced.blockError)}
            </p>
          )}
          {preview.data && (
            <>
              <p className="break-words">{preview.data.summary}</p>
              {preview.data.changes.length > 0 && (
                <ChangesPreview
                  changes={preview.data.changes}
                  skipped={skipped}
                  onSkippedChange={setSkipped}
                />
              )}
            </>
          )}
          <div className="flex flex-wrap items-center gap-3">
            <Button onClick={() => apply.mutate(want)} disabled={!preview.data || apply.isPending}>
              {want ? t.advanced.turnOn : t.advanced.turnOff}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                setWant(null);
                setSkipped([]);
              }}
              disabled={apply.isPending}
            >
              {t.advanced.cancel}
            </Button>
          </div>
          {apply.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(apply.error, t.advanced.blockError)}
            </p>
          )}
        </div>
      )}
      {done && (
        <div role="status" className="flex flex-wrap items-center gap-3">
          <span>{done.on ? t.advanced.blockOn(ruleId) : t.advanced.blockOff(ruleId)}</span>
          {done.group !== null && (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => done.group !== null && undo.mutate(done.group)}
              disabled={undo.isPending}
            >
              {t.advanced.undo}
            </Button>
          )}
        </div>
      )}
      {undone && <p role="status">{t.advanced.undone}</p>}
      {undo.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(undo.error, t.connections.undoError)}
        </p>
      )}
    </div>
  );
}
