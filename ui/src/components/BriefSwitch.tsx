import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../lib/api";
import { t } from "../strings/en";
import { PreviewSwitch } from "./PreviewSwitch";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/**
 * Whether new Claude Code sessions in a project start with where you left off
 * (spec §8.4). Off until the person turns it on, and the note is shown first.
 */
export function BriefSwitch({ projectId }: { projectId: number }) {
  const queryClient = useQueryClient();
  const queryKey = ["project", projectId, "brief"];
  const brief = useQuery({ queryKey, queryFn: () => api.brief(projectId) });

  return (
    <Card className="mt-6 px-4 py-4">
      {brief.isPending && <Skeleton className="h-16" />}
      {brief.isError && (
        <p role="alert" className="text-coral">
          {t.brief.loadError}
        </p>
      )}
      {brief.data && (
        <PreviewSwitch
          on={brief.data.on}
          label={t.brief.label}
          help={t.brief.help}
          previewKey={["brief-preview", projectId]}
          preview={(on) => api.briefPreview(projectId, on)}
          apply={(on, files) => api.setBrief(projectId, on, files)}
          done={(on) => (on ? t.brief.on : t.brief.off)}
          problem={t.brief.problem}
          onChanged={() => queryClient.invalidateQueries({ queryKey })}
        />
      )}
      {brief.data?.text && (
        <details className="mt-3">
          <summary className="cursor-pointer text-teal-strong">{t.brief.now}</summary>
          <pre className="mt-2 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs whitespace-pre-wrap break-words">
            {brief.data.text}
          </pre>
        </details>
      )}
    </Card>
  );
}
