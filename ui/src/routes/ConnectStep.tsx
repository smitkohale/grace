import { useQueryClient } from "@tanstack/react-query";
import { useLocation } from "wouter";
import { ConnectPanel } from "../components/ConnectPanel";
import { OnboardingLayout } from "../components/OnboardingLayout";
import { api } from "../lib/api";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

/** Setup step 4: give Claude Code the rules, after showing exactly what changes (DESIGN §2). */
export function ConnectStep({ projectId }: { projectId: number }) {
  const [, navigate] = useLocation();
  const queryClient = useQueryClient();
  usePageTitle(t.connect.pageTitle);
  const finish = async () => {
    await api.saveConfig({ onboarding_done: true });
    await queryClient.invalidateQueries({ queryKey: ["config"] });
    navigate(`/projects/${projectId}`);
  };
  return (
    <OnboardingLayout step={4} total={t.onboarding.steps}>
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.connect.title}</h1>
      <p className="mt-2 mb-8 text-muted">{t.connect.subtitle}</p>
      <ConnectPanel projectId={projectId} onDone={() => void finish()} />
    </OnboardingLayout>
  );
}

/** The same changes from a project page, when rules changed later. */
export function ProjectConnect({ projectId }: { projectId: number }) {
  const [, navigate] = useLocation();
  usePageTitle(t.connect.pageTitle);
  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.connect.title}</h1>
      <p className="mt-2 mb-8 text-muted">{t.connect.subtitle}</p>
      <ConnectPanel projectId={projectId} onDone={() => navigate(`/projects/${projectId}`)} />
    </div>
  );
}
