import type { Site } from "../page.ts";

export const chatgpt: Site = {
  id: "chatgpt",
  box: '#prompt-textarea[contenteditable="true"]',
  user: '[data-message-author-role="user"]',
  assistant: '[data-message-author-role="assistant"]',
  chatId: /\/c\/([\w-]+)/,
};
