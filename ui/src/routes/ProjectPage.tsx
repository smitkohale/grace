import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, TriangleAlert } from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import { Link } from "wouter";
import { ContinueButton } from "../components/ContinueButton";
import { HookHelp } from "../components/HookHelp";
import { MemoryFindings } from "../components/MemoryFindings";
import { NotInAntigravity } from "../components/NotInAntigravity";
import { PackLink } from "../components/PackLink";
import { QuickCheckOffer } from "../components/QuickCheckOffer";
import { RuleAdvanced } from "../components/RuleAdvanced";
import { RulesPicker } from "../components/RulesPicker";
import { StatusCube } from "../components/StatusCube";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { Switch } from "../components/ui/switch";
import { api, type Check, errorMessage, type Rule, type SessionCheck } from "../lib/api";
import { cn } from "../lib/cn";
import { notRunBy, useHooks } from "../lib/useHooks";
import { usePageTitle } from "../lib/usePageTitle";
import { useNoOther, useReaders } from "../lib/useReaders";
import { t } from "../strings/en";
import { ProjectOverview } from "./ProjectOverview";
import { ProjectTasks } from "./ProjectTasks";
import { SafeStop } from "./SafeStop";

/** An AI's last session here, and its last context change that could be checked. */
interface Checked {
  session: SessionCheck["session"];
  check?: Check;
  /** The line that shows it: the first request after the change, or Codex's first answer. */
  evidence?: string;
}

function latestChecked({ session, manifest }: SessionCheck): Checked {
  for (const check of [...manifest.checks].reverse()) {
    if (check.request_line === null) continue;
    const { kind, line_no, request_line } = check;
    const change = t.detail.boundary[kind];
    const evidence = t.project.evidenceLine(change, line_no, session.tool, request_line);
    return { session, check, evidence };
  }
  return { session };
}

export type ProjectTab = "overview" | "rules" | "tasks" | "safe-stop";
const TABS: ProjectTab[] = ["overview", "rules", "tasks", "safe-stop"];

/** Rules keeps the project's own address: the rest of the app links to it. */
function tabHref(id: number, tab: ProjectTab): string {
  return tab === "rules" ? `/projects/${id}` : `/projects/${id}/${tab}`;
}

/** A project (DESIGN §3): its last 7 days, its rules and its tasks. */
export function ProjectPage({ id, tab = "rules" }: { id: number; tab?: ProjectTab }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const project = projects.data?.find((p) => p.id === id);
  const noOther = useNoOther(project?.last_tool ?? null);
  usePageTitle(project ? t.project.pageTitle(project.name, t.project.tab[tab]) : undefined);

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href="/projects"
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4" aria-hidden="true" />
        {t.projects.title}
      </Link>
      <header className="mt-4 flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
        <div className="min-w-0">
          <h1 className="font-display text-3xl font-semibold tracking-tight break-words">
            {project?.name ?? " "}
          </h1>
          {project && <p className="mt-1 font-mono text-xs break-all text-muted">{project.path}</p>}
        </div>
        {project?.exists && (
          <div className="space-y-2">
            <ContinueButton project={id} name={project.name} last={project.last_tool} />
            {noOther.length > 0 && (
              <p className="max-w-sm text-muted">{t.handoff.noOther(noOther)}</p>
            )}
            <PackLink project={id} name={project.name} />
          </div>
        )}
      </header>
      <nav aria-label={t.project.tabs} className="mt-6 border-b border-line">
        <ul className="flex flex-wrap gap-x-1">
          {TABS.map((name) => (
            <li key={name}>
              <Link
                href={tabHref(id, name)}
                aria-current={name === tab ? "page" : undefined}
                className={cn(
                  "-mb-px inline-block border-b-2 px-3 py-2",
                  name === tab
                    ? "border-teal-strong font-medium text-ink"
                    : "border-transparent text-muted hover:text-ink",
                )}
              >
                {t.project.tab[name]}
              </Link>
            </li>
          ))}
        </ul>
      </nav>
      {tab === "overview" && <ProjectOverview id={id} />}
      {tab === "rules" && <ProjectRules id={id} />}
      {tab === "tasks" && <ProjectTasks id={id} />}
      {tab === "safe-stop" && <SafeStop id={id} />}
    </div>
  );
}

