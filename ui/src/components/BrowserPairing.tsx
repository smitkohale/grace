import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import { errorMessage } from "../lib/api";
import { type ExtensionNow, outside, type PairedBrowser } from "../lib/outside";
import { clock, relativeTime } from "../lib/time";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

const words = t.outside.browser;
const LOOK_MS = 1_500;

/** Pairs a browser whose extension asks Grace for context, on Connections (spec §8.7). */
export function BrowserPairing() {
  const headingId = useId();
  const queryClient = useQueryClient();
  const extension = useQuery({
    queryKey: ["extension"],
    queryFn: outside.extension,
    refetchInterval: ({ state }) => (state.data?.code ? LOOK_MS : false),
  });
  const now = extension.data;
  /** The browsers there were when the code came up. Null without a code. */
  const [before, setBefore] = useState<number[] | null>(null);
  const [said, setSaid] = useState("");
  const showing = useRef(false);
  const pairButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);

  const change = async (ask: () => Promise<ExtensionNow>) => {
    // A look that began before this would show how it was.
    await queryClient.cancelQueries({ queryKey: ["extension"] });
    const next = await ask();
    queryClient.setQueryData(["extension"], next);
    return next;
  };
  const show = useMutation({
    mutationFn: () => change(outside.showCode),
    onMutate: () => setSaid(""),
    onSuccess: (next) => {
      setBefore(next.browsers.map((browser) => browser.id));
      showing.current = true;
    },
  });
  const hide = useMutation({
    mutationFn: () => change(outside.hideCode),
    onMutate: () => {
      setBefore(null);
      showing.current = false;
    },
  });
  const unpair = useMutation({
    mutationFn: (browser: PairedBrowser) => change(() => outside.unpair(browser.id)),
    onSuccess: (_, browser) => {
      setSaid(words.unpaired(browser.name));
      pairButton.current?.focus();
    },
  });

  // The code is gone: a browser used it, or its time was up.
  useEffect(() => {
    if (!now || now.code || before === null) return;
    const added = now.browsers.find((browser) => !before.includes(browser.id));
    setSaid(added ? words.paired(added.name) : words.expired);
    setBefore(null);
    showing.current = false;
  }, [now, before]);

  // A code nobody sees any more shouldn't work.
  useEffect(
    () => () => {
      if (showing.current) void outside.hideCode().catch(() => {});
    },
    [],
  );

  const failed = show.error ?? hide.error ?? unpair.error;
  const code = before !== null ? now?.code : null;

  // The button that was pressed is gone, so the keyboard goes on from the next one.
  const shown = Boolean(code);
  const wasShown = useRef(false);
  useEffect(() => {
    if (shown === wasShown.current) return;
    wasShown.current = shown;
    (shown ? cancelButton : pairButton).current?.focus();
  }, [shown]);

  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {words.heading}
      </h2>
      <p className="text-muted">{words.help}</p>
      {extension.isPending && <Skeleton className="mt-3 h-20" />}
      {extension.isError && !now && (
        <p role="alert" className="mt-2 text-coral">
          {words.loadError}
        </p>
      )}
      {now && (
        <>
          {now.trouble && !failed && (
            <p role="alert" className="mt-2 text-coral">
              {now.trouble}
            </p>
          )}
          {now.browsers.length === 0 && !code && <p className="mt-3">{words.none}</p>}
          <ul className="mt-3 grid gap-3 empty:hidden md:grid-cols-2">
            {now.browsers.map((browser) => (
              <li key={browser.id} className="min-w-0">
                <Card className="flex h-full flex-wrap items-center justify-between gap-3 px-4 py-3">
                  <div className="min-w-0">
                    <h3 className="font-medium break-words">{browser.name}</h3>
                    <p className="text-sm text-muted">
                      {words.since(relativeTime(browser.paired_at))}
                    </p>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => !unpair.isPending && unpair.mutate(browser)}
                    aria-label={words.unpairName(browser.name)}
                  >
                    {words.unpair}
                  </Button>
                </Card>
              </li>
            ))}
          </ul>
          {code ? (
            <Card className="mt-3 max-w-xl px-4 py-4">
              <ol className="list-decimal space-y-1 pl-5">
                {words.steps.map((step) => (
                  <li key={step}>{step}</li>
                ))}
              </ol>
              <p
                aria-hidden="true"
                className="my-3 font-mono text-3xl font-semibold tracking-widest select-all"
              >
                {`${code.digits.slice(0, 3)} ${code.digits.slice(3)}`}
              </p>
              <p className="text-muted">{words.until(clock(code.expires_at))}</p>
              <Button
                variant="secondary"
                ref={cancelButton}
                className="mt-3"
                onClick={() => hide.mutate()}
              >
                {words.cancel}
              </Button>
            </Card>
          ) : (
            <BusyButton
              ref={pairButton}
              className="mt-3"
              variant="secondary"
              busy={show.isPending}
              onClick={() => !show.isPending && show.mutate()}
            >
              {words.pair}
            </BusyButton>
          )}
          <p role="status" className={code ? "sr-only" : "mt-2"}>
            {code ? words.code(code.digits) : said}
          </p>
        </>
      )}
      {failed && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(failed, words.error)}
        </p>
      )}
    </section>
  );
}
