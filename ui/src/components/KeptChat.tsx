import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CircleCheck, CircleHelp, TriangleAlert } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { useLocation } from "wouter";
import { errorMessage, type ToolId } from "../lib/api";
import { type OllamaRequest, outside } from "../lib/outside";
import { dateTime } from "../lib/time";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

const words = t.outside.chat;
/** The chats Grace keeps herself, as no other program keeps them for her to read. */
const KEPT: ToolId[] = ["ollama", "chatgpt", "claude", "gemini"];

/** On the page of a chat that Grace keeps: what the model got of it, and Delete. */
export function KeptChat({ session }: { session: { id: number; tool: ToolId } }) {
  if (!KEPT.includes(session.tool)) return null;
  return (
    <>
      <Delete id={session.id} tool={session.tool} />
      {session.tool === "ollama" && <Requests id={session.id} />}
    </>
  );
}

function Delete({ id, tool }: { id: number; tool: ToolId }) {
  const titleId = useId();
  const [, go] = useLocation();
  const queryClient = useQueryClient();
  const [asks, setAsks] = useState(false);
  const remove = useMutation({
    mutationFn: () => outside.deleteChat(id),
    onSuccess: () => {
      go("/sessions");
      // All of them: it may be on Home, in its project and in the list.
      void queryClient.invalidateQueries({
        predicate: ({ queryKey }) => !(queryKey[0] === "session" && queryKey[1] === id),
      });
    },
  });
  // The button that was pressed is gone, so the keyboard goes on from the next one.
  const first = useRef<HTMLButtonElement>(null);
  const asked = useRef(false);
  useEffect(() => {
    if (asked.current !== asks) first.current?.focus();
    asked.current = asks;
  }, [asks]);

  if (!asks) {
    return (
      <Button
        ref={first}
        variant="secondary"
        size="sm"
        className="mt-3"
        onClick={() => setAsks(true)}
      >
        {words.remove}
      </Button>
    );
  }
  return (
    <Card role="group" aria-labelledby={titleId} className="mt-3 max-w-xl px-4 py-3">
      <h2 id={titleId} className="font-medium">
        {words.sure}
      </h2>
      <p className="mt-1">
        {words.sureHelp} {tool === "ollama" && words.again}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
          ref={first}
          onClick={() => {
            remove.reset();
            setAsks(false);
          }}
        >
          {words.no}
        </Button>
        <BusyButton
          variant="secondary"
          busy={remove.isPending}
          onClick={() => !remove.isPending && remove.mutate()}
        >
          {words.yes}
        </BusyButton>
      </div>
      {remove.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(remove.error, words.error)}
        </p>
      )}
    </Card>
  );
}

function Requests({ id }: { id: number }) {
  const headingId = useId();
  const requests = useQuery({
    queryKey: ["session", id, "requests"],
    queryFn: () => outside.requests(id),
  });
  const [last, ...earlier] = [...(requests.data ?? [])].reverse();
  if (requests.data && !last) return null;
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {words.heading}
      </h2>
      {requests.isPending && <Skeleton className="mt-3 h-24" />}
      {requests.isError && (
        <p role="alert" className="mt-2 text-coral">
          {words.loadError}
        </p>
      )}
      {last && (
        <Card className="mt-3 px-4 py-3">
          <What request={last} />
          <Fix request={last} />
        </Card>
      )}
      {last && <p className="mt-2 text-sm text-muted">{t.token}</p>}
      {earlier.length > 0 && (
        <details className="mt-3">
          <summary className="cursor-pointer text-teal-strong">
            {words.earlier(earlier.length)}
          </summary>
          <ol className="mt-2 space-y-2">
            {earlier.map((request, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: the list only grows at its start
              <li key={earlier.length - index}>
                <Card className="px-4 py-3">
                  <What request={request} />
                </Card>
              </li>
            ))}
          </ol>
        </details>
      )}
    </section>
  );
}

function What({ request }: { request: OllamaRequest }) {
  const { fit, size, window, rules_at_risk: rules } = request;
  const { number } = t.outside;
  const refused = request.refuses && fit === "too_long";
  const Icon = fit === "fits" ? CircleCheck : fit === "unknown" ? CircleHelp : TriangleAlert;
  const colour =
    fit === "fits" ? "text-teal-strong" : fit === "unknown" ? "text-muted" : "text-amber-strong";
  return (
    <>
      <p className="flex items-start gap-2 font-medium">
        <Icon className={`mt-0.5 size-4 shrink-0 ${colour}`} aria-hidden="true" />
        {words.fit[refused ? "refused" : fit]}
      </p>
      <p className="mt-1">
        {words.size(number(size.low), number(size.high), window && number(window.tokens))}
      </p>
      {!request.refuses && (
        <>
          <Rules heading={words.cut} rules={rules.filter((rule) => rule.certain)} />
          <Rules heading={words.mayCut} rules={rules.filter((rule) => !rule.certain)} />
        </>
      )}
      <p className="mt-2 text-sm break-words text-muted">
        {words.sent(request.model, dateTime(request.at))}
      </p>
    </>
  );
}

function Rules({ heading, rules }: { heading: string; rules: OllamaRequest["rules_at_risk"] }) {
  if (rules.length === 0) return null;
  return (
    <div className="mt-2">
      <p>{heading}</p>
      <ul className="mt-1 space-y-1">
        {rules.map((rule) => (
          <li key={rule.id} className="break-words">
            <span className="mr-2 font-mono text-xs text-muted">{rule.id}</span>
            <span>{rule.text}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The one thing to do about a chat that's too long. */
function Fix({ request: { fit, size, window, largest } }: { request: OllamaRequest }) {
  if (fit !== "too_long" && fit !== "may_not_fit") return null;
  const over = largest !== null && size.low > largest;
  return <p className="mt-2">{over ? words.fresh : words.larger(window?.source === "request")}</p>;
}