/** The Rules tab: one status cube per AI for every rule. */
function ProjectRules({ id }: { id: number }) {
  const queryClient = useQueryClient();
  const decisionsId = useId();
  const rules = useQuery({
    queryKey: ["project", id, "rules"],
    queryFn: () => api.projectRules(id),
  });
  const hasRules = rules.data?.has_rules ?? false;
  const manifest = useQuery({
    queryKey: ["project", id, "manifest"],
    queryFn: () => api.projectManifest(id),
    enabled: hasRules,
  });
  const preview = useQuery({
    queryKey: ["project", id, "connect"],
    queryFn: () => api.connectPreview(id),
    enabled: hasRules,
  });
  const { names } = useReaders();
  const helpId = useId();
  const hooks = useHooks(hasRules ? id : null);
  const notIn = notRunBy(hooks.data?.blocks);
  const blocked = rules.data?.rules.find((rule) => rule.check?.block);
  const refresh = () => queryClient.invalidateQueries({ queryKey: ["project", id] });
  const latest = (manifest.data ?? []).map(latestChecked);
  const checked = latest.filter((one) => one.check);

  return (
    <section className="mt-8" aria-labelledby="rules-heading">
      <h2 id="rules-heading" className="font-display text-lg font-semibold">
        {t.project.rulesHeading}
      </h2>
      {rules.isPending && <Skeleton className="mt-3 h-32" />}
      {rules.isError && (
        <p role="alert" className="mt-3 text-coral">
          {errorMessage(rules.error, t.project.loadError)}
        </p>
      )}
      {rules.data && !rules.data.has_rules && (
        <div className="mt-3">
          <p className="mb-4">{t.project.noRules}</p>
          <RulesPicker
            projectId={id}
            suggested={rules.data.suggested}
            onSaved={() => void refresh()}
          />
        </div>
      )}
      {rules.data?.has_rules && (
        <>
          <p className="text-muted">{t.project.rulesHelp}</p>
          <p className="text-muted">{t.project.reachedHelp}</p>
          <QuickCheckOffer projectId={id} />
          <MemoryFindings projectId={id} />
          <NotInAntigravity about="rules" />
          {manifest.data?.map(
            ({ session, manifest: { shadowing } }) =>
              shadowing && (
                <Card key={session.tool} className="mt-4 flex items-start gap-3 px-4 py-3">
                  <TriangleAlert
                    className="mt-0.5 size-4 shrink-0 text-amber-strong"
                    aria-hidden="true"
                  />
                  <p>{shadowing}</p>
                </Card>
              ),
          )}
          {preview.data && (
            <p className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-1">
              {preview.data.changes.length > 0 ? (
                <>
                  <span>
                    {preview.data.changes.some((change) => change.file === "AGENTS.md")
                      ? t.project.agentsOutdated
                      : t.project.claudeImportMissing}
                  </span>
                  <Link href={`/projects/${id}/connect`} className="text-teal-strong underline">
                    {t.project.review}
                  </Link>
                </>
              ) : (
                <span className="text-muted">{t.project.agentsUpToDate}</span>
              )}
            </p>
          )}
          <div className="mt-4 text-muted">
            {checked.map(({ session, evidence }) => (
              <p key={session.tool}>
                <Link href={`/sessions/${session.id}`} className="text-teal-strong underline">
                  {t.project.checkedIn(
                    session.title ?? t.sessions.untitled,
                    latest.length > 1 ? t.toolNames[session.tool] : null,
                  )}
                </Link>
                {`. ${evidence}`}
              </p>
            ))}
            {manifest.data && checked.length === 0 && <p>{t.project.notChecked(names)}</p>}
          </div>
          {blocked && (
            <HookHelp
              id={helpId}
              projectId={id}
              use="blocks"
              repair={{
                preview: () => api.blockPreview(id, blocked.id, true),
                apply: (files) => api.setBlock(id, blocked.id, true, files),
              }}
            />
          )}
          <p className="mt-4 text-muted">{t.rules.pinHelp}</p>
          <ul className="mt-3 space-y-2">
            {rules.data.rules.map((rule) => (
              <RuleRow
                key={rule.id}
                projectId={id}
                rule={rule}
                latest={latest}
                notIn={notIn}
                onShowWhatsLeft={() => document.getElementById(helpId)?.focus()}
                onChanged={refresh}
              />
            ))}
          </ul>
          <AddRule projectId={id} onAdded={refresh} />
          {rules.data.decisions.length > 0 && (
            <section className="mt-8" aria-labelledby={decisionsId}>
              <h3 id={decisionsId} className="font-display text-base font-semibold">
                {t.decisions.heading}
              </h3>
              <p className="text-muted">{t.decisions.help}</p>
              <ul className="mt-2 space-y-2">
                {rules.data.decisions.map((decision) => (
                  <li key={decision.id}>
                    <Card className="px-4 py-3">
                      <p className="break-words">
                        <span className="mr-2 font-mono text-xs text-muted">{decision.id}</span>
                        {decision.text}
                      </p>
                    </Card>
                  </li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}
    </section>
  );
}

function RuleRow({
  projectId,
  rule,
  latest,
  notIn,
  onShowWhatsLeft,
  onChanged,
}: {
  projectId: number;
  rule: Rule;
  latest: Checked[];
  /** The AIs that don't run the project's blocks yet, by name. */
  notIn: string[];
  onShowWhatsLeft: () => void;
  onChanged: () => void;
}) {
  const editId = useId();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(rule.text);
  const cubes = latest.map(({ session, check, evidence }) => {
    const delivery = check?.deliveries.find((one) => one.rule_id === rule.id);
    return {
      name: t.toolNames[session.tool],
      status: delivery?.status ?? ("not_checked" as const),
      evidence: delivery && evidence,
      missing: delivery?.status === "not_on_record" ? check?.missing : null,
    };
  });
  const several = cubes.length > 1;
  const shown = cubes.filter((cube) => cube.evidence);
  const blocked = rule.blocked_this_week ?? 0;
  const update = useMutation({
    mutationFn: (edit: { text?: string; pinned?: boolean }) =>
      api.updateRule(projectId, rule.id, edit),
    onSuccess: () => {
      setEditing(false);
      onChanged();
    },
  });
  const save = (event: FormEvent) => {
    event.preventDefault();
    update.mutate({ text: draft });
  };

  return (
    <li aria-label={`${rule.id}: ${rule.text}`}>
      <Card className="px-4 py-3">
        <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
          {several ? (
            <ul className="shrink-0 space-y-1">
              {cubes.map((cube) => (
                <li key={cube.name} className="flex items-center">
                  <StatusCube status={cube.status} tool={cube.name} className="w-32" />
                  <span aria-hidden="true" className="w-24 text-sm text-muted">
                    {cube.name}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <StatusCube
              status={cubes[0]?.status ?? "not_checked"}
              tool={cubes[0]?.name}
              className="w-32 shrink-0"
            />
          )}
          <div className="min-w-0 flex-1 basis-56">
            {editing ? (
              <form onSubmit={save} className="flex flex-wrap gap-2">
                <label htmlFor={editId} className="sr-only">
                  {t.rules.editLabel(rule.id)}
                </label>
                <input
                  id={editId}
                  value={draft}
                  onChange={(event) => setDraft(event.target.value)}
                  className="h-9 min-w-0 grow basis-64 rounded-control border border-muted bg-surface px-3 text-ink"
                />
                <Button type="submit" variant="secondary" disabled={update.isPending}>
                  {t.rules.saveEdit}
                </Button>
                <Button type="button" variant="ghost" onClick={() => setEditing(false)}>
                  {t.rules.cancel}
                </Button>
              </form>
            ) : (
              <p className="break-words">
                <span className="mr-2 font-mono text-xs text-muted">{rule.id}</span>
                {rule.text}
              </p>
            )}
          </div>
          <span className="flex items-center gap-2 text-muted">
            <Switch
              checked={rule.pinned}
              onCheckedChange={(pinned) => update.mutate({ pinned })}
              disabled={update.isPending}
              aria-label={t.rules.pin(rule.id)}
            />
            <span aria-hidden="true">{t.rules.pinShort}</span>
          </span>
          {!editing && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => setEditing(true)}
              aria-label={t.rules.editLabel(rule.id)}
            >
              {t.rules.edit}
            </Button>
          )}
        </div>
        {(blocked > 0 || typeof rule.open_incident === "number") && (
          <p className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1">
            {blocked > 0 && <span className="text-muted">{t.advanced.blocked(blocked)}</span>}
            {typeof rule.open_incident === "number" && (
              <Link href={`/problems/${rule.open_incident}`} className="text-teal-strong underline">
                {t.advanced.openIncident(rule.id)}
              </Link>
            )}
          </p>
        )}
        <RuleAdvanced
          projectId={projectId}
          rule={rule}
          notIn={notIn}
          onShowWhatsLeft={onShowWhatsLeft}
          onChanged={onChanged}
        />
        {shown.length > 0 && (
          <details className="mt-2">
            <summary className="cursor-pointer text-teal-strong">{t.project.evidence}</summary>
            {shown.map((cube) => (
              <div key={cube.name} className="mt-1 text-muted">
                <p className="font-mono text-xs">
                  {several && `${cube.name}: `}
                  {cube.evidence}
                </p>
                {cube.missing && <p>{cube.missing}</p>}
              </div>
            ))}
          </details>
        )}
        {update.isError && (
          <p role="alert" className="mt-2 text-coral">
            {errorMessage(update.error, t.rules.saveError)}
          </p>
        )}
      </Card>
    </li>
  );
}

function AddRule({ projectId, onAdded }: { projectId: number; onAdded: () => void }) {
  const inputId = useId();
  const [draft, setDraft] = useState("");
  const add = useMutation({
    mutationFn: () => api.addRule(projectId, { text: draft, pinned: false }),
    onSuccess: () => {
      setDraft("");
      onAdded();
    },
  });
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (draft.trim()) add.mutate();
      }}
      className="mt-4 flex flex-wrap items-end gap-2"
    >
      <div className="min-w-0 grow basis-64">
        <label htmlFor={inputId} className="mb-1 block text-sm font-medium">
          {t.rules.addLabel}
        </label>
        <input
          id={inputId}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          placeholder={t.rules.addPlaceholder}
          className="h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink placeholder:text-muted"
        />
      </div>
      <Button type="submit" variant="secondary" disabled={add.isPending}>
        {t.rules.add}
      </Button>
      {add.isError && (
        <p role="alert" className="basis-full text-coral">
          {errorMessage(add.error, t.rules.saveError)}
        </p>
      )}
    </form>
  );
}
