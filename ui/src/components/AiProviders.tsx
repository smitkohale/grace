import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { type Ais, api, errorMessage, type SetUpAi } from "../lib/api";
import { t } from "../strings/en";
import { KeyForm, OllamaForm } from "./AiForm";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/** Who writes Ask Grace's answers, on Connections (DESIGN §3). */
export function AiProviders() {
  const headingId = useId();
  const ais = useQuery({ queryKey: ["ais"], queryFn: api.ais });
  const [adding, setAdding] = useState<"ollama" | "key" | null>(null);
  const data = ais.data;
  const done = () => setAdding(null);
  // One can be set up once; it's changed from its own card.
  const other = !data?.set_up.some((ai) => ai.id === "other");
  const presets = data?.presets.filter((one) => !data.set_up.some((ai) => ai.id === one.id)) ?? [];
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.ais.heading}
      </h2>
      <p className="text-muted">{t.ais.help}</p>
      {ais.isPending && <Skeleton className="mt-3 h-20" />}
      {ais.isError && (
        <p role="alert" className="mt-2 text-coral">
          {t.ais.loadError}
        </p>
      )}
      {data && (
        <>
          {data.chosen === null && <p className="mt-3">{t.ais.none}</p>}
          <ul className="mt-3 grid gap-3 md:grid-cols-2">
            {data.set_up.map((ai) => (
              <li key={ai.id} className="min-w-0">
                <SetUp ai={ai} ais={data} />
              </li>
            ))}
          </ul>
          {adding === null ? (
            <div className="mt-3 flex flex-wrap gap-2">
              {!data.set_up.some((ai) => ai.id === "ollama") && (
                <Button variant="secondary" onClick={() => setAdding("ollama")}>
                  {t.ais.addOllama}
                </Button>
              )}
              {(other || presets.length > 0) && (
                <Button
                  variant="secondary"
                  className="h-auto min-h-9 py-1.5 whitespace-normal"
                  onClick={() => setAdding("key")}
                >
                  {t.ais.addKey}
                </Button>
              )}
            </div>
          ) : (
            <Card className="mt-3 max-w-xl px-4 py-4">
              {adding === "ollama" ? (
                <OllamaForm ais={data} onDone={done} />
              ) : (
                <KeyForm presets={presets} other={other} onDone={done} />
              )}
              <Button variant="link" className="mt-3 px-0" onClick={done}>
                {t.ais.notNow}
              </Button>
            </Card>
          )}
        </>
      )}
    </section>
  );
}

/** One that's set up: use it, change it or remove it. */
function SetUp({ ai, ais }: { ai: SetUpAi; ais: Ais }) {
  const queryClient = useQueryClient();
  const [now, setNow] = useState<"change" | "remove" | null>(null);
  const onSuccess = (next: Ais) => queryClient.setQueryData<Ais>(["ais"], next);
  const pick = useMutation({ mutationFn: (id: string | null) => api.pickAi(id), onSuccess });
  const remove = useMutation({ mutationFn: () => api.removeAi(ai.id), onSuccess });
  const chosen = ais.chosen === ai.id;
  const failed = pick.error ?? remove.error;
  const back = () => setNow(null);
  return (
    <Card className="h-full px-4 py-3">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="font-medium">{ai.name}</h3>
          <p className="font-mono text-xs break-all text-muted">{ai.model}</p>
        </div>
        {chosen && <p className="shrink-0 text-sm text-teal-strong">{t.ais.answering}</p>}
      </div>
      {now === null && (
        <div className="mt-3 flex flex-wrap gap-2">
          <BusyButton
            variant="secondary"
            size="sm"
            busy={pick.isPending}
            onClick={() => !pick.isPending && pick.mutate(chosen ? null : ai.id)}
          >
            {chosen ? t.ais.stopUsing : t.ais.use}
          </BusyButton>
          <Button
            variant="secondary"
            size="sm"
            aria-label={t.ais.changeName(ai.name)}
            onClick={() => setNow("change")}
          >
            {t.ais.change}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            aria-label={t.ais.removeName(ai.name)}
            onClick={() => setNow("remove")}
          >
            {t.ais.remove}
          </Button>
        </div>
      )}
      {now === "change" && (
        <div className="mt-3">
          {ai.kind === "ollama" ? (
            <OllamaForm ais={ais} onDone={back} />
          ) : (
            <KeyForm presets={ais.presets} saved={ai} onDone={back} />
          )}
          <Button variant="link" className="mt-3 px-0" onClick={back}>
            {t.ais.notNow}
          </Button>
        </div>
      )}
      {now === "remove" && (
        <div className="mt-3 space-y-2">
          <p>{ai.kind === "ollama" ? t.ais.removeOllama : t.ais.removeSure(ai.name)}</p>
          <div className="flex gap-2">
            <BusyButton
              variant="secondary"
              size="sm"
              busy={remove.isPending}
              onClick={() => !remove.isPending && remove.mutate()}
            >
              {t.ais.removeYes}
            </BusyButton>
            <Button variant="ghost" size="sm" onClick={back}>
              {t.ais.keep}
            </Button>
          </div>
        </div>
      )}
      {failed && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(failed, t.ais.error)}
        </p>
      )}
    </Card>
  );
}
