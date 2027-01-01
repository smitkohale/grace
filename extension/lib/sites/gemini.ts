import type { Site } from "../page.ts";

export const gemini: Site = {
  id: "gemini",
  box: 'rich-textarea .ql-editor[contenteditable="true"]',
  user: "user-query",
  assistant: "model-response",
  skip: "model-thoughts",
  chatId: /\/(?:app|gem\/[^/]+)\/([\w-]+)/,
};
