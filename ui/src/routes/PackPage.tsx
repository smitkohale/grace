import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, Copy, TriangleAlert } from "lucide-react";
import { useId, useState } from "react";
import { Link } from "wouter";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, errorMessage } from "../lib/api";
import { copyText, pasteKeys } from "../lib/copy";
import { outside, type Pack, type PackTarget } from "../lib/outside";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

const words = t.outside.pack;
const TARGETS: PackTarget[] = ["chatgpt", "claude", "gemini", "generic"];
/** More than any project's rules and notes come to. */
const EVERYTHING = 50_000;

/**
 * The text that takes a project along to a web chat (spec §8.7): all of it,
 * and what didn't fit, before it's copied.
 */
export function PackPage({ id }: { id: number }) {
  const radios = useId();
  const [to, setTo] = useState<PackTarget>("chatgpt");
  const [all, setAll] = useState(false);
  const [copied, setCopied] = useState<boolean | null>(null);
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const name = projects.data?.find((project) => project.id === id)?.name;
  const pack = useQuery({
    queryKey: ["pack", id, to, all],
    queryFn: () => outside.pack(id, to, all ? EVERYTHING : undefined),
    // It names the rules as they are now.
    staleTime: 0,
    gcTime: 0,
  });
  const site = t.outside.site[to];
  usePageTitle(name && words.pageTitle(site, name));

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={`/projects/${id}/overview`}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4 shrink-0" aria-hidden="true" />
        {name ?? t.projects.title}
      </Link>
      <h1 className="mt-4 font-display text-3xl font-semibold tracking-tight">
        {words.title(site)}
      </h1>
      <p className="mt-1 max-w-prose text-muted">{words.help}</p>
      <fieldset className="mt-5">
        <legend className="font-medium">{words.where}</legend>
        <div className="mt-2 flex flex-wrap gap-x-5 gap-y-2">
          {TARGETS.map((target) => (
            <label key={target} className="inline-flex items-center gap-2">
              <input
                type="radio"
                name={radios}
                checked={target === to}
                onChange={() => {
                  setTo(target);
                  setCopied(null);
                }}
                className="size-4 accent-teal-strong"
              />
              {target === "generic" ? words.other : t.outside.site[target]}
            </label>
          ))}
        </div>
      </fieldset>
      {pack.isPending && <Skeleton className="mt-6 h-64" />}
      {pack.isError && (
        <div className="mt-6">
          <p role="alert" className="text-coral">
            {errorMessage(pack.error, words.loadError)}
          </p>
          <Button variant="secondary" className="mt-3" onClick={() => void pack.refetch()}>
            {words.retry}
          </Button>
        </div>
      )}
      {pack.data && (
        <>
          <div className="mt-6 flex flex-wrap items-center gap-x-4 gap-y-2">
            <Button
              onClick={() => pack.data && void copyText(pack.data.text).then(setCopied)}
              className="shrink-0"
            >
              <Copy aria-hidden="true" />
              {words.copy(site)}
            </Button>
            <p className="text-muted">{size(pack.data)}</p>
          </div>
          <p role="status" className="mt-3 empty:hidden">
            {copied ? words.copied(site, pasteKeys()) : null}
          </p>
          {copied === false && (
            <p role="alert" className="mt-3 text-coral">
              {words.copyFailed}
            </p>
          )}
          {all ? (
            <Button variant="link" className="mt-2 px-0" onClick={() => setAll(false)}>
              {words.usual}
            </Button>
          ) : (
            <LeftOut pack={pack.data} site={site} includeAll={() => setAll(true)} />
          )}
          <TheText text={pack.data.text} />
          <p className="mt-3">
            <Link href="/connections" className="text-teal-strong underline">
              {words.about}
            </Link>
          </p>
        </>
      )}
    </div>
  );
}

const nothing = ({ left_out }: Pack) => Object.values(left_out).every((list) => list.length === 0);

function size(pack: Pack): string {
  const tokens = t.outside.number(pack.tokens);
  return nothing(pack) ? words.fits(tokens) : words.size(tokens, t.outside.number(pack.budget));
}

function TheText({ text }: { text: string }) {
  const headingId = useId();
  return (
    <section className="mt-6" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {words.text}
      </h2>
      <pre
        // Scrolls, so the keyboard has to reach it.
        // biome-ignore lint/a11y/noNoninteractiveTabindex: see above
        tabIndex={0}
        className="mt-2 max-h-[32rem] overflow-auto rounded-control border border-line bg-surface p-4 font-mono text-xs whitespace-pre-wrap break-words"
      >
        {text}
      </pre>
    </section>
  );
}

/** What didn't fit. The rules are the ones to look at: the chat won't have them. */
function LeftOut({ pack, site, includeAll }: { pack: Pack; site: string; includeAll: () => void }) {
  const headingId = useId();
  if (nothing(pack)) return null;
  const { rules, decisions, profile, left_off } = pack.left_out;
  const lines = (list: string[]) => list.map((text) => ({ id: "", text }));
  const groups = [
    { name: words.rules, entries: rules },
    { name: words.decisions, entries: decisions },
    { name: words.leftOff, entries: lines(left_off) },
    { name: words.profile, entries: lines(profile) },
  ].filter((group) => group.entries.length > 0);
  return (
    <section className="mt-4" aria-labelledby={headingId}>
      <Card className="px-4 py-3">
        <h2 id={headingId} className="flex items-center gap-2 font-medium">
          <TriangleAlert className="size-4 shrink-0 text-amber-strong" aria-hidden="true" />
          {words.leftOut}
        </h2>
        {rules.length > 0 && <p className="mt-1 text-muted">{words.leftOutHelp(site)}</p>}
        {groups.map((group) => (
          <div key={group.name} className="mt-2">
            <h3 className="text-sm text-muted">{group.name}</h3>
            <ul className="mt-1 space-y-1">
              {group.entries.map((entry) => (
                <li key={`${entry.id} ${entry.text}`} className="break-words">
                  {entry.id && (
                    <span className="mr-2 font-mono text-xs text-muted">{entry.id}</span>
                  )}
                  <span>{entry.text}</span>
                </li>
              ))}
            </ul>
          </div>
        ))}
        <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
          <Button variant="secondary" onClick={includeAll}>
            {words.all}
          </Button>
          <span className="text-sm text-muted">{words.allHelp}</span>
        </div>
      </Card>
    </section>
  );
}
