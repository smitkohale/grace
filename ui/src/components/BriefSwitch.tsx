import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../lib/api";
import { notRunBy, useHooks } from "../lib/useHooks";
import { useReaders } from "../lib/useReaders";
import { t } from "../strings/en";
import { HookHelp } from "./HookHelp";
import { NotInAntigravity } from "./NotInAntigravity";
import { PreviewSwitch } from "./PreviewSwitch";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/**
 * Whether new chats in a project start with where you left off
 * (spec §8.4). Off until the person turns it on, and the note is shown first.
 */
export function BriefSwitch({ projectId }: { projectId: number }) {
  const queryClient = useQueryClient();
  const queryKey = ["project", projectId, "brief"];
  // Antigravity's chats get the note only from a hook of its own, switched on apart.
  const names = useReaders().names.filter((name) => name !== t.toolNames.antigravity);
  const notIn = notRunBy(useHooks(projectId).data?.note);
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
          help={t.brief.help(names.length > 0 ? names : [t.toolNames.claude_code])}
          previewKey={["brief-preview", projectId]}
          preview={(on) => api.briefPreview(projectId, on)}
          apply={(on, files) => api.setBrief(projectId, on, files)}
          done={(on) => {
            if (!on) return t.brief.off;
            return notIn.length > 0 ? t.hooks.almost(notIn) : t.brief.on;
          }}
          problem={t.brief.problem}
          onChanged={() => queryClient.invalidateQueries({ queryKey: ["project", projectId] })}
        />
      )}
      {brief.data && <NotInAntigravity about="note" />}
      {brief.data?.on && (
        <HookHelp
          projectId={projectId}
          use="note"
          repair={{
            preview: () => api.briefPreview(projectId, true),
            apply: (files) => api.setBrief(projectId, true, files),
          }}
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
