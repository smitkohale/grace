import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { t } from "../strings/en";
import { api, type ToolId } from "./api";

/** The AIs whose chats Grace reads, or could read. */
export function useReaders() {
  const tools = useQuery({ queryKey: ["tools"], queryFn: api.tools });
  const readers = tools.data ?? [];
  const on = readers.filter((reader) => reader.on);
  const here = on.filter((reader) => reader.found);
  const names = (here.length > 0 ? here : on).map((reader) => reader.name);
  return {
    readers,
    /** The ones she reads, for a sentence. Claude Code until that's known. */
    names: tools.data ? names : [t.toolNames.claude_code],
  };
}

/** The AI to carry on in after a session with `last`: another one that's here. */
export function useOtherTool(last: ToolId | null): ToolId | null {
  const { readers } = useReaders();
  if (last === null) return null;
  return readers.find((reader) => reader.found && reader.tool !== last)?.tool ?? null;
}

/** The AIs that aren't here to carry on in, when the one of the last chat is the only one. */
export function useNoOther(last: ToolId | null): string[] {
  const { readers } = useReaders();
  const others = readers.filter((reader) => reader.tool !== last);
  return last === null || others.some((reader) => reader.found)
    ? []
    : others.map((reader) => reader.name);
}

/** Turns reading an AI's chats on or off, and reads them at once when it's on. */
export function useReading(rescan: () => Promise<unknown>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ tool, on }: { tool: ToolId; on: boolean }) =>
      api.saveConfig({ tools: { [tool]: { enabled: on } } }),
    onSuccess: async (_, { on }) => {
      await queryClient.invalidateQueries({ queryKey: ["tools"] });
      await queryClient.invalidateQueries({ queryKey: ["config"] });
      if (on) void rescan();
    },
  });
}
