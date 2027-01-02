import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { NotebookPen } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import {
  ApiError,
  api,
  errorMessage,
  type MemoryCite,
  type MemoryFinding,
  type MemorySource,
} from "../lib/api";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/** What was done last, which is said once its card is gone. */
type Did =
  | { what: "taken"; source: MemorySource; group: number }
  | { what: "undone" }
  | { what: "dismissed" };

/**
 * What the AIs wrote down for themselves that goes against the project's rules
 * (spec §8.8): what both say, and taking it out, with Undo. Shows nothing when
 * there's nothing to say.
 */
export function MemoryFindings({ projectId }: { projectId: number }) {
  const queryClient = useQueryClient();
  const headingId = useId();
  const queryKey = ["project", projectId, "memory"];
  const look = useQuery({ queryKey, queryFn: () => api.memory(projectId) });
  const [did, setDid] = useState<Did | null>(null);
  // The button that was pressed goes with its card, so the focus moves here.
  const said = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (did) said.current?.focus();
  }, [did]);

  const refresh = async () => {
    for (const key of [queryKey, ["home"], ["changes"], ["change-groups"]]) {
      await queryClient.invalidateQueries({ queryKey: key });
    }
  };
  const dismiss = useMutation({
    mutationFn: ({ finding, dismissed }: { finding: MemoryFinding; dismissed: boolean }) =>
      api.dismissMemory(projectId, finding.key, finding.rule_id, dismissed),
    onSuccess: (now, { dismissed }) => {
      queryClient.setQueryData(queryKey, now);
      void queryClient.invalidateQueries({ queryKey: ["home"] });
      setDid(dismissed ? { what: "dismissed" } : null);
    },
  });
  const undo = useMutation({
    mutationFn: (group: number) => api.undoGroup(group),
    onSuccess: async () => {
      await refresh();
      setDid({ what: "undone" });
    },
  });

  if (look.isError) {
    return (
      <p role="alert" className="mt-4 text-coral">
        {errorMessage(look.error, t.memory.loadError)}
      </p>
    );
  }
  const findings = look.data?.findings ?? [];
  const unread = look.data?.unread ?? [];
  const open = findings.filter((one) => !one.dismissed);
  const fine = findings.filter((one) => one.dismissed);
  if (findings.length + unread.length === 0 && !did) return null;

  return (
    <section aria-labelledby={headingId} className="mt-6 space-y-3">
      <div>
        <h3 id={headingId} className="font-display text-base font-semibold">
          {t.memory.heading}
        </h3>
        <p className="text-muted">{t.memory.help}</p>
      </div>
      {did && (
        <div ref={said} tabIndex={-1} className="flex flex-wrap items-center gap-3 outline-none">
          <p role="status">
            {did.what === "taken"
              ? t.memory.taken(t.memory.sources[did.source])
              : did.what === "undone"
                ? t.memory.undone
                : t.memory.put}
          </p>
          {did.what === "taken" && (
            <BusyButton
              variant="secondary"
              size="sm"
              busy={undo.isPending}
              onClick={() => {
                if (!undo.isPending) undo.mutate(did.group);
              }}
            >
              {t.memory.undo}
            </BusyButton>
          )}
        </div>
      )}
      {(undo.isError || dismiss.isError) && (
        <p role="alert" className="text-coral">
          {undo.isError
            ? errorMessage(undo.error, t.connections.undoError)
            : errorMessage(dismiss.error, t.memory.error)}
        </p>
      )}
      {open.length > 0 && (
        <ul className="space-y-3">
          {open.map((finding) => (
            <li key={`${finding.key} ${finding.rule_id}`}>
              <FindingCard
                projectId={projectId}
                finding={finding}
                onFine={() => dismiss.mutate({ finding, dismissed: true })}
                onTaken={async (group) => {
                  await refresh();
                  setDid({ what: "taken", source: finding.source, group });
                }}
              />
            </li>
          ))}
        </ul>
      )}
      {unread.map((one) => (
        <p key={one.path} className="text-sm break-words text-muted">
          {t.memory.unread} <span className="font-mono text-xs break-all">{one.path}</span>{" "}
          {one.why}
        </p>
      ))}
      {fine.length > 0 && (
        <details>
          <summary className="cursor-pointer text-teal-strong">
            {t.memory.dismissed(fine.length)}
          </summary>
          <ul className="mt-2 space-y-2">
            {fine.map((finding) => (
              <li
                key={`${finding.key} ${finding.rule_id}`}
                className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1"
              >
                <span className="min-w-0 break-words">
                  {t.memory.says(t.memory.sources[finding.source], finding.says)}
                </span>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t.memory.showAgainLabel(finding.says)}
                  onClick={() => dismiss.mutate({ finding, dismissed: false })}
                >
                  {t.memory.showAgain}
                </Button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

function FindingCard({
  projectId,
  finding,
  onFine,
  onTaken,
}: {
  projectId: number;
  finding: MemoryFinding;
  onFine: () => void;
  onTaken: (group: number) => Promise<void>;
}) {
  const source = t.memory.sources[finding.source];
  const [taking, setTaking] = useState(false);
  const takeOutId = useId();
  return (
    <Card className="space-y-2 px-4 py-3">
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <p className="flex min-w-0 flex-1 basis-56 items-start gap-2 font-medium">
          <NotebookPen className="mt-0.5 size-4 shrink-0 text-amber-strong" aria-hidden="true" />
          <span className="min-w-0 break-words">{t.memory.says(source, finding.says)}</span>
        </p>
        <span className="rounded-full border border-amber-strong px-2.5 py-0.5 text-sm font-medium">
          {t.memory.sure[finding.sureness]}
        </span>
      </div>
      <p className="break-words">{t.memory.ruleSays(finding.rule_id, finding.rule_says)}</p>
      <p className="break-words text-muted">{finding.because}</p>
      {finding.came_back && <p className="break-words">{t.memory.cameBack(source)}</p>}
      <details>
        <summary className="cursor-pointer text-teal-strong">{t.memory.evidence}</summary>
        <dl className="mt-1 text-muted">
          <Place name={t.memory.inMemory} cite={finding.memory} />
          <Place name={t.memory.inRules} cite={finding.rule} />
        </dl>
      </details>
      {!finding.can_take_out && (
        <p className="font-medium break-words">{t.memory.elsewhere(finding.memory.row)}</p>
      )}
      {taking ? (
        <TakeOut
          projectId={projectId}
          finding={finding}
          onTaken={onTaken}
          onCancel={() => {
            setTaking(false);
            // Once the button is back.
            requestAnimationFrame(() => document.getElementById(takeOutId)?.focus());
          }}
        />
      ) : (
        <div className="flex flex-wrap items-center gap-3">
          {finding.can_take_out && (
            <Button
              id={takeOutId}
              aria-label={t.memory.takeOutLabel(finding.says)}
              onClick={() => setTaking(true)}
            >
              {t.memory.takeOut}
            </Button>
          )}
          <Button variant="ghost" aria-label={t.memory.fineLabel(finding.says)} onClick={onFine}>
            {t.memory.fine}
          </Button>
        </div>
      )}
    </Card>
  );
}

function Place({ name, cite }: { name: string; cite: MemoryCite }) {
  return (
    <div className="mt-1">
      <dt className="text-sm">{name}</dt>
      <dd className="font-mono text-xs break-all">
        {t.memory.place(cite.path, cite.line, cite.row)}
      </dd>
    </div>
  );
}

/** The lines that go, and a yes to exactly that (R12). */
function TakeOut({
  projectId,
  finding,
  onTaken,
  onCancel,
}: {
  projectId: number;
  finding: MemoryFinding;
  onTaken: (group: number) => Promise<void>;
  onCancel: () => void;
}) {
  const box = useRef<HTMLElement>(null);
  useEffect(() => box.current?.focus(), []);
  const plan = useQuery({
    queryKey: ["memory-removal", projectId, finding.key],
    queryFn: () => api.memoryRemoval(projectId, finding.key),
    gcTime: 0,
    staleTime: 0,
  });
  const take = useMutation({
    mutationFn: (token: string) => api.takeOutMemory(projectId, finding.key, token),
    onSuccess: ({ group_id }) => onTaken(group_id),
    onError: (error) => {
      if (error instanceof ApiError && error.status === 409) void plan.refetch();
    },
  });
  const moved = take.error instanceof ApiError && take.error.status === 409;
  return (
    <section
      ref={box}
      tabIndex={-1}
      aria-label={t.memory.takeOutLabel(finding.says)}
      className="space-y-3 rounded-control border border-line p-3 outline-none"
    >
      {plan.isPending && <Skeleton className="h-16" />}
      {plan.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(plan.error, t.memory.planError)}
        </p>
      )}
      {take.isError && (
        <p role="alert" className={moved ? undefined : "text-coral"}>
          {moved ? t.memory.moved : errorMessage(take.error, t.memory.error)}
        </p>
      )}
      {plan.data && !plan.isError && (
        <>
          <p>{t.memory.goes}</p>
          <ul className="space-y-3">
            {plan.data.parts.map((part) => (
              <li key={`${part.path} ${part.lines[0]}`}>
                <p className="font-mono text-xs break-all text-muted">
                  {t.memory.lines(part.path, ...part.lines)}
                </p>
                <pre className="mt-1 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs break-words whitespace-pre-wrap">
                  {part.text}
                </pre>
              </li>
            ))}
          </ul>
          {plan.data.note && <p className="break-words">{plan.data.note}</p>}
        </>
      )}
      <div className="flex flex-wrap items-center gap-3">
        {plan.data && !plan.isError && (
          <BusyButton
            busy={take.isPending || plan.isFetching}
            onClick={() => {
              if (!take.isPending && !plan.isFetching) take.mutate(plan.data.token);
            }}
          >
            {t.memory.takeOut}
          </BusyButton>
        )}
        <Button variant="ghost" onClick={onCancel} disabled={take.isPending}>
          {t.memory.cancel}
        </Button>
      </div>
    </section>
  );
}
