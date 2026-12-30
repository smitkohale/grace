import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useState } from "react";
import { useLocation } from "wouter";
import { OnboardingLayout } from "../components/OnboardingLayout";
import { RulesPicker } from "../components/RulesPicker";
import { ScanProblem } from "../components/ScanProblem";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api } from "../lib/api";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders } from "../lib/useReaders";
import { useScan } from "../lib/useScan";
import { t } from "../strings/en";

/** Setup step 3: pick a project, then the rules that matter (DESIGN §2). */
export function YourRules() {
  const [, navigate] = useLocation();
  const queryClient = useQueryClient();
  const groupName = useId();
  usePageTitle(t.rules.pageTitle);
  const scan = useScan();
  const { names } = useReaders();
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const usable = (projects.data ?? []).filter((project) => project.exists);
  const [chosen, setChosen] = useState<number | null>(null);
  const selected = chosen ?? usable[0]?.id ?? null;
  useEffect(() => {
    if (chosen !== null && !usable.some((project) => project.id === chosen)) setChosen(null);
  }, [chosen, usable]);
  const rules = useQuery({
    queryKey: ["project", selected, "rules"],
    queryFn: () => api.projectRules(selected as number),
    enabled: selected !== null,
  });
  const next = () => navigate(`/welcome/connect/${selected}`);

  return (
    <OnboardingLayout step={3} total={t.onboarding.steps}>
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.rules.title}</h1>
      <p className="mt-2 text-muted">{t.rules.subtitle}</p>
      <ScanProblem scan={scan} />

      <section className="mt-8" aria-busy={projects.isPending}>
        {projects.isPending && <Skeleton className="h-24" />}
        {projects.data && projects.data.length === 0 && !scan.failed && (
          <p role="status" className="text-muted">
            {scan.scanning ? t.sessions.reading : t.rules.noProjects(names)}
          </p>
        )}
        {projects.data && projects.data.length > 0 && (
          <fieldset>
            <legend className="sr-only">{t.rules.title}</legend>
            <div className="grid gap-3 md:grid-cols-2">
              {projects.data.map((project) => (
                <Card key={project.id} className="p-0">
                  <label className="flex cursor-pointer items-start gap-3 p-4 has-[:disabled]:cursor-not-allowed">
                    <input
                      type="radio"
                      name={groupName}
                      value={project.id}
                      checked={selected === project.id}
                      disabled={!project.exists}
                      onChange={() => setChosen(project.id)}
                      className="mt-1 size-4 shrink-0 accent-teal-strong"
                    />
                    <span className="min-w-0">
                      <span className="block font-medium">{project.name}</span>
                      <span className="block font-mono text-xs break-all text-muted">
                        {project.path}
                      </span>
                      <span className="block text-muted">
                        {project.exists
                          ? t.rules.projectMeta(project.sessions, project.rules)
                          : t.rules.missingFolder}
                      </span>
                    </span>
                  </label>
                </Card>
              ))}
            </div>
          </fieldset>
        )}
      </section>

      {selected !== null && rules.data && (
        <section className="mt-8">
          {rules.data.has_rules ? (
            <div className="flex flex-wrap items-center gap-4">
              <p>{t.rules.alreadySet(rules.data.rules.length)}</p>
              <Button size="lg" onClick={next}>
                {t.rules.continue}
              </Button>
            </div>
          ) : (
            <RulesPicker
              key={selected}
              projectId={selected}
              suggested={rules.data.suggested}
              onSaved={async () => {
                await queryClient.invalidateQueries({ queryKey: ["projects"] });
                await queryClient.invalidateQueries({ queryKey: ["project", selected] });
                next();
              }}
            />
          )}
        </section>
      )}

      <footer className="mt-8">
        <Button variant="ghost" size="lg" onClick={() => navigate("/welcome/tools")}>
          {t.onboarding.back}
        </Button>
      </footer>
    </OnboardingLayout>
  );
}
