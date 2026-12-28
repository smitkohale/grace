import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Circle, CircleCheck, CircleDot, type LucideIcon, Trash2 } from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import { Link } from "wouter";
import { ScanProblem } from "../components/ScanProblem";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, errorMessage, type TaskList, type TaskStatus, type UserTask } from "../lib/api";
import { lineHref } from "../lib/links";
import { relativeTime } from "../lib/time";
import { useScan } from "../lib/useScan";
import { t } from "../strings/en";

const STATUS_ICON: Record<TaskStatus, LucideIcon> = {
  in_progress: CircleDot,
  pending: Circle,
  completed: CircleCheck,
};

type SessionList = TaskList["sessions"][number];

function TaskRows({ tasks }: { tasks: SessionList["tasks"] }) {
  return (
    <ul className="space-y-1">
      {tasks.map((task) => {
        const Icon = STATUS_ICON[task.status];
        return (
          <li key={`${task.at.line_no}-${task.text}`} className="flex items-start gap-3">
            <span className="flex w-28 shrink-0 items-center gap-2 text-muted">
              <Icon className="size-4 shrink-0 text-teal-strong" aria-hidden="true" />
              {t.tasks.status[task.status]}
            </span>
            <Link
              href={lineHref(task.at)}
              className="min-w-0 break-words underline-offset-4 hover:underline"
            >
              {task.text}
            </Link>
          </li>
        );
      })}
    </ul>
  );
}

function SessionTasks({ session }: { session: SessionList }) {
  const headingId = useId();
  const inProgress = session.tasks.filter((task) => task.status === "in_progress");
  const pending = session.tasks.filter((task) => task.status === "pending");
  const done = session.tasks.filter((task) => task.status === "completed");
  const open = [...inProgress, ...pending];
  const meta = [t.toolNames[session.tool], relativeTime(session.last_active_at)];
  return (
    <Card className="px-4 py-3">
      <section aria-labelledby={headingId}>
        <h3 id={headingId} className="font-medium break-words">
          {session.title ?? t.sessions.untitled}
        </h3>
        <p className="text-muted">{meta.filter(Boolean).join(" · ")}</p>
        {open.length > 0 && (
          <div className="mt-3">
            <TaskRows tasks={open} />
          </div>
        )}
        {done.length > 0 && (
          <details className="mt-3">
            <summary className="cursor-pointer text-teal-strong">
              {t.tasks.finished(done.length)}
            </summary>
            <div className="mt-2">
              <TaskRows tasks={done} />
            </div>
          </details>
        )}
      </section>
    </Card>
  );
}

function YourTasks({ id, tasks }: { id: number; tasks: UserTask[] }) {
  const queryClient = useQueryClient();
  const inputId = useId();
  const [draft, setDraft] = useState("");
  const [deleted, setDeleted] = useState<UserTask | null>(null);
  const refresh = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["project", id] }),
      queryClient.invalidateQueries({ queryKey: ["home"] }),
    ]);
  };
  const add = useMutation({
    mutationFn: () => api.addTask(id, draft),
    onSuccess: () => {
      setDraft("");
      return refresh();
    },
  });
  const change = useMutation({
    mutationFn: (change: () => Promise<UserTask>) => change(),
    onSuccess: refresh,
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (draft.trim()) add.mutate();
  };
  const remove = (task: UserTask) =>
    change.mutate(() => api.deleteTask(id, task.id), { onSuccess: () => setDeleted(task) });
  const failed = add.error ?? change.error;

  return (
    <>
      {tasks.length > 0 && (
        <Card className="mt-3 overflow-hidden">
          <ul className="divide-y divide-line">
            {tasks.map((task) => (
              <li key={task.id} className="flex items-start gap-3 px-4 py-2">
                <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3 py-1">
                  <input
                    type="checkbox"
                    checked={task.done_at !== null}
                    disabled={change.isPending}
                    onChange={(event) => {
                      const done = event.target.checked;
                      change.mutate(() => api.setTaskDone(id, task.id, done));
                    }}
                    className="mt-1 size-4 shrink-0 accent-teal-strong"
                  />
                  <span
                    className={
                      task.done_at
                        ? "min-w-0 break-words text-muted line-through"
                        : "min-w-0 break-words"
                    }
                  >
                    {task.text}
                  </span>
                </label>
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={t.tasks.remove(task.text)}
                  disabled={change.isPending}
                  onClick={() => remove(task)}
                >
                  <Trash2 aria-hidden="true" />
                </Button>
              </li>
            ))}
          </ul>
        </Card>
      )}
      <div role="status">
        {deleted && (
          <p className="mt-2 flex flex-wrap items-center gap-x-3">
            <span className="min-w-0 break-words">{t.tasks.deleted(deleted.text)}</span>
            <Button
              variant="link"
              className="h-auto px-0"
              onClick={() =>
                change.mutate(() => api.restoreTask(id, deleted.id), {
                  onSuccess: () => setDeleted(null),
                })
              }
            >
              {t.tasks.undo}
            </Button>
          </p>
        )}
      </div>
      <form onSubmit={submit} className="mt-4 flex flex-wrap items-end gap-2">
        <div className="min-w-0 grow basis-64">
          <label htmlFor={inputId} className="mb-1 block text-sm font-medium">
            {t.tasks.addLabel}
          </label>
          <input
            id={inputId}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            placeholder={t.tasks.addPlaceholder}
            className="h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink placeholder:text-muted"
          />
        </div>
        <Button type="submit" variant="secondary" disabled={add.isPending}>
          {t.tasks.add}
        </Button>
      </form>
      {failed && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(failed, t.tasks.saveError)}
        </p>
      )}
    </>
  );
}

/** A project's Tasks tab (DESIGN §3): yours, then each session's task list. */
export function ProjectTasks({ id }: { id: number }) {
  const [yoursId, agentsId] = [useId(), useId()];
  const scan = useScan();
  const tasks = useQuery({ queryKey: ["project", id, "tasks"], queryFn: () => api.tasks(id) });

  return (
    <>
      <ScanProblem scan={scan} />
      <section className="mt-8" aria-labelledby={yoursId}>
        <h2 id={yoursId} className="font-display text-lg font-semibold">
          {t.tasks.yours}
        </h2>
        <p className="text-muted">{t.tasks.yoursHelp}</p>
        {tasks.isPending && <Skeleton className="mt-3 h-24" />}
        {tasks.isError && (
          <p role="alert" className="mt-3 text-coral">
            {t.tasks.loadError}
          </p>
        )}
        {tasks.data && <YourTasks id={id} tasks={tasks.data.yours} />}
      </section>
      {tasks.data && (
        <section className="mt-10" aria-labelledby={agentsId}>
          <h2 id={agentsId} className="font-display text-lg font-semibold">
            {t.tasks.agents}
          </h2>
          {tasks.data.sessions.length === 0 ? (
            !scan.failed && <p className="text-muted">{t.tasks.noLists}</p>
          ) : (
            <>
              <p className="text-muted">{t.tasks.agentsHelp}</p>
              <ul className="mt-3 space-y-3">
                {tasks.data.sessions.map((session) => (
                  <li key={session.session_ref}>
                    <SessionTasks session={session} />
                  </li>
                ))}
              </ul>
            </>
          )}
        </section>
      )}
    </>
  );
}
