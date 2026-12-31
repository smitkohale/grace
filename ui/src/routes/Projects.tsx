import { useQuery } from "@tanstack/react-query";
import { Link } from "wouter";
import { ScanProblem } from "../components/ScanProblem";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api } from "../lib/api";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders } from "../lib/useReaders";
import { useScan } from "../lib/useScan";
import { t } from "../strings/en";

/** Every project Grace has seen sessions for, most recently active first. */
export function Projects() {
  usePageTitle(t.projects.pageTitle);
  const scan = useScan();
  const { names } = useReaders();
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  // After a failed scan, no projects doesn't mean there are none.
  const unsure = scan.failed && projects.data?.length === 0;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.projects.title}</h1>
      <p className="text-muted" role="status">
        {projects.data && !unsure ? t.projects.count(projects.data.length) : ""}
      </p>
      <ScanProblem scan={scan} />
      <section className="mt-6" aria-label={t.projects.title}>
        {projects.isPending && <Skeleton className="h-24" />}
        {projects.data && projects.data.length === 0 && !unsure && (
          <p className="text-muted">{t.projects.empty(names)}</p>
        )}
        {projects.data && projects.data.length > 0 && (
          <ul className="grid gap-3 md:grid-cols-2">
            {projects.data.map((project) => (
              <li key={project.id}>
                <Card className="h-full p-0 hover:bg-paper">
                  <Link href={`/projects/${project.id}`} className="block h-full p-4">
                    <span className="block font-medium">{project.name}</span>
                    <span className="block font-mono text-xs break-all text-muted">
                      {project.path}
                    </span>
                    <span className="mt-1 block text-muted">
                      {project.exists
                        ? t.rules.projectMeta(project.sessions, project.rules)
                        : t.rules.missingFolder}
                      {project.last_active_at && ` · ${relativeTime(project.last_active_at)}`}
                    </span>
                  </Link>
                </Card>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
