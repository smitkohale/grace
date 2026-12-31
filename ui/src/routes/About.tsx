import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, type LicensedPart } from "../lib/api";
import { usePageTitle } from "../lib/usePageTitle";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

const KINDS = ["fonts", "window", "engine", "inside"] as const;

/** A fold that makes what's inside only once it's opened: there are hundreds of texts. */
function Fold({ label, children }: { label: ReactNode; children: () => ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="cursor-pointer py-1 break-words text-teal-strong">{label}</summary>
      {open && children()}
    </details>
  );
}

function Part({ part, texts }: { part: LicensedPart; texts: string[] }) {
  return (
    <Fold label={`${part.name} ${part.version} · ${part.license}`}>
      {() => (
        <div className="space-y-3 pb-3 pl-4">
          {part.note && <p>{part.note}</p>}
          {part.source && (
            <p className="break-words">
              {t.about.source} {part.source}
            </p>
          )}
          {part.texts.map((text) => (
            <p key={text} className="font-mono text-xs break-words whitespace-pre-wrap text-muted">
              {texts[text]}
            </p>
          ))}
        </div>
      )}
    </Fold>
  );
}

/** Grace's version and license, and everyone whose work she's built with (DESIGN §3, About). */
export function About() {
  usePageTitle(t.about.pageTitle);
  const health = useQuery({ queryKey: ["health"], queryFn: api.health });
  const licenses = useQuery({ queryKey: ["licenses"], queryFn: api.licenses, staleTime: Infinity });

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <div className="flex flex-wrap items-center gap-6">
        <GraceMascot state="hello" size="card" />
        <div className="min-w-0 flex-1 basis-56">
          <h1 className="font-display text-3xl font-semibold tracking-tight">{t.about.title}</h1>
          {health.data && <p className="mt-1">{t.about.version(health.data.version)}</p>}
          <p className="mt-1 text-muted">{t.about.own}</p>
        </div>
      </div>
      <h2 className="mt-8 font-display text-xl font-semibold">{t.about.heading}</h2>
      <p className="mt-1 text-muted">{t.about.help}</p>
      {licenses.isPending && <Skeleton className="mt-4 h-20" />}
      {licenses.isError && (
        <div className="mt-4">
          <p role="alert" className="text-coral">
            {t.about.loadError}
          </p>
          <Button variant="secondary" className="mt-2" onClick={() => void licenses.refetch()}>
            {t.about.retry}
          </Button>
        </div>
      )}
      {licenses.data && (
        <Card className="mt-4 px-4 py-2">
          {KINDS.map((kind) => {
            const parts = licenses.data.packages.filter((part) => part.kind === kind);
            return (
              <Fold key={kind} label={t.about.group(t.about.kinds[kind], parts.length)}>
                {() => (
                  <ul className="pb-2 pl-4">
                    {parts.map((part) => (
                      <li key={`${part.name} ${part.version}`}>
                        <Part part={part} texts={licenses.data.texts} />
                      </li>
                    ))}
                  </ul>
                )}
              </Fold>
            );
          })}
        </Card>
      )}
    </div>
  );
}
