import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useLocation } from "wouter";
import { OnboardingLayout } from "../components/OnboardingLayout";
import { ToolCard } from "../components/ToolCard";
import { Button } from "../components/ui/button";
import { Skeleton } from "../components/ui/skeleton";
import { api, type ToolId, type ToolStatus } from "../lib/api";
import { usePageTitle } from "../lib/usePageTitle";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

/** Onboarding step 2: Grace looks for AI tools, read-only (DESIGN §2). */
export function FindTools() {
  const [, navigate] = useLocation();
  const queryClient = useQueryClient();
  const doctor = useQuery({ queryKey: ["doctor"], queryFn: api.doctor });
  const config = useQuery({ queryKey: ["config"], queryFn: api.config });
  const [choices, setChoices] = useState<Partial<Record<ToolId, boolean>>>({});
  const enabled = ({ tool }: ToolStatus) =>
    choices[tool] ?? config.data?.tools[tool]?.enabled ?? true;
  usePageTitle(t.tools.pageTitle);

  const finish = useMutation({
    mutationFn: async () => {
      // One that isn't here yet is asked about once it is. Claude Code is read
      // either way: that's what Grace does until she's told otherwise.
      const readable = (doctor.data?.tools ?? []).filter(
        (status) => status.readable_now && (status.found || status.tool === "claude_code"),
      );
      const tools = Object.fromEntries(
        readable.map((status) => [status.tool, { enabled: enabled(status) }]),
      );
      // Setup finishes at step 4 (or Skip); this saves the tool choice.
      await api.saveConfig({ tools });
      if (readable.some(enabled)) await api.startScan();
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["config"] });
      await queryClient.invalidateQueries({ queryKey: ["tools"] });
    },
  });
  // Given to `mutate`, this only runs while this page is still open: someone
  // who pressed Skip setup in the meantime stays on Home.
  const next = () => finish.mutate(undefined, { onSuccess: () => navigate("/welcome/rules") });

  return (
    <OnboardingLayout step={2} total={t.onboarding.steps}>
      <div className="flex flex-wrap items-center gap-6">
        <GraceMascot
          state={doctor.isPending ? "thinking" : "idle"}
          size="card"
          className="shrink-0"
        />
        <div className="min-w-0 flex-1 basis-56">
          <h1 className="font-display text-3xl font-semibold tracking-tight">{t.tools.title}</h1>
          <p className="mt-2 text-muted">{t.tools.subtitle}</p>
        </div>
      </div>

      <section className="mt-8" aria-busy={doctor.isPending}>
        {/* One live region for the whole search, so the result is announced too. */}
        <p className="mb-3 text-muted" role="status">
          {doctor.isPending
            ? t.tools.looking
            : doctor.data
              ? t.tools.foundCount(
                  doctor.data.tools.filter((tool) => tool.found).length,
                  doctor.data.tools.length,
                )
              : ""}
        </p>
        {doctor.isPending && (
          <div className="grid gap-4 md:grid-cols-2">
            {[0, 1, 2, 3].map((i) => (
              <Skeleton key={i} className="h-32" />
            ))}
          </div>
        )}
        {doctor.isError && (
          <div role="alert" className="flex items-center gap-4">
            <p>{t.tools.error}</p>
            <Button variant="secondary" onClick={() => doctor.refetch()}>
              {t.tools.retry}
            </Button>
          </div>
        )}
        {doctor.data && (
          <div className="grid gap-4 md:grid-cols-2">
            {doctor.data.tools.map((tool) => (
              <ToolCard
                key={tool.tool}
                status={tool}
                enabled={enabled(tool)}
                onToggle={(on) => setChoices((before) => ({ ...before, [tool.tool]: on }))}
              />
            ))}
          </div>
        )}
      </section>

      <footer className="mt-8 flex items-center gap-3">
        <Button size="lg" onClick={next} disabled={!doctor.data || finish.isPending}>
          {t.tools.continue}
        </Button>
        <Button variant="ghost" size="lg" onClick={() => navigate("/welcome")}>
          {t.onboarding.back}
        </Button>
        {finish.isError && (
          <p role="alert" className="text-coral">
            {t.tools.saveError}
          </p>
        )}
      </footer>
    </OnboardingLayout>
  );
}
