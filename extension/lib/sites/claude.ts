import type { Site } from "../page.ts";

export const claude: Site = {
  id: "claude",
  box: '[data-testid="chat-input"][contenteditable="true"], .ProseMirror[contenteditable="true"]',
  user: '[data-testid="user-message"]',
  assistant: ".font-claude-response, .font-claude-message",
  chatId: /\/chat\/([\w-]+)/,
};
