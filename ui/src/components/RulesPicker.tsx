import { useMutation } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { api, errorMessage, type Rule } from "../lib/api";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Switch } from "./ui/switch";

interface Item {
  key: number;
  id: string | null;
  text: string;
  include: boolean;
  pinned: boolean;
}

/**
 * Choosing a project's first rules (DESIGN §2, step 3): rules found in its
 * instruction files arrive ticked; people untick, mark as important, or add
 * their own.
 */
export function RulesPicker({
  projectId,
  suggested,
  onSaved,
}: {
  projectId: number;
  suggested: { id: string | null; text: string }[];
  onSaved: (rules: Rule[]) => void;
}) {
  const addId = useId();
  const [items, setItems] = useState<Item[]>(() =>
    suggested.map((rule, key) => ({ key, ...rule, include: true, pinned: false })),
  );
  const [draft, setDraft] = useState("");
  const save = useMutation({
    mutationFn: () =>
      api.setupRules(
        projectId,
        items
          .filter((item) => item.include)
          .map((item) => ({ id: item.id, text: item.text, pinned: item.pinned })),
      ),
    onSuccess: onSaved,
  });
  const change = (key: number, patch: Partial<Item>) =>
    setItems((all) => all.map((item) => (item.key === key ? { ...item, ...patch } : item)));
  const add = (event: FormEvent) => {
    event.preventDefault();
    const text = draft.trim();
    if (!text) return;
    setItems((all) => [
      ...all,
      { key: all.length + 1000, id: null, text, include: true, pinned: false },
    ]);
    setDraft("");
  };

  return (
    <div className="space-y-4">
      <div className="space-y-2 text-muted">
        <p>{suggested.length > 0 ? t.rules.foundIn : t.rules.noneFound}</p>
        <p>{t.rules.pinHelp}</p>
      </div>
      {items.length > 0 && (
        <ul className="space-y-2">
          {items.map((item) => (
            <li key={item.key}>
              <Card className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
                <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3">
                  <input
                    type="checkbox"
                    checked={item.include}
                    onChange={(event) => change(item.key, { include: event.target.checked })}
                    className="mt-1 size-4 shrink-0 accent-teal-strong"
                  />
                  <span className="min-w-0 break-words">
                    {/* The space is for screen readers: the box goes by all of this. */}
                    {item.id && (
                      <>
                        <span className="mr-1 font-mono text-xs text-muted">{item.id}</span>{" "}
                      </>
                    )}
                    {item.text}
                  </span>
                </label>
                <span className="flex items-center gap-2 text-muted">
                  <Switch
                    checked={item.pinned}
                    onCheckedChange={(pinned) => change(item.key, { pinned })}
                    disabled={!item.include}
                    aria-label={t.rules.pin(item.id ?? item.text)}
                  />
                  <span aria-hidden="true">{t.rules.pinShort}</span>
                </span>
              </Card>
            </li>
          ))}
        </ul>
      )}
      <form onSubmit={add} className="flex flex-wrap items-end gap-2">
        <div className="min-w-0 grow basis-64">
          <label htmlFor={addId} className="mb-1 block text-sm font-medium">
            {t.rules.addLabel}
          </label>
          <input
            id={addId}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            placeholder={t.rules.addPlaceholder}
            className="h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink placeholder:text-muted"
          />
        </div>
        <Button type="submit" variant="secondary">
          {t.rules.add}
        </Button>
      </form>
      <div className="flex flex-wrap items-center gap-3">
        <Button
          size="lg"
          onClick={() => save.mutate()}
          disabled={save.isPending || !items.some((item) => item.include)}
        >
          {t.rules.save}
        </Button>
        {save.isError && (
          <p role="alert" className="text-coral">
            {errorMessage(save.error, t.rules.saveError)}
          </p>
        )}
      </div>
    </div>
  );
}
