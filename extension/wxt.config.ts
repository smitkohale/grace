import { defineConfig } from "wxt";
import { GRACE } from "./lib/contract.ts";

// Least privilege (spec §8.7): the three sites and this computer's Grace, and
// nothing else. e2e/extension.spec.ts checks the built manifest.
export default defineConfig({
  imports: false,
  manifest: ({ mode }) => ({
    name: "Grace",
    description: "Put your project's context into ChatGPT, Claude and Gemini, and save a chat.",
    minimum_chrome_version: "120",
    permissions: ["scripting", "storage"],
    host_permissions: [
      "https://chatgpt.com/*",
      "https://claude.ai/*",
      "https://gemini.google.com/*",
      `${GRACE}/*`,
    ],
    // No remote code, and no connection to anything but Grace. `wxt dev` needs
    // its own server, so it keeps WXT's policy.
    ...(mode === "production" && {
      content_security_policy: {
        extension_pages: [
          "default-src 'none'",
          "script-src 'self'",
          "style-src 'self'",
          "img-src 'self'",
          `connect-src ${GRACE}`,
          "base-uri 'none'",
          "form-action 'none'",
          "frame-ancestors 'none'",
        ].join("; "),
      },
    }),
  }),
});
