// Writes by_node.jsonl: a made-up chat whose fingerprints come from JavaScript,
// as Claude Code's do, so the tests don't rest on Grace's own way to take them.
//   node crates/grace-core/tests/bisect_chats/by_node.mjs
import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";

const sorted = (value) => {
  if (Array.isArray(value)) return `[${value.map(sorted).join(",")}]`;
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  const fields = Object.keys(value).sort();
  return `{${fields.map((key) => `${JSON.stringify(key)}:${sorted(value[key])}`).join(",")}}`;
};
const hash = (value) => createHash("sha256").update(sorted(value), "utf8").digest("hex");
const inBlocks = ({ content, ...rest }) => ({
  ...rest,
  content: typeof content === "string" ? [{ type: "text", text: content }] : content,
});

const lines = [];
const line = (type, rest) =>
  lines.push({
    type,
    sessionId: "44444444-4444-4444-8444-444444444444",
    ...rest,
    timestamp: `2026-12-30T10:00:${String(lines.length).padStart(2, "0")}.000Z`,
    cwd: "/home/test/menu",
    version: "2.1.358",
  });

const mark = { type: "ephemeral" };
const shape = {
  tools: [{ name: "Bash", input_schema: { type: "object", timeout: 1.5 } }],
  system: [{ type: "text", text: "You are Claude Code." }],
};
const params = {
  model: "claude-opus-5-6",
  max_tokens: 1000,
  temperature: 0.1,
  // U+FF21 sorts after the emoji in JavaScript, and before it by code point.
  metadata: { "\u{ff21}": 1, "😀": 2, é: 3, e: 4 },
};
let list = [];
let last;
const ask = (added, copies = 0) => {
  const tail = added.map((message) => hash(inBlocks(message)));
  for (let index = 0; index < copies; index++)
    line("api-request-blob", { hash: tail[index], message: added[index] });
  const keep = list.length;
  list = [...list, ...added.map(inBlocks)];
  const whole = structuredClone({ ...params, ...shape, messages: list });
  whole.system[0].cache_control = mark;
  whole.messages.at(-1).content.at(-1).cache_control = mark;
  const id = `request-${lines.length}`;
  line("api-request", {
    id,
    querySource: "main",
    shapeHash: hash(shape),
    params,
    ...(last && { base: last }),
    keep,
    tail,
    cacheControl: [
      { path: ["system", 0], value: mark },
      {
        path: ["messages", list.length - 1, "content", list.at(-1).content.length - 1],
        value: mark,
      },
    ],
    requestDigest: hash(whole),
  });
  last = id;
};

line("api-request-shape", { shapeHash: hash(shape), shape });
const rules = { role: "user", content: "<system-reminder>\n- [R1] Use pnpm, never npm.\n" };
const prompt = { role: "user", content: "Añade té 抹茶 🍵 \u2028\u007f\u0001\b\f\t\"\\/ to the menu" };
line("user", { message: prompt, origin: { kind: "human" }, turnPosition: { promptIndex: 1 } });
ask([rules, prompt], 1);

// An answer in three lines, with numbers of every kind.
const numbers = [
  0, -0, 1, -1, 0.1, 2.5, -3.75, 100, 1e20, 1e21, 1.5e21, 123456789012345680000, 1e-6, 1.5e-6, 1e-7,
  1.25e-7, 5e-324, 1.7976931348623157e308, 0.30000000000000004, 9007199254740991, 1234.5678,
  711122375252982.25, -224775657418095.125, 2 ** 64, 2 ** -24,
];
const answer = [
  { type: "text", text: "Voilà, 抹茶." },
  {
    type: "tool_use",
    id: "call-1",
    name: "Bash",
    input: { command: "pnpm add té", numbers, cache_control: "kept", "\u{ff21}": 1, "😀": null },
  },
  { type: "tool_use", id: "call-2", name: "Bash", input: { command: "pnpm test", on: true } },
];
for (const block of answer)
  line("assistant", { message: { id: "msg-1", role: "assistant", model: params.model, content: [block] } });
const results = ["Done: ½", "1 passed"].map((content, index) => ({
  type: "tool_result",
  tool_use_id: `call-${index + 1}`,
  content,
}));
for (const block of results) line("user", { message: { role: "user", content: [block] } });
ask([
  { role: "assistant", content: answer },
  { role: "user", content: results },
]);
const broke = { type: "tool_use", id: "call-3", name: "Bash", input: { command: "npm install" } };
line("assistant", { message: { id: "msg-2", role: "assistant", content: [broke] } });

writeFileSync(
  new URL("by_node.jsonl", import.meta.url),
  lines.map((entry) => `${JSON.stringify(entry)}\n`).join(""),
);
