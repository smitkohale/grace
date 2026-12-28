import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { type AppliedSwitch, api, errorMessage, type SwitchPlan } from "../lib/api";
import { t } from "../strings/en";
import { ChangesPreview, chosenOptional } from "./ChangesPreview";
import { Button } from "./ui/button";
import { Skeleton } from "./ui/skeleton";
import { Switch } from "./ui/switch";

/**
 * A switch that changes the person's files: it shows the changes and waits
 * for a yes, as a fix does, then offers Undo (R12).
 */
export function PreviewSwitch({
  on,
  label,
  name = label,
  help,
  previewKey,
  preview,
  apply,
  done,
  problem,
  onChanged,
}: {
  on: boolean;
  label: string;
  /** What a screen reader calls it, when the label alone doesn't say enough. */
  name?: string;
  help: string;
  /** Tells its preview apart from other switches' previews. */
  previewKey: unknown[];
  preview: (on: boolean) => Promise<SwitchPlan>;
  apply: (on: boolean, files: string[]) => Promise<AppliedSwitch>;
  /** What to say once it's on or off. */
  done: (on: boolean) => string;
  /** What to say when it's on but didn't work when Grace tried it. */
  problem?: (why: string) => string;
  onChanged: () => unknown;
}) {
  const queryClient = useQueryClient();
  // The state asked for, while its changes are shown.
  const [want, setWant] = useState<boolean | null>(null);
  const [skipped, setSkipped] = useState<string[]>([]);
  const [applied, setApplied] = useState<(AppliedSwitch & { on: boolean }) | null>(null);
  const [undone, setUndone] = useState(false);
  const plan = useQuery({
    queryKey: [...previewKey, want],
    queryFn: () => preview(want ?? true),
    enabled: want !== null,
    gcTime: 0,
  });
  const refresh = async () => {
    await queryClient.invalidateQueries({ queryKey: ["changes"] });
    await queryClient.invalidateQueries({ queryKey: ["change-groups"] });
    await onChanged();
  };
  const change = useMutation({
    mutationFn: (next: boolean) => apply(next, chosenOptional(plan.data?.changes ?? [], skipped)),
    onSuccess: async (result, next) => {
      await refresh();
      setWant(null);
      setSkipped([]);
      setApplied({ ...result, on: next });
    },
  });
  const undo = useMutation({
    mutationFn: (group: number) => api.undoGroup(group),
    onSuccess: async () => {
      await refresh();
      setApplied(null);
      setUndone(true);
    },
  });

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3">
        <Switch
          checked={want ?? on}
          onCheckedChange={(next) => {
            setWant(next);
            setApplied(null);
            setUndone(false);
          }}
          disabled={want !== null || change.isPending}
          aria-label={name}
        />
        <span aria-hidden="true">{label}</span>
      </div>
      <p className="text-sm text-muted">{help}</p>
      {want !== null && (
        <div className="space-y-3 rounded-control border border-line p-3">
          {plan.isPending && <Skeleton className="h-16" />}
          {plan.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(plan.error, t.changeSwitch.error)}
            </p>
          )}
          {plan.data && (
            <>
              <p className="break-words">{plan.data.summary}</p>
              {plan.data.changes.length > 0 && (
                <ChangesPreview
                  changes={plan.data.changes}
                  skipped={skipped}
                  onSkippedChange={setSkipped}
                />
              )}
            </>
          )}
          <div className="flex flex-wrap items-center gap-3">
            <Button onClick={() => change.mutate(want)} disabled={!plan.data || change.isPending}>
              {want ? t.changeSwitch.turnOn : t.changeSwitch.turnOff}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                setWant(null);
                setSkipped([]);
              }}
              disabled={change.isPending}
            >
              {t.changeSwitch.cancel}
            </Button>
          </div>
          {change.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(change.error, t.changeSwitch.error)}
            </p>
          )}
        </div>
      )}
      {applied && (
        <div className="flex flex-wrap items-center gap-3">
          {applied.problem && problem ? (
            <p role="alert" className="text-coral">
              {problem(applied.problem)}
            </p>
          ) : (
            <p role="status">{done(applied.on)}</p>
          )}
          {applied.group_id !== null && (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => applied.group_id !== null && undo.mutate(applied.group_id)}
              disabled={undo.isPending}
            >
              {t.changeSwitch.undo}
            </Button>
          )}
        </div>
      )}
      {undone && <p role="status">{t.changeSwitch.undone}</p>}
      {undo.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(undo.error, t.connections.undoError)}
        </p>
      )}
    </div>
  );
}
