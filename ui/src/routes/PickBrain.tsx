import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useLocation } from "wouter";
import { KeyForm, OllamaForm } from "../components/AiForm";
import { OnboardingLayout } from "../components/OnboardingLayout";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { api } from "../lib/api";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

const BRAINS = ["none", "ollama", "key"] as const;

/** After step 4, if the person wants it: who writes Grace's answers (DESIGN §2). */
export function PickBrain() {
  const [, navigate] = useLocation();
  usePageTitle(t.brain.pageTitle);
  const [brain, setBrain] = useState<(typeof BRAINS)[number]>("none");
  const ais = useQuery({ queryKey: ["ais"], queryFn: api.ais });
  const home = () => navigate("/home");
  const none = useMutation({ mutationFn: () => api.pickAi(null), onSettled: home });
  return (
    <OnboardingLayout step={null} total={t.onboarding.steps}>
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.brain.title}</h1>
      <p className="mt-2 mb-6 max-w-2xl text-muted">{t.brain.subtitle}</p>
      <fieldset className="max-w-2xl space-y-3">
        <legend className="mb-3 font-medium">{t.brain.pick}</legend>
        {BRAINS.map((one) => (
          <label key={one} className="block">
            <Card className="flex items-start gap-3 px-4 py-3">
              <input
                type="radio"
                name="brain"
                className="mt-1 accent-teal-strong"
                checked={brain === one}
                onChange={() => setBrain(one)}
              />
              <span>
                <span className="font-medium">{t.brain.options[one].name}</span>
                <span className="block text-sm text-muted">{t.brain.options[one].help}</span>
              </span>
            </Card>
          </label>
        ))}
      </fieldset>
      <div className="mt-6 max-w-2xl">
        {brain === "none" && (
          <Button size="lg" onClick={() => none.mutate()} disabled={none.isPending}>
            {t.brain.done}
          </Button>
        )}
        {brain !== "none" && ais.isError && (
          <p role="alert" className="text-coral">
            {t.ais.loadError}
          </p>
        )}
        {brain === "ollama" && ais.data && <OllamaForm ais={ais.data} onDone={home} />}
        {brain === "key" && ais.data && <KeyForm presets={ais.data.presets} onDone={home} />}
      </div>
    </OnboardingLayout>
  );
}
