import { Forward } from "lucide-react";
import type { ToolId } from "../lib/api";
import { useCarryOn } from "../lib/useCarryOn";
import { useOtherTool } from "../lib/useReaders";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";

/**
 * Carries on in the person's other AI, from a project's last session (spec
 * §8.5). Not there without one, or without a session to carry on from.
 */
export function ContinueButton({
  project,
  name,
  last,
}: {
  project: number;
  name: string;
  /** The AI of the last session. */
  last: ToolId | null;
}) {
  const to = useOtherTool(last);
  return to && <ContinueTo project={project} name={name} to={to} />;
}

function ContinueTo({ project, name, to }: { project: number; name: string; to: ToolId }) {
  const { go, doing, problem } = useCarryOn({ project, to });
  const tool = t.toolNames[to];
  return (
    <div>
      <BusyButton
        busy={doing !== null}
        icon={Forward}
        onClick={() => go("ask")}
        aria-label={t.handoff.continueLabel(tool, name)}
      >
        {t.handoff.continueIn(tool)}
      </BusyButton>
      {problem && (
        <p role="alert" className="mt-2 text-coral">
          {problem}
        </p>
      )}
    </div>
  );
}
