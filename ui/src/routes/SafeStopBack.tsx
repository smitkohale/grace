import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft } from "lucide-react";
import { type ReactNode, useEffect, useRef } from "react";
import { Link } from "wouter";
import { AgentsAgain } from "../components/AgentsAgain";
import { BusyButton } from "../components/ui/busy-button";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, errorMessage } from "../lib/api";
import {
  type BackPreview,
  backHref,
  listHref,
  refusal,
  safeStop,
  type WentBack,
} from "../lib/safeStop";
import { dateTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

const words = t.safeStop.back;

/**
 * Going back to a checkpoint (spec §8.8): what would change, then the person's
 * yes, then what happened, with Undo. Undoing is going back too, to the
 * checkpoint from just before, so it has the same preview.
 */
export function SafeStopBack({ project: id, checkpoint }: { project: number; checkpoint: string }) {
  const queryClient = useQueryClient();
  const heading = useRef<HTMLHeadingElement>(null);
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const project = projects.data?.find((one) => one.id === id);
  usePageTitle(project ? words.pageTitle(project.name) : undefined);
  const preview = useQuery({
    queryKey: ["safe-stop-back", id, checkpoint],
    queryFn: () => safeStop.look(id, checkpoint),
    // What's on the screen is what the person says yes to.
    gcTime: 0,
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
  const back = useMutation({
    mutationFn: (seen: string) => safeStop.goBack(id, checkpoint, seen),
    onSettled: async () => {
      for (const queryKey of [["project", id], ["projects"], ["home"]])
        await queryClient.invalidateQueries({ queryKey });
    },
    onError: async (error) => {
      if (refusal(error)?.kind === "changed") await preview.refetch();
    },
  });
  const went = back.data;
  // The button that was pressed is gone, so the keyboard goes on from here.
  useEffect(() => {
    if (went) heading.current?.focus();
  }, [went]);

  const look = went?.did ?? preview.data;
  const isUndo = look?.checkpoint.reason === "before_restore";
  const title = (() => {
    if (went) return isUndo ? words.undone : words.done;
    return isUndo ? words.undoTitle : words.title;
  })();

  return (
    <div className="mx-auto max-w-3xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={listHref(id)}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4" aria-hidden="true" />
        {words.toList}
      </Link>
      <h1
        ref={heading}
        tabIndex={-1}
        className="mt-4 font-display text-3xl font-semibold tracking-tight break-words"
      >
        {title}
      </h1>
      {look && (
        <p className="mt-1 text-muted">
          {project && `${project.name} · `}
          {words.from(
            dateTime(new Date(look.checkpoint.made_ms).toISOString()),
            t.safeStop.reason[look.checkpoint.reason],
          )}
        </p>
      )}
      {preview.isPending && <Skeleton className="mt-6 h-48" />}
      {preview.isError && !went && (
        <Problem
          text={errorMessage(preview.error, words.loadError)}
          again={refusal(preview.error)?.kind === "gone" ? undefined : () => void preview.refetch()}
        />
      )}
      {went ? (
        <Went id={id} went={went} isUndo={isUndo} hasRules={project?.has_rules ?? false} />
      ) : (
        preview.data && (
          <Before
            id={id}
            preview={preview.data}
            isUndo={isUndo}
            busy={back.isPending || preview.isFetching}
            error={back.error}
            onGo={() => back.mutate(preview.data.seen)}
          />
        )
      )}
    </div>
  );
}

function Problem({ text, again }: { text: string; again?: () => void }) {
  return (
    <div className="mt-6 space-y-3">
      <p role="alert" className="break-words text-coral">
        {text}
      </p>
      {again && (
        <Button variant="secondary" onClick={again}>
          {words.retry}
        </Button>
      )}
    </div>
  );
}

function Before({
  id,
  preview,
  isUndo,
  busy,
  error,
  onGo,
}: {
  id: number;
  preview: BackPreview;
  isUndo: boolean;
  busy: boolean;
  error: unknown;
  onGo: () => void;
}) {
  const stop = refusal(error);
  const changed = stop?.kind === "changed";
  const nothing = preview.files.length === 0 && preview.staged.length === 0;
  const kept = (stop?.about as { kept?: unknown } | undefined)?.kept;
  return (
    <div className="mt-6 space-y-5">
      {error !== null && !busy && (
        <div role="alert" className="break-words text-coral">
          <p>{changed ? words.changed : errorMessage(error, words.error)}</p>
          {stop?.kind === "halfway" && typeof kept === "string" && (
            <p className="mt-1">
              {words.failed} <span className="font-mono text-xs break-all">{kept}</span>
            </p>
          )}
        </div>
      )}
      {nothing ? (
        <>
          <p>{words.nothing}</p>
          <Button asChild variant="secondary">
            <Link href={listHref(id)}>{words.toList}</Link>
          </Button>
        </>
      ) : (
        <>
          <WhatChanges preview={preview} />
          <Card className="space-y-1 px-4 py-3">
            <p className="font-medium">{words.stopFirst}</p>
            <p>{words.safe}</p>
          </Card>
          <div className="flex flex-wrap items-center gap-3">
            <BusyButton
              busy={busy}
              onClick={() => {
                if (!busy) onGo();
              }}
            >
              {isUndo ? words.goUndo : words.go}
            </BusyButton>
            <Button asChild variant="ghost">
              <Link href={listHref(id)}>{words.cancel}</Link>
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

const ORDER = ["goes", "changes", "appears"] as const;

function WhatChanges({ preview }: { preview: BackPreview }) {
  const { files, staged, left_alone: left } = preview;
  return (
    <div className="space-y-4">
      <p className="text-lg font-medium">
        {files.length > 0 ? words.summary(files.length) : words.onlyStaged}
      </p>
      {/* What goes away first: that's what people would miss. */}
      {ORDER.map((what) => {
        const paths = files.filter((file) => file.what === what).map((file) => file.path);
        return (
          paths.length > 0 && (
            <Group key={what} title={words.groups[what](paths.length)} paths={paths} />
          )
        );
      })}
      <ul className="space-y-1 text-muted">
        {preview.files_only && <li>{words.filesOnly}</li>}
        {staged.length > 0 && <li>{words.staged(staged.length)}</li>}
        {preview.head_moved && <li>{words.commits(preview.commits_since)}</li>}
      </ul>
      {left.length > 0 && (
        <details>
          <summary className="cursor-pointer text-teal-strong">
            {words.leftAlone(left.length)}
          </summary>
          <Paths>
            {left.map(({ path, why }) => (
              <li key={path}>
                <span className="font-mono text-xs break-all">{path}</span>
                <span className="text-sm text-muted">{`, ${words.why[why]}`}</span>
              </li>
            ))}
          </Paths>
        </details>
      )}
    </div>
  );
}

function Group({ title, paths }: { title: string; paths: string[] }) {
  return (
    <section>
      <h2 className="font-medium">{title}</h2>
      <Paths>
        {paths.map((path) => (
          <li key={path} className="font-mono text-xs break-all">
            {path}
          </li>
        ))}
      </Paths>
    </section>
  );
}

/** A long list scrolls by itself, and the keyboard can reach it. */
function Paths({ children }: { children: ReactNode }) {
  return (
    <Card className="mt-2">
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling area has to take the keyboard */}
      <ul tabIndex={0} className="max-h-72 space-y-1 overflow-auto px-4 py-3">
        {children}
      </ul>
    </Card>
  );
}

function Went({
  id,
  went,
  isUndo,
  hasRules,
}: {
  id: number;
  went: WentBack;
  isUndo: boolean;
  hasRules: boolean;
}) {
  const rulesFile = went.did.files.some(({ path }) => path === "AGENTS.md" || path === "CLAUDE.md");
  return (
    <div className="mt-6 space-y-5">
      <p>{went.problem ? words.notTold(went.problem) : isUndo ? words.toldUndo : words.told}</p>
      {went.kept && (
        <p>
          {words.kept} <span className="font-mono text-xs break-all">{went.kept}</span>
        </p>
      )}
      {hasRules && rulesFile && <AgentsAgain projectId={id} />}
      <div className="flex flex-wrap items-center gap-3">
        <Button asChild>
          <Link href={listHref(id)}>{words.toList}</Link>
        </Button>
        {went.undo && (
          <>
            <Button asChild variant="secondary">
              <Link href={backHref(id, went.undo.id)}>{words.undo}</Link>
            </Button>
            <span className="text-sm text-muted">{words.undoHelp}</span>
          </>
        )}
      </div>
    </div>
  );
}
