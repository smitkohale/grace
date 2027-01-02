import { useQuery } from "@tanstack/react-query";
import { Link } from "wouter";
import { ScanProblem } from "../components/ScanProblem";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { VerdictChip } from "../components/VerdictChip";
import { api } from "../lib/api";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { useScan } from "../lib/useScan";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

/** Every time an AI broke one of the rules, newest first (DESIGN §3). */
export function Problems() {
  usePageTitle(t.problems.pageTitle);
  const scan = useScan();
  const incidents = useQuery({ queryKey: ["incidents"], queryFn: () => api.incidents() });
  // After a failed scan, no problems doesn't mean there are none.
  const unsure = scan.failed && incidents.data?.length === 0;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.problems.title}</h1>
      <p className="text-muted" role="status">
        {incidents.data && !unsure ? t.problems.count(incidents.data.length) : ""}
      </p>
      <ScanProblem scan={scan} />
      <section className="mt-6" aria-label={t.problems.title}>
        {incidents.isPending && <Skeleton className="h-24" />}
        {incidents.isError && (
          <p role="alert" className="text-coral">
            {t.problems.loadError}
          </p>
        )}
        {incidents.data && incidents.data.length === 0 && !unsure && (
          <Card className="flex flex-col items-center gap-4 px-6 py-12 text-center">
            <GraceMascot state="idle" size="card" />
            <p className="max-w-md text-base">{t.problems.empty}</p>
          </Card>
        )}
        {incidents.data && incidents.data.length > 0 && (
          <ul className="space-y-2">
            {incidents.data.map((row) => {
              const when = relativeTime(row.opened_at);
              const fixed = row.state === "fixed";
              const verdict = t.verdict(row.verdict, t.toolNames[row.tool]);
              return (
                <li key={row.id}>
                  <Card className="p-0 hover:bg-paper">
                    <Link
                      href={`/problems/${row.id}`}
                      aria-label={t.problems.rowLabel({
                        rule: row.rule_id,
                        text: row.rule_text,
                        project: row.project_name,
                        verdict,
                        fixed,
                        when,
                      })}
                      className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3"
                    >
                      <span className="min-w-0 flex-1 basis-64">
                        <span className="block font-medium break-words">
                          <span className="mr-2 font-mono text-xs text-muted">{row.rule_id}</span>
                          {row.rule_text}
                        </span>
                        <span className="block text-muted">
                          {row.project_name} · {when}
                          {row.breaks > 1 && (
                            <>
                              {" · "}
                              <span>{t.problems.broke(row.breaks)}</span>
                            </>
                          )}
                        </span>
                      </span>
                      <span className="flex flex-wrap items-center gap-2">
                        <VerdictChip label={verdict} />
                        {fixed && (
                          <span className="rounded-full border border-teal-strong px-2.5 py-0.5 text-sm text-teal-strong">
                            {t.problems.fixed}
                          </span>
                        )}
                      </span>
                    </Link>
                  </Card>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </div>
  );
}
