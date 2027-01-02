import { useReaders } from "../lib/useReaders";
import { t } from "../strings/en";

/**
 * One line for people whose Antigravity chats Grace reads, about what she
 * can't do there yet. Without it, a part that leaves Antigravity out would
 * look as if all were well.
 */
export function NotInAntigravity({ about }: { about: keyof typeof t.notInAntigravity }) {
  const { readers } = useReaders();
  const reads = readers.some((one) => one.tool === "antigravity" && one.on && one.found);
  return reads ? <p className="mt-4 text-muted">{t.notInAntigravity[about]}</p> : null;
}
