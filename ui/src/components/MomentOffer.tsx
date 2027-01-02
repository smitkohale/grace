import { useQuery } from "@tanstack/react-query";
import { Crosshair } from "lucide-react";
import { Link } from "wouter";
import type { Incident } from "../lib/api";
import { momentQuery } from "../lib/moment";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";

/** Only Claude Code keeps what it sent, so only its chats can be replayed. */
export function canLook(incident: Incident): boolean {
  return incident.row.tool === "claude_code" && incident.session_ref !== null;
}

/** Where the AI was going to break the rule, when a search has found it. */
export function useFoundMoment(incident: Incident) {
  const now = useQuery({ ...momentQuery(incident.row.id), enabled: canLook(incident) });
  const outcome = now.data?.last?.result.outcome;
  return outcome?.type === "found" ? outcome.at.point : null;
}

/** On Why it broke: what the last search found, or the way to look. */
export function MomentOffer({ incident }: { incident: Incident }) {
  const now = useQuery({ ...momentQuery(incident.row.id), enabled: canLook(incident) });
  if (!canLook(incident)) return null;
  const { running, last } = now.data ?? {};
  return (
    <section className="mt-6" aria-label={t.moment.title}>
      <p className="break-words">
        {running ? t.moment.under : (last?.result.sentence ?? t.moment.offer(incident.row.rule_id))}
      </p>
      <Button asChild variant="secondary" className="mt-2">
        <Link href={`/problems/${incident.row.id}/moment`}>
          <Crosshair aria-hidden="true" />
          {running ? t.moment.seeProgress : last ? t.moment.see : t.moment.open}
        </Link>
      </Button>
    </section>
  );
}

export function MomentRow({ ruleId, at }: { ruleId: string; at: string }) {
  return (
    <li>
      <Card className="flex items-center gap-x-3 border-amber-strong px-4 py-3">
        <Crosshair className="size-5 shrink-0 text-amber-strong" aria-hidden="true" />
        <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
          <span className="font-medium">{t.moment.here(ruleId)}</span>
          <span className="ml-auto font-mono text-xs text-muted">{at}</span>
        </span>
      </Card>
    </li>
  );
}
