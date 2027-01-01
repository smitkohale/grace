import { useQuery } from "@tanstack/react-query";
import { Link } from "wouter";
import { quickNowQuery } from "../lib/quickCheck";
import { relativeTime } from "../lib/time";
import { t } from "../strings/en";

/**
 * One line that leads to the Quick check (spec §8.8). It says more when the
 * latest chat was compacted and not checked since, or while a check runs.
 */
export function QuickCheckOffer({ projectId }: { projectId: number }) {
  const going = useQuery(quickNowQuery(projectId));
  const { now, offer } = going.data ?? {};
  const asking = now?.state === "asking";
  const text = asking
    ? t.quick.going(t.toolNames[now.ai])
    : offer
      ? t.quick.compacted(t.toolNames[offer.ai], relativeTime(offer.compacted_at))
      : t.quick.offer;
  return (
    <p className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-1">
      <span className={asking || offer ? undefined : "text-muted"}>{text}</span>
      <Link href={`/projects/${projectId}/quick-check`} className="text-teal-strong underline">
        {asking ? t.quick.seeGoing : t.quick.title}
      </Link>
    </p>
  );
}
