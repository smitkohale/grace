import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Flag } from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import { useLocation } from "wouter";
import { api, errorMessage, type Rule } from "../lib/api";
import { t } from "../strings/en";
import { Button } from "./ui/button";

/**
 * "This broke a rule" on one turn of a session: the person picks the rule
 * and, if they like, says what went wrong. Grace then shows why it broke.
 */
export function FlagTurn({
  sessionId,
  turn,
  rules,
}: {
  sessionId: number;
  turn: number;
  rules: Rule[];
}) {
  const queryClient = useQueryClient();
  const [, navigate] = useLocation();
  const ruleId = useId();
  const noteId = useId();
  const headingId = useId();
  const [open, setOpen] = useState(false);
  const [rule, setRule] = useState(rules[0]?.id ?? "");
  const [note, setNote] = useState("");
  const flag = useMutation({
    mutationFn: () =>
      api.flag(sessionId, { turn, rule_id: rule, note: note.trim() === "" ? null : note.trim() }),
    onSuccess: async (incident) => {
      await queryClient.invalidateQueries({ queryKey: ["incidents"] });
      navigate(`/problems/${incident.row.id}`);
    },
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    flag.mutate();
  };

  if (!open) {
    return (
      <Button
        variant="ghost"
        size="sm"
        onClick={() => setOpen(true)}
        aria-label={t.flag.openLabel(turn)}
        className="shrink-0 text-teal-strong"
      >
        <Flag aria-hidden="true" />
        {t.flag.open}
      </Button>
    );
  }
  return (
    <form
      onSubmit={submit}
      aria-labelledby={headingId}
      className="basis-full space-y-3 rounded-control border border-line bg-paper p-3"
    >
      <p id={headingId} className="font-medium">
        {t.flag.heading(turn)}
      </p>
      <div>
        <label htmlFor={ruleId} className="block text-sm text-muted">
          {t.flag.rule}
        </label>
        <select
          id={ruleId}
          value={rule}
          onChange={(event) => setRule(event.target.value)}
          className="mt-1 h-9 w-full rounded-control border border-muted bg-surface px-2 text-ink"
        >
          {rules.map((item) => (
            <option key={item.id} value={item.id}>
              {`${item.id}: ${item.text}`}
            </option>
          ))}
        </select>
      </div>
      <div>
        <label htmlFor={noteId} className="block text-sm text-muted">
          {t.flag.note}
        </label>
        <input
          id={noteId}
          value={note}
          onChange={(event) => setNote(event.target.value)}
          placeholder={t.flag.notePlaceholder}
          className="mt-1 h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink placeholder:text-muted"
        />
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" disabled={flag.isPending || rule === ""}>
          {t.flag.submit}
        </Button>
        <Button type="button" variant="ghost" onClick={() => setOpen(false)}>
          {t.flag.cancel}
        </Button>
      </div>
      {flag.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(flag.error, t.flag.error)}
        </p>
      )}
    </form>
  );
}
