import { useMutation } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { api, type CheckKind, errorMessage, type Rule } from "../lib/api";
import { checkWords, patternToPlain, plainToPattern } from "../lib/checks";
import { t } from "../strings/en";
import { PreviewSwitch } from "./PreviewSwitch";
import { Button } from "./ui/button";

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
  notIn = [],
  onShowWhatsLeft,
  onChanged,
}: {
  projectId: number;
  rule: Rule;
  /** The AIs that don't run this project's blocks yet, by name. */
  notIn?: string[];
  /** Leads to what's left to do about that. */
  onShowWhatsLeft?: () => void;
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
          <PreviewSwitch
            on={check?.block ?? false}
            label={t.advanced.block}
            name={t.advanced.blockLabel(rule.id)}
            help={t.advanced.blockHelp}
            previewKey={["block-preview", projectId, rule.id]}
            preview={(on) => api.blockPreview(projectId, rule.id, on)}
            apply={(on, files) => api.setBlock(projectId, rule.id, on, files)}
            done={(on) => {
              if (!on) return t.advanced.blockOff(rule.id);
              return notIn.length > 0 ? t.hooks.almost(notIn) : t.advanced.blockOn(rule.id);
            }}
            onChanged={onChanged}
          />
        )}
        {check?.block && notIn.length > 0 && (
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span>{t.advanced.notYet(notIn)}</span>
            <Button variant="ghost" size="sm" onClick={onShowWhatsLeft}>
              {t.advanced.whatsLeft}
            </Button>
          </p>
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
