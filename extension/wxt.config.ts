import { defineConfig } from "wxt";
import { GRACE } from "./lib/contract.ts";

// Least privilege (spec §8.7): the open tab, only after a press on the
// extension's button (activeTab), and this computer's Grace. Nothing else. e2e/extension.spec.ts checks the built manifest.
export default defineConfig({
  imports: false,
  manifest: ({ mode }) => ({
    // The store shows these two as they are. test/store.test.ts has its limits.
    name: "Grace: project info for your AI chats",
    short_name: "Grace",
    description:
      "Puts your project info in an AI's chat box, and saves a chat to the Grace app on your computer when you ask.",
    minimum_chrome_version: "120",
    permissions: ["activeTab", "scripting", "storage"],
    host_permissions: [`${GRACE}/*`],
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
