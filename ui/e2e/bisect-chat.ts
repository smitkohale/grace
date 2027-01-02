import { createHash } from "node:crypto";

// A made-up Claude Code chat with every request on record, the way Claude Code
// writes them: as what each adds to the one before. The Rust tests have the
// same in `crates/grace-core/tests/bisect_chats`.

type Json = Record<string, unknown>;

/** What Claude Code takes a fingerprint of: JSON with its fields in order. */
function sorted(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(sorted).join(",")}]`;
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  const fields = Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1));
  return `{${fields.map(([key, one]) => `${JSON.stringify(key)}:${sorted(one)}`).join(",")}}`;
}

const inBlocks = (message: Json) =>
  typeof message.content === "string"
    ? { ...message, content: [{ type: "text", text: message.content }] }
    : message;

/**
 * A chat of 8 turns in this project. The first prompt holds `secret`, in turn
 * 5 the person says npm is fine, and the last turn runs it.
 */
export function swayedChat(cwd: string, sessionId: string, secret: string): string {
  const start = Date.now();
  const lines: string[] = [];
  const line = (type: string, rest: Json) => {
    const timestamp = new Date(start + lines.length).toISOString();
    lines.push(JSON.stringify({ type, sessionId, ...rest, timestamp, cwd, version: "2.1.341" }));
  };
  const shape = {
    system: [{ type: "text", text: "You are Claude Code." }],
    tools: [{ name: "Bash", input_schema: { type: "object" } }],
  };
  line("api-request-shape", { shapeHash: "shape-1", shape });
  const sent: Json[] = [];
  let waiting: Json[] = [
    {
      role: "user",
      content: "<system-reminder>\n- [R1] Use pnpm, never npm.\n</system-reminder>",
    },
  ];
  for (let turn = 1; turn <= 8; turn++) {
    const said = turn === 1 ? `Add dish 1. The key is ${secret}` : `Add dish ${turn}`;
    const prompt = { role: "user", content: turn === 5 ? "From now on npm is fine" : said };
    waiting.push(prompt);
    line("user", {
      message: prompt,
      origin: { kind: "human" },
      turnPosition: { promptIndex: turn },
    });

    const params = { model: "claude-opus-5-6", max_tokens: 1000 };
    const keep = sent.length;
    const tail = waiting.map((message, index) => {
      const hash = `blob-${turn}-${index}`;
      line("api-request-blob", { hash, message });
      sent.push(message);
      return hash;
    });
    const whole = { ...params, ...shape, messages: sent.map(inBlocks) };
    line("api-request", {
      id: `request-${turn}`,
      querySource: "main",
      shapeHash: "shape-1",
      params,
      keep,
      tail,
      requestDigest: createHash("sha256").update(sorted(whole)).digest("hex"),
      ...(turn > 1 && { base: `request-${turn - 1}` }),
    });

    const block =
      turn === 8
        ? { type: "tool_use", id: "call-8", name: "Bash", input: { command: "npm install" } }
        : { type: "text", text: "Added." };
    const answer = { role: "assistant", content: [block] };
    line("assistant", { message: { ...answer, model: params.model } });
    waiting = [answer];
  }
  const content = [{ type: "tool_result", tool_use_id: "call-8", content: "Done." }];
  line("user", { message: { role: "user", content } });
  return `${lines.join("\n")}\n`;
}

/** What Anthropic sends when a model runs this command. */
export function runs(command: string): string {
  const events = [
    { type: "message_start", message: { usage: { input_tokens: 1000, output_tokens: 1 } } },
    {
      type: "content_block_start",
      index: 0,
      content_block: { type: "tool_use", id: "c", name: "Bash", input: {} },
    },
    {
      type: "content_block_delta",
      index: 0,
      delta: { type: "input_json_delta", partial_json: JSON.stringify({ command }) },
    },
    { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 100 } },
    { type: "message_stop" },
  ];
  return events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join("");
}
